//! Modo `cloud` do `det-responder` (Bloco 0 — EXP5, EXP7, EXP8, EXP10, EXT1).
//!
//! Consome `LLM.CloudRequest` (`CloudInferenceV2`, perfil `profiles::cloud_request()`),
//! publica `LLM.CloudResult` (`profiles::llm_result()`), `LLM.CloudError`
//! (`profiles::cloud_request()`) e heartbeat em `LLM.ProviderStatus`
//! (`profiles::server_status()`).
//!
//! Permite injeção determinística de falhas para EXP7/EXP10:
//! - `--chunks N` e `--chunk-delay-ms D`: streaming multi-chunk;
//! - `--fail-after-chunks K`: corta o stream após K chunks sem publicar `is_final`
//!   (Cenário 5 de EXP7 / Cenário 11 de EXP10);
//! - `--fail-every N --fail-code C`: injeta erro `C` (ex.: 429/500) a cada N reqs.

use crate::endpoint::{log_record, wall_ns, Log};
use crate::fixture;
use cyclonedds::{DataReader, DataWriter, DomainParticipant, Publisher, Subscriber, Topic};
use dds_contract::cloud_inference::dds_llm_cloud_v2::{
    CloudInferenceError, CloudInferenceRequest, CloudInferenceResult, CloudProviderStatus,
};
use dds_contract::cloud_inference_topics;
use dds_dataspace::qos::profiles;
use futures_util::StreamExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::Sender;

const DRAIN_GRACE_S: u64 = 30;

pub struct CloudConfig {
    pub domain: u32,
    pub delay_ms: u64,
    pub capacity: usize,
    pub queue: usize,
    pub model_only: Option<String>,
    pub log_path: String,
    pub chunks: u32,
    pub chunk_delay_ms: u64,
    pub fail_after_chunks: u32,
    pub fail_every: u64,
    pub fail_code: i32,
}

struct CloudEndpoint {
    res_writer: Arc<DataWriter<CloudInferenceResult>>,
    err_writer: Arc<DataWriter<CloudInferenceError>>,
    t0: Instant,
    delay_ms: u64,
    model_only: Option<String>,
    log: Arc<Log>,
    chunks: u32,
    chunk_delay_ms: u64,
    fail_after_chunks: u32,
    fail_every: u64,
    fail_code: i32,
    seq: AtomicU64,
    n_ok: AtomicU64,
    n_err: AtomicU64,
    n_rejected: AtomicU64,
}

struct CloudReport<'a> {
    seq: u64,
    req: &'a CloudInferenceRequest,
    stage: &'a str,
    hash: &'a str,
    arrival: Duration,
    started: Duration,
    status: &'a str,
    detail: Option<&'a str>,
}

impl CloudEndpoint {
    fn publish_error(
        &self,
        req: &CloudInferenceRequest,
        code: i32,
        kind: &str,
        msg: &str,
        retriable: bool,
    ) {
        let _ = self.err_writer.write(&CloudInferenceError {
            request_id: req.request_id.clone(),
            error_code: code,
            error_kind: kind.to_string(),
            error_message: msg.to_string(),
            provider: "det-responder-cloud".to_string(),
            retriable,
            emitted_at_ns: wall_ns(),
        });
    }

    fn record(&self, r: CloudReport<'_>) {
        let mut rec = serde_json::json!({
            "protocol": "cloud",
            "seq": r.seq,
            "request_id": r.req.request_id,
            "task_id": r.req.task_id,
            "agent_id": r.req.agent_id,
            "model": r.req.model_name,
            "stage": r.stage,
            "hash": r.hash,
            "arrival_ns": r.arrival.as_nanos() as u64,
            "started_ns": r.started.as_nanos() as u64,
            "finished_ns": self.t0.elapsed().as_nanos() as u64,
            "delay_ms_config": self.delay_ms,
            "outcome": r.status,
        });
        if let Some(d) = r.detail {
            rec["error"] = serde_json::Value::String(d.to_string());
        }
        log_record(&self.log, rec);
    }

