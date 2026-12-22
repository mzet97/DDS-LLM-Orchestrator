//! Registro de request (JSONL) — espelha o núcleo de
//! `benchmarks/qualificacao/src/instrumentation/trace_schema.py::RequestRecord`.
//!
//! Campos não observáveis no caminho DDS Rust (hosts, clock source, network_*)
//! ficam de fora em vez de serem fabricados — mesma regra do runner Python
//! (`status='not_run'` / `measurement_type='inferred'`). A análise
//! (Friedman/mixed models, índice de Jain, etc.) permanece nos scripts Python
//! em `benchmarks/qualificacao/analysis/` — este crate só PRODUZ o JSONL.

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;

/// Versão do instrumento de medição (T-914-15). Registros antigos sem o campo
/// desserializam como `0` para preservar leitura de JSONL histórico.
pub const INSTRUMENT_VERSION: u32 = 2;

/// Status terminal da request (mutuamente exclusivo — T-914-15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestStatus {
    Ok,
    Error,
    Timeout,
    StreamEnded,
    DdsError,
    Rejected,
    Cancelled,
    NotRun,
}

/// Registro de uma request (1 linha JSONL por trace_id).
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct RequestRecord {
    /// Versão do instrumento que gerou o registro (`0` em JSONL legado).
    #[serde(default)]
    pub instrument_version: u32,
    pub trace_id: String,
    pub experiment_id: String,
    pub run_id: String,
    /// Cenário ("e1".."e5", "op1".."op4") — minúsculo, como no Python.
    pub test_id: String,
    /// Transporte — sempre "dds" neste crate.
    pub protocol: String,
    pub agent_id: String,
    pub model_name: String,
    /// Braço de QoS (ex.: "nfcm", "fixed_rules", "ucb1") quando aplicável.
    pub qos_arm: String,
    /// QoS solicitada pelo decisor/perfil (E4 — T-914-16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qos_requested: Option<String>,
    /// QoS aplicada no `set_qos` ou falha/limitação reportada (E4 — T-914-16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qos_applied: Option<String>,
    /// QoS efetiva relida do writer DDS via `get_qos` (E4 — T-914-16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qos_effective: Option<String>,
    pub prompt_input_tokens_estimated: u32,
    pub max_output_tokens: u32,
    pub started_at_ns: u64,
    pub finished_at_ns: u64,
    pub status: RequestStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    /// Regime de carga ("leve"/"moderada"/"pesada") — `load_level` no Python.
    pub load_level: String,
    pub target_rps: f64,
    pub replication_idx: u32,
    pub warmup: bool,
    /// Nível de concorrência da fase (padrão Closed com grade — REQ/T-820-13);
    /// ausente nos demais padrões. Campo aditivo: JSON antigo continua válido.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub concurrency: Option<u32>,
    /// Atraso de agendamento em chegadas abertas (`--e4-arrival open`, ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrival_lag_ms: Option<f64>,
    /// Profundidade da fila / in-flight observada no disparo (`--e4-arrival open`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_depth: Option<u32>,
    /// Latência E2E medida no cliente (ms).
    pub latency_ms: f64,
    // ── Componentes de latência (E1) — dos campos t_*_ns do Task (IDL) ──
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t_serialization_ns: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t_transport_send_ns: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t_agent_queue_ns: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t_inference_ns: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t_transport_return_ns: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t_deserialization_ns: Option<u64>,
    // ── Streaming (E5 / E2 stream) ──
    // Gate A (ADR-001): a unidade observada é o CHUNK de conteúdo visível,
    // não o token — ver docs/tracking/DICIONARIO_METRICAS.md. Aliases
    // mantidos para leitura de raw data antiga.
    #[serde(skip_serializing_if = "Option::is_none", alias = "ttft_ms")]
    pub ttfc_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none", alias = "itl_mean_ms")]
    pub icl_mean_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub n_chunks: Option<u32>,
    /// Tentativa (`retry_count`) que forneceu o bloco final (T-914-16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_retry_count: Option<u32>,
}

