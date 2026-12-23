//! Descoberta/execução de testes com histórico (paridade com `test_runner.py`).

use std::path::{Path, PathBuf};

use serde::Serialize;

/// Item de teste descoberto.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TestItem {
    pub id: String,
    pub path: PathBuf,
    pub category: String,
    pub description: String,
}

/// Execução registrada no histórico.
#[derive(Debug, Clone, Serialize)]
pub struct TestRunRecord {
    pub id: String,
    pub items: Vec<String>,
    pub command: Vec<String>,
    pub return_code: Option<i32>,
    pub output_tail: Vec<String>,
}

fn categorize(file_name: &str) -> String {
    if file_name.starts_with("smoke_") {
        "smoke".into()
    } else if file_name.contains("benchmark") {
        "benchmark".into()
    } else {
        "unit".into()
    }
}

fn first_doc_line(path: &Path) -> String {
    std::fs::read_to_string(path)
        .map(|text| {
            text.lines()
                .map(|l| l.trim().trim_matches(['"', '#']).trim().to_string())
                .find(|l| !l.is_empty())
                .unwrap_or_default()
        })
        .unwrap_or_default()
}

/// Descobre `test_*.py`/`smoke_*.py` recursivamente (discover do Python).
pub fn discover(tests_dir: &Path) -> Vec<TestItem> {
    let mut items = Vec::new();
    let mut stack = vec![tests_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().map(|n| n != "__pycache__").unwrap_or(true) {
                    stack.push(path);
                }
                continue;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if (name.starts_with("test_") || name.starts_with("smoke_")) && name.ends_with(".py") {
                items.push(TestItem {
                    description: first_doc_line(&path),
                    category: categorize(&name),
                    id: path.display().to_string(),
                    path,
                });
            }
        }
    }
    items.sort_by(|a, b| a.id.cmp(&b.id));
    items
}

/// Descobre crates Rust do workspace (`crates/*/Cargo.toml`) como `cargo:<crate>`.
pub fn discover_rust_crates(rust_root: &Path) -> Vec<TestItem> {
    let crates_dir = rust_root.join("crates");
    let Ok(entries) = std::fs::read_dir(&crates_dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let manifest = path.join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        let crate_name = std::fs::read_to_string(&manifest)
            .ok()
            .and_then(|raw| {
                raw.lines()
                    .find(|l| l.trim_start().starts_with("name"))
                    .and_then(|l| l.split_once('='))
                    .map(|(_, v)| v.trim().trim_matches('"').to_string())
            })
            .unwrap_or_else(|| {
                path.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
            });
        if crate_name.is_empty() {
            continue;
        }
        items.push(TestItem {
            id: format!("cargo:{crate_name}"),
            path: manifest,
            category: "rust-crate".into(),
            description: format!("cargo test -p {crate_name}"),
        });
    }
    items.sort_by(|a, b| a.id.cmp(&b.id));
    items
}

/// Particiona seleções mistas em `(cargo_crates, python_files)` preservando a ordem.
pub fn partition_items(item_ids: &[String]) -> (Vec<String>, Vec<String>) {
    let mut cargo_pkgs = Vec::new();
    let mut py_items = Vec::new();
    for id in item_ids {
        if let Some(pkg) = id.strip_prefix("cargo:") {
            if !pkg.trim().is_empty() {
                cargo_pkgs.push(pkg.to_string());
            }
        } else {
            py_items.push(id.clone());
        }
    }
    (cargo_pkgs, py_items)
}

/// Executa itens Rust (`cargo test -p ...`) ou pytest e registra o histórico em JSONL.
pub struct TestRunner {
    rust_root: Option<PathBuf>,
    tests_dir: PathBuf,
    history_file: PathBuf,
    runs: std::sync::Mutex<Vec<TestRunRecord>>,
    sequence: std::sync::atomic::AtomicU64,
}

impl TestRunner {
    pub fn new(tests_dir: PathBuf, history_file: PathBuf) -> Self {
        Self {
            rust_root: None,
            tests_dir,
            history_file,
            runs: std::sync::Mutex::new(Vec::new()),
            sequence: std::sync::atomic::AtomicU64::new(1),
        }
    }

    pub fn new_workspace(rust_root: PathBuf, tests_dir: PathBuf, history_file: PathBuf) -> Self {
        Self {
            rust_root: Some(rust_root),
            tests_dir,
            history_file,
            runs: std::sync::Mutex::new(Vec::new()),
            sequence: std::sync::atomic::AtomicU64::new(1),
        }
    }

    pub fn discover(&self) -> Vec<TestItem> {
        let mut items = Vec::new();
        if let Some(root) = &self.rust_root {
            items.extend(discover_rust_crates(root));
            let diss_tests = root.join("baselines/py/tests");
            if diss_tests.is_dir() {
                for mut item in discover(&diss_tests) {
                    item.category = "dissertation-pytest".into();
                    items.push(item);
                }
            }
        }
        if self.tests_dir.is_dir() {
            items.extend(discover(&self.tests_dir));
        }
        items
    }