    fn admit(&self, tx: &Sender<(CloudInferenceRequest, Duration)>, req: CloudInferenceRequest) {
        let arrival = self.t0.elapsed();
        if tx.try_send((req.clone(), arrival)).is_err() {
            self.publish_error(&req, 429, "rate_limited", "responder saturado", true);
            self.n_rejected.fetch_add(1, Ordering::SeqCst);
            let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
            self.record(CloudReport {
                seq,
                req: &req,
                stage: "",
                hash: "",
                arrival,
                started: arrival,
                status: "rejected_full",
                detail: Some("fila cheia"),
            });
        }
    }

    async fn handle(&self, req: CloudInferenceRequest, arrival: Duration) {
        let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let started = self.t0.elapsed();

        if let Some(only) = &self.model_only {
            if req.model_name != *only {
                let msg = format!("model '{}' fora de --model '{only}'", req.model_name);
                self.publish_error(&req, 400, "invalid_model", &msg, false);
                self.n_err.fetch_add(1, Ordering::SeqCst);
                self.record(CloudReport {
                    seq,
                    req: &req,
                    stage: "",
                    hash: "",
                    arrival,
                    started,
                    status: "error",
                    detail: Some(&msg),
                });
                return;
            }
        }
        if req.model_name.is_empty() {
            self.publish_error(&req, 400, "invalid_model", "model_name vazio", false);
            self.n_err.fetch_add(1, Ordering::SeqCst);
            self.record(CloudReport {
                seq,
                req: &req,
                stage: "",
                hash: "",
                arrival,
                started,
                status: "error",
                detail: Some("model_name vazio"),
            });
            return;
        }
        if self.fail_every > 0 && seq.is_multiple_of(self.fail_every) {
            let code = self.fail_code;
            let retriable = code == 429 || code >= 500;
            let kind = if code == 429 {
                "rate_limited"
            } else {
                "provider_error"
            };
            let msg = format!("falha deterministica injetada (seq={seq}, code={code})");
            self.publish_error(&req, code, kind, &msg, retriable);
            self.n_err.fetch_add(1, Ordering::SeqCst);
            self.record(CloudReport {
                seq,
                req: &req,
                stage: "",
                hash: "",
                arrival,
                started,
                status: "injected_error",
                detail: Some(&msg),
            });
            return;
        }

        // Deriva conteúdo determinístico: usa fixture padrão quando o marcador
        // PROMPT_VERSION está presente, ou hash determinístico de messages_json
        // para workflows livres (EXP5/EXP7/EXP8/EXP10).
        let (stage, hash, content) = match fixture::parse(&req.messages_json) {
            Ok(parsed) => {
                let h = fixture::content_hash(&parsed.normalized);
                let txt = fixture::fixture_text(parsed.stage, &h, parsed.messages.len());
                (parsed.stage.to_string(), h, txt)
            }
            Err(_) => {
                let h = fixture::content_hash(&req.messages_json);
                let txt = format!("CLOUD_DET_OK|hash={}|req={}", &h[..12], req.request_id);
                ("generic".to_string(), h, txt)
            }
        };

        if self.delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(self.delay_ms)).await;
        }

        let n_chunks = self.chunks.max(1) as usize;
        let parts = split_into_n(&content, n_chunks);
        let gen_id = format!("det-cloud-{seq}");

        for (idx, part) in parts.iter().enumerate() {
            if self.fail_after_chunks > 0 && idx as u32 >= self.fail_after_chunks {
                // Corte abrupto de stream (sem publicar is_final nem erro).
                self.n_err.fetch_add(1, Ordering::SeqCst);
                self.record(CloudReport {
                    seq,
                    req: &req,
                    stage: &stage,
                    hash: &hash,
                    arrival,
                    started,
                    status: "stream_cut",
                    detail: Some("fail_after_chunks atingido"),
                });
                return;
            }
            if idx > 0 && self.chunk_delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(self.chunk_delay_ms)).await;
            }
            let is_final = idx + 1 == parts.len();
            let sample = CloudInferenceResult {
                request_id: req.request_id.clone(),
                seq_num: idx as u32,
                content: (*part).to_string(),
                tool_calls_json: String::new(),
                is_final,
                finish_reason: if is_final { 1 } else { 0 },
                model_used: req.model_name.clone(),
                provider_used: "det-responder-cloud".to_string(),
                generation_id: gen_id.clone(),
                tokens_prompt: if is_final { 10 } else { 0 },
                tokens_completion: if is_final { 5 } else { 0 },
                cost_microusd: 0,
                cost_known: true,
                emitted_at_ns: wall_ns(),
            };
            if let Err(e) = self.res_writer.write(&sample) {
                let msg = format!("falha ao publicar CloudInferenceResult: {e}");
                self.publish_error(&req, 500, "dds_write_failed", &msg, true);
                self.n_err.fetch_add(1, Ordering::SeqCst);
                self.record(CloudReport {
                    seq,
                    req: &req,
                    stage: &stage,
                    hash: &hash,
                    arrival,
                    started,
                    status: "error",
                    detail: Some(&msg),
                });
                return;
            }
        }

        self.n_ok.fetch_add(1, Ordering::SeqCst);
        self.record(CloudReport {
            seq,
            req: &req,
            stage: &stage,
            hash: &hash,
            arrival,
            started,
            status: "ok",
            detail: None,
        });
    }
}