/// Escritor JSONL com buffer (append) — paridade com `event_writer.py`.
///
/// P2 (review de 2026-12-18): a gravação saiu da worker thread do runtime.
/// Cada registro era serializado e escrito sob um `tokio::sync::Mutex` dentro
/// do laço de medição — e o `BufWriter` só toca o arquivo quando o bloco de
/// 8 KiB enche, num `write` bloqueante. Agora uma thread dedicada é a única
/// dona do arquivo; [`append`](Self::append) só entrega o registro e nunca
/// bloqueia. A thread ainda descarrega o buffer a cada
/// [`DEFAULT_FLUSH_EVERY`](Self::DEFAULT_FLUSH_EVERY) sem comando: em
/// abort/SIGKILL a perda fica limitada a essa janela, não a tudo desde o
/// último bloco cheio.
pub struct JsonlWriter {
    path: PathBuf,
    /// Canal para a thread; `None` só durante o `Drop`.
    tx: Option<mpsc::Sender<Cmd>>,
    shared: Arc<Shared>,
    worker: Option<std::thread::JoinHandle<()>>,
}

/// Comando para a thread do escritor (o registro vai encaixotado: o enum
/// ficaria com 432 bytes).
enum Cmd {
    Append(Box<RequestRecord>),
    /// Descarrega o buffer e avisa (o resultado vem de [`Shared::first_error`]).
    Flush(mpsc::Sender<()>),
}

/// Estado partilhado entre o dono e a thread do escritor.
#[derive(Default)]
struct Shared {
    /// Registros gravados no buffer do arquivo (contados pela thread).
    written: AtomicU64,
    /// Primeiro erro de gravação. Depois dele o arquivo está em estado
    /// desconhecido e a thread para de escrever; `append`/`flush` o reportam.
    first_error: Mutex<Option<(io::ErrorKind, String)>>,
}

impl Shared {
    fn record_error(&self, error: io::Error, path: &Path) {
        let mut slot = self
            .first_error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_none() {
            eprintln!("jsonl: falha ao gravar ({}): {error}", path.display());
            *slot = Some((error.kind(), error.to_string()));
        }
    }

    fn first_error(&self) -> io::Result<()> {
        match self
            .first_error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            None => Ok(()),
            Some((kind, message)) => Err(io::Error::new(*kind, message.clone())),
        }
    }
}

