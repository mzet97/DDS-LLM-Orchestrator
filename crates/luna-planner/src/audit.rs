//! Auditoria JSONL do planejador (F3/F6).
//!
//! Uma linha imutavel por chamada. NUNCA registra o texto do prompt, a
//! intencao do usuario ou a chave de API: apenas prompt_hash, contadores e
//! hashes de politica/catalogo.

use serde::Serialize;
use std::io::Write;
use std::path::Path;

/// Registro de auditoria de uma chamada ao planejador.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannerAuditRecord {
    pub ts_unix_ns: u64,
    pub workflow_id: String,
    pub request_id: String,
    pub prompt_hash: String,
    pub schema_version: String,
    pub policy_hash: String,
    pub catalog_hash: String,
    pub planner_model: String,
    pub model_reported: String,
    pub provider_request_id: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_microusd: u64,
    pub latency_ms: u64,
    /// "ok" ou "error".
    pub status: &'static str,
    pub error_code: Option<String>,
    pub attempt: u32,
}

impl PlannerAuditRecord {
    /// Momento do registro em nanos de epoch.
    pub fn now_ns() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
    }
}

/// Anexa um registro JSONL (uma linha por chamada).
pub fn append_jsonl(path: &Path, record: &PlannerAuditRecord) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    let line = serde_json::to_string(record).map_err(std::io::Error::other)?;
    writeln!(file, "{line}")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> PlannerAuditRecord {
        PlannerAuditRecord {
            ts_unix_ns: 1,
            workflow_id: "wf-1".into(),
            request_id: "req-1".into(),
            prompt_hash: "ph".into(),
            schema_version: "plan-proposal.v1".into(),
            policy_hash: "po".into(),
            catalog_hash: "ca".into(),
            planner_model: "gpt-6-luna".into(),
            model_reported: "gpt-6-luna".into(),
            provider_request_id: "resp_1".into(),
            input_tokens: 10,
            output_tokens: 20,
            cost_microusd: 30,
            latency_ms: 40,
            status: "ok",
            error_code: None,
            attempt: 1,
        }
    }

    #[test]
    fn appends_one_json_line_per_call() {
        let dir = std::env::temp_dir().join(format!("luna-audit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("audit.jsonl");
        append_jsonl(&path, &record()).unwrap();
        append_jsonl(&path, &record()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 2);
        let first: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        assert_eq!(first["prompt_hash"], "ph");
        assert_eq!(first["status"], "ok");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_never_carries_prompt_text_or_secret() {
        let line = serde_json::to_string(&record()).unwrap();
        for forbidden in [
            "instructions",
            "intent",
            "api_key",
            "secret",
            "authorization",
        ] {
            assert!(!line.contains(forbidden), "vazamento de {forbidden}");
        }
    }
}