    /// Executa os itens (particionando seleções mistas Cargo + pytest) e devolve o registro.
    pub fn run(&self, item_ids: &[String]) -> Result<TestRunRecord, String> {
        if item_ids.is_empty() {
            return Err("nenhum item selecionado".into());
        }
        let (cargo_pkgs, py_items) = partition_items(item_ids);
        let mut commands_run: Vec<String> = Vec::new();
        let mut combined_lines: Vec<String> = Vec::new();
        let mut final_rc: Option<i32> = Some(0);

        let mut exec =
            |program: &str, args: &[String], cwd: Option<&PathBuf>| -> Result<(), String> {
                let mut proc = std::process::Command::new(program);
                proc.args(args);
                if let Some(dir) = cwd {
                    proc.current_dir(dir);
                }
                if !commands_run.is_empty() {
                    commands_run.push("&&".into());
                }
                commands_run.push(program.to_string());
                commands_run.extend(args.iter().cloned());
                let output = proc.output().map_err(|e| e.to_string())?;
                let rc = output.status.code();
                if rc != Some(0) && final_rc == Some(0) {
                    final_rc = rc;
                }
                combined_lines.push(format!("$ {program} {}", args.join(" ")));
                for line in String::from_utf8_lossy(&output.stdout).lines() {
                    combined_lines.push(line.to_string());
                }
                for line in String::from_utf8_lossy(&output.stderr).lines() {
                    combined_lines.push(line.to_string());
                }
                Ok(())
            };

        if !cargo_pkgs.is_empty() {
            let mut args = vec!["test".to_string()];
            for pkg in &cargo_pkgs {
                args.push("-p".into());
                args.push(pkg.clone());
            }
            exec("cargo", &args, self.rust_root.as_ref())?;
        }
        if !py_items.is_empty() {
            let py = if cfg!(windows) { "python" } else { "python3" };
            let mut args = vec!["-m".to_string(), "pytest".to_string(), "-q".to_string()];
            args.extend(py_items.iter().cloned());
            exec(py, &args, None)?;
        }

        let tail_start = combined_lines.len().saturating_sub(50);
        let record = TestRunRecord {
            id: format!(
                "test-run-{}",
                self.sequence
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ),
            items: item_ids.to_vec(),
            command: commands_run,
            return_code: final_rc,
            output_tail: combined_lines[tail_start..].to_vec(),
        };
        if let Some(parent) = self.history_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(line) = serde_json::to_string(&record) {
            use std::io::Write;
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.history_file)
            {
                let _ = writeln!(file, "{line}");
            }
        }
        self.runs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(record.clone());
        Ok(record)
    }

    /// Detalhe de uma run (GET /run/<id> do original).
    pub fn get_run(&self, run_id: &str) -> Option<TestRunRecord> {
        self.list_history(usize::MAX)
            .into_iter()
            .find(|r| r.id == run_id)
    }

    /// Executa todos os itens de uma categoria (run-category do original).
    pub fn run_category(&self, category: &str) -> Result<TestRunRecord, String> {
        let ids: Vec<String> = self
            .discover()
            .into_iter()
            .filter(|item| item.category == category)
            .map(|item| item.id)
            .collect();
        if ids.is_empty() {
            return Err(format!("nenhum teste na categoria {category}"));
        }
        self.run(&ids)
    }

    pub fn list_history(&self, limit: usize) -> Vec<TestRunRecord> {
        // Histórico em memória + arquivo (mais recentes por último, corta em `limit`).
        let mut records = self.runs.lock().unwrap_or_else(|p| p.into_inner()).clone();
        if records.is_empty() {
            if let Ok(text) = std::fs::read_to_string(&self.history_file) {
                records = text
                    .lines()
                    .filter_map(|l| serde_json::from_str(l).ok())
                    .collect::<Vec<serde_json::Value>>()
                    .into_iter()
                    .filter_map(|v| serde_json::from_value(v).ok())
                    .collect();
            }
        }
        let start = records.len().saturating_sub(limit);
        records[start..].to_vec()
    }
}

// Serialização reversa mínima para leitura do histórico.
impl<'de> serde::Deserialize<'de> for TestRunRecord {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(serde::Deserialize)]
        struct Raw {
            id: String,
            items: Vec<String>,
            command: Vec<String>,
            return_code: Option<i32>,
            output_tail: Vec<String>,
        }
        let raw = Raw::deserialize(deserializer)?;
        Ok(TestRunRecord {
            id: raw.id,
            items: raw.items,
            command: raw.command,
            return_code: raw.return_code,
            output_tail: raw.output_tail,
        })
    }
}