fn split_into_n(s: &str, n: usize) -> Vec<&str> {
    if n <= 1 || s.is_empty() {
        return vec![s];
    }
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let total = chars.len();
    let actual_n = n.min(total.max(1));
    let mut out = Vec::with_capacity(actual_n);
    for i in 0..actual_n {
        let start_idx = i * total / actual_n;
        let end_idx = (i + 1) * total / actual_n;
        let start_b = chars[start_idx].0;
        let end_b = if end_idx >= total {
            s.len()
        } else {
            chars[end_idx].0
        };
        out.push(&s[start_b..end_b]);
    }
    out
}

pub async fn run_cloud(cfg: CloudConfig) -> Result<(), Box<dyn std::error::Error>> {
    let t0 = Instant::now();
    let participant = DomainParticipant::new(cfg.domain)?;
    let publisher = Publisher::new(&participant)?;
    let subscriber = Subscriber::new(&participant)?;

    let qos_req = profiles::cloud_request()?;
    let qos_res = profiles::llm_result()?;
    let qos_status = profiles::server_status()?;

    let req_topic = Topic::<CloudInferenceRequest>::with_qos(
        &participant,
        cloud_inference_topics::CLOUD_REQUEST,
        Some(&qos_req),
    )?;
    let res_topic = Topic::<CloudInferenceResult>::with_qos(
        &participant,
        cloud_inference_topics::CLOUD_RESULT,
        Some(&qos_res),
    )?;
    let err_topic = Topic::<CloudInferenceError>::with_qos(
        &participant,
        cloud_inference_topics::CLOUD_ERROR,
        Some(&qos_req),
    )?;
    let status_topic = Topic::<CloudProviderStatus>::with_qos(
        &participant,
        cloud_inference_topics::CLOUD_PROVIDER_STATUS,
        Some(&qos_status),
    )?;

    let req_reader =
        DataReader::<CloudInferenceRequest>::with_qos(&subscriber, &req_topic, Some(&qos_req))?;
    let res_writer = Arc::new(DataWriter::<CloudInferenceResult>::with_qos(
        &publisher,
        &res_topic,
        Some(&qos_res),
    )?);
    let err_writer = Arc::new(DataWriter::<CloudInferenceError>::with_qos(
        &publisher,
        &err_topic,
        Some(&qos_req),
    )?);
    let status_writer = Arc::new(DataWriter::<CloudProviderStatus>::with_qos(
        &publisher,
        &status_topic,
        Some(&qos_status),
    )?);

    let ep = Arc::new(CloudEndpoint {
        res_writer,
        err_writer,
        t0,
        delay_ms: cfg.delay_ms,
        model_only: cfg.model_only,
        log: Arc::new(orch_common::TraceFile::append(&cfg.log_path)?),
        chunks: cfg.chunks,
        chunk_delay_ms: cfg.chunk_delay_ms,
        fail_after_chunks: cfg.fail_after_chunks,
        fail_every: cfg.fail_every,
        fail_code: cfg.fail_code,
        seq: AtomicU64::new(0),
        n_ok: AtomicU64::new(0),
        n_err: AtomicU64::new(0),
        n_rejected: AtomicU64::new(0),
    });

    let (tx, rx) = tokio::sync::mpsc::channel::<(CloudInferenceRequest, Duration)>(cfg.queue);
    let rx = Arc::new(tokio::sync::Mutex::new(rx));
    let mut workers = Vec::new();
    for _ in 0..cfg.capacity {
        let rx = Arc::clone(&rx);
        let ep = Arc::clone(&ep);
        workers.push(tokio::spawn(async move {
            loop {
                let item = { rx.lock().await.recv().await };
                match item {
                    Some((req, arrival)) => ep.handle(req, arrival).await,
                    None => break,
                }
            }
        }));
    }

    let hb_writer = Arc::clone(&status_writer);
    let hb_cap = cfg.capacity as i32;
    let hb_handle = tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        loop {
            tick.tick().await;
            let _ = hb_writer.write(&CloudProviderStatus {
                gateway_id: "det-responder-cloud".to_string(),
                provider: "det-responder-cloud".to_string(),
                slots_idle: hb_cap,
                slots_processing: 0,
                circuit_state: "closed".to_string(),
                ready: true,
                updated_at_ns: wall_ns(),
            });
        }
    });

    eprintln!(
        "det-responder READY protocol=cloud domain={} delay_ms={} capacity={} queue={} chunks={} log={}",
        cfg.domain, cfg.delay_ms, cfg.capacity, cfg.queue, cfg.chunks, cfg.log_path
    );

    let mut req_stream = Box::pin(req_reader.take_aiter_timeout(200_000_000));
    loop {
        tokio::select! {
            batch = req_stream.next() => {
                match batch {
                    Some(Ok(reqs)) => {
                        for req in reqs {
                            ep.admit(&tx, req);
                        }
                    }
                    Some(Err(e)) => eprintln!("det-responder(cloud) take: {e}"),
                    None => break,
                }
            }
            _ = tokio::signal::ctrl_c() => {
                eprintln!("det-responder(cloud) SIGINT — drenando fila pendente");
                break;
            }
        }
    }

    hb_handle.abort();
    drop(tx);
    let drain = async {
        for w in workers {
            let _ = w.await;
        }
    };
    if tokio::time::timeout(Duration::from_secs(DRAIN_GRACE_S), drain)
        .await
        .is_err()
    {
        eprintln!("det-responder(cloud): graca de dreno esgotada");
    }
    eprintln!(
        "det-responder(cloud) EXIT ok={} err={} rejected_full={}",
        ep.n_ok.load(Ordering::SeqCst),
        ep.n_err.load(Ordering::SeqCst),
        ep.n_rejected.load(Ordering::SeqCst)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::split_into_n;

    #[test]
    fn split_into_n_preserves_full_utf8_content() {
        let text = "olá mundo determinístico — teste UTF-8";
        for n in [1, 2, 3, 5, 10] {
            let parts = split_into_n(text, n);
            assert_eq!(parts.concat(), text);
            assert_eq!(parts.len(), n);
        }
    }
}