/// Corpo da thread: a única dona do `BufWriter<File>`.
fn writer_loop(
    mut buf: BufWriter<File>,
    rx: mpsc::Receiver<Cmd>,
    shared: Arc<Shared>,
    flush_every: Duration,
    path: &Path,
) {
    loop {
        match rx.recv_timeout(flush_every) {
            Ok(Cmd::Append(record)) => {
                if shared.first_error().is_err() {
                    continue;
                }
                let result = serde_json::to_writer(&mut buf, &record)
                    .map_err(io::Error::other)
                    .and_then(|()| buf.write_all(b"\n"));
                match result {
                    Ok(()) => {
                        shared.written.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(e) => shared.record_error(e, path),
                }
            }
            Ok(Cmd::Flush(ack)) => {
                if let Err(e) = buf.flush() {
                    shared.record_error(e, path);
                }
                let _ = ack.send(());
            }
            // Silêncio de `flush_every`: descarrega (limita a perda em kill).
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Err(e) = buf.flush() {
                    shared.record_error(e, path);
                }
            }
            // O dono saiu: grava o que ficou e encerra.
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if let Err(e) = buf.flush() {
        shared.record_error(e, path);
    }
}

impl JsonlWriter {
    /// Janela sem comando depois da qual a thread descarrega o buffer.
    pub const DEFAULT_FLUSH_EVERY: Duration = Duration::from_secs(1);

    /// Abre (cria) o arquivo para append.
    pub fn create(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::with_flush_every(path, Self::DEFAULT_FLUSH_EVERY)
    }

    /// Como [`create`](Self::create), com a janela de descarregamento
    /// automático explícita (testes).
    fn with_flush_every(path: impl AsRef<Path>, flush_every: Duration) -> io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let (tx, rx) = mpsc::channel::<Cmd>();
        let shared = Arc::new(Shared::default());
        let worker_shared = Arc::clone(&shared);
        let worker_path = path.clone();
        let flush_every = flush_every.max(Duration::from_millis(1));
        let worker = std::thread::Builder::new()
            .name("jsonl-writer".into())
            .spawn(move || {
                writer_loop(
                    BufWriter::new(file),
                    rx,
                    worker_shared,
                    flush_every,
                    &worker_path,
                )
            })?;
        Ok(Self {
            path,
            tx: Some(tx),
            shared,
            worker: Some(worker),
        })
    }

    /// Grava um registro como linha JSON. Não bloqueia: só entrega o registro
    /// à thread do escritor. `Err` quando uma gravação anterior já falhou
    /// (o primeiro erro é o reportado) ou quando a thread já encerrou.
    pub fn append(&mut self, record: &RequestRecord) -> io::Result<()> {
        self.first_error()?;
        let Some(tx) = &self.tx else {
            return Err(io::Error::other("escritor JSONL já encerrado"));
        };
        tx.send(Cmd::Append(Box::new(record.clone())))
            .map_err(|_| io::Error::other("thread do escritor JSONL encerrou"))
    }

    /// Descarrega o buffer no arquivo e devolve o primeiro erro de gravação.
    /// Espera a thread descarregar (uma syscall) — chamado no fim da corrida.
    pub fn flush(&mut self) -> io::Result<()> {
        let Some(tx) = &self.tx else {
            return self.first_error();
        };
        let (ack_tx, ack_rx) = mpsc::channel();
        if tx.send(Cmd::Flush(ack_tx)).is_err() {
            return Err(io::Error::other("thread do escritor JSONL encerrou"));
        }
        ack_rx
            .recv()
            .map_err(|_| io::Error::other("thread do escritor JSONL encerrou antes do flush"))?;
        self.first_error()
    }

    /// Registros já gravados no buffer do arquivo pela thread (exato depois de
    /// um [`flush`](Self::flush)).
    pub fn written(&self) -> u64 {
        self.shared.written.load(Ordering::Relaxed)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn first_error(&self) -> io::Result<()> {
        self.shared.first_error()
    }
}

impl Drop for JsonlWriter {
    fn drop(&mut self) {
        // REQ/T-820-13: fechar o canal manda a thread gravar o que ficou no
        // buffer e descarregar antes de sair — registros em buffer jamais são
        // perdidos em silêncio. Nunca panica.
        drop(self.tx.take());
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                eprintln!(
                    "jsonl: thread do escritor terminou em pânico; cauda pode ter sido perdida ({})",
                    self.path.display()
                );
            }
        }
        if let Err(e) = self.first_error() {
            eprintln!("jsonl: falha de gravação ({}): {e}", self.path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> RequestRecord {
        RequestRecord {
            instrument_version: INSTRUMENT_VERSION,
            trace_id: "t-1".into(),
            experiment_id: "exp".into(),
            run_id: "run".into(),
            test_id: "e1".into(),
            protocol: "dds".into(),
            agent_id: "agent-1".into(),
            model_name: "phi4".into(),
            qos_arm: "nfcm".into(),
            qos_requested: None,
            qos_applied: None,
            qos_effective: None,
            prompt_input_tokens_estimated: 128,
            max_output_tokens: 50,
            started_at_ns: 1_000,
            finished_at_ns: 2_000,
            status: RequestStatus::Ok,
            error_message: None,
            load_level: "leve".into(),
            target_rps: 5.0,
            replication_idx: 0,
            warmup: false,
            concurrency: None,
            arrival_lag_ms: None,
            queue_depth: None,
            latency_ms: 12.5,
            t_serialization_ns: Some(10),
            t_transport_send_ns: Some(20),
            t_agent_queue_ns: Some(30),
            t_inference_ns: Some(900),
            t_transport_return_ns: Some(20),
            t_deserialization_ns: Some(20),
            ttfc_ms: None,
            icl_mean_ms: None,
            n_chunks: None,
            terminal_retry_count: None,
        }
    }

    #[test]
    fn jsonl_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        {
            let mut w = JsonlWriter::create(&path).unwrap();
            w.append(&sample()).unwrap();
            w.append(&sample()).unwrap();
            w.flush().unwrap();
            assert_eq!(w.written(), 2);
        }
        let content = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = content.trim().lines().collect();
        assert_eq!(lines.len(), 2);
        let v: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(v["trace_id"], "t-1");
        assert_eq!(v["status"], "ok");
        assert_eq!(v["protocol"], "dds");
        assert_eq!(v["t_inference_ns"], 900);
        // Campos None são omitidos (não fabricados).
        assert!(v.get("ttfc_ms").is_none());
        assert!(v.get("error_message").is_none());
    }

    /// REQ/T-820-13: campo aditivo `concurrency` — presente quando Some,
    /// omitido quando None; raw antigo (sem a chave) continua desserializando.
    #[test]
    fn concurrency_field_e_aditivo() {
        let mut rec = sample();
        rec.concurrency = Some(50);
        let json = serde_json::to_string(&rec).unwrap();
        assert!(json.contains("\"concurrency\":50"));
        let back: RequestRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(back.concurrency, Some(50));

        // Raw antigo sem a chave: None, sem quebrar.
        let old_json = serde_json::to_string(&sample()).unwrap();
        assert!(!old_json.contains("concurrency"));
        let back_old: RequestRecord = serde_json::from_str(&old_json).unwrap();
        assert_eq!(back_old.concurrency, None);
    }

    #[test]
    fn nomes_canonicos_e_alias_legado() {
        // Gate A (ADR-001): serializa com os nomes canônicos...
        let mut rec = sample();
        rec.ttfc_ms = Some(150.0);
        rec.icl_mean_ms = Some(25.0);
        let json = serde_json::to_string(&rec).unwrap();
        assert!(json.contains("ttfc_ms"));
        assert!(json.contains("icl_mean_ms"));
        assert!(!json.contains("ttft_ms"));
        assert!(!json.contains("itl_mean_ms"));

        // ...mas lê raw data legada (alias).
        let legado = json
            .replace("ttfc_ms", "ttft_ms")
            .replace("icl_mean_ms", "itl_mean_ms");
        let rec2: RequestRecord = serde_json::from_str(&legado).unwrap();
        assert_eq!(rec2.ttfc_ms, Some(150.0));
        assert_eq!(rec2.icl_mean_ms, Some(25.0));
    }

    /// A gravação é assíncrona: `written()` só é exato depois do `flush`,
    /// que espera a thread passar por tudo o que foi entregue.
    #[test]
    fn flush_espera_a_thread_e_escrita_nao_bloqueia() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let mut w = JsonlWriter::create(&path).unwrap();
        for i in 0..200 {
            let mut rec = sample();
            rec.trace_id = format!("t-{i}");
            w.append(&rec).unwrap();
        }
        w.flush().unwrap();
        assert_eq!(w.written(), 200);
        drop(w);
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 200);
    }

    /// P2: sem comando, a thread descarrega sozinha dentro da janela — em
    /// abort/SIGKILL a perda é no máximo essa janela, não o bloco inteiro.
    #[test]
    fn flush_periodico_limita_a_perda_em_kill() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let mut w = JsonlWriter::with_flush_every(&path, Duration::from_millis(30)).unwrap();
        w.append(&sample()).unwrap();
        // Nenhum flush explícito: só a janela de 30 ms.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::fs::read_to_string(&path)
            .map(|text| text.lines().count())
            .unwrap_or(0)
            < 1
        {
            assert!(
                std::time::Instant::now() < deadline,
                "a thread nao descarregou sozinha"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(w.written(), 1);
    }

    /// REQ/T-820-13: o `Drop` fecha o canal e a thread grava o que ficou no
    /// buffer (um registro curto não enche os 8 KiB do `BufWriter`).
    #[test]
    fn drop_descarrega_o_que_ficou_no_buffer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let mut w = JsonlWriter::with_flush_every(&path, Duration::from_secs(60)).unwrap();
        w.append(&sample()).unwrap();
        // Antes do drop o arquivo está vazio ou quase: o registro está no buffer.
        drop(w);
        let content = std::fs::read_to_string(&path).unwrap();
        assert_eq!(content.lines().count(), 1, "registro perdido no drop");
    }
}
