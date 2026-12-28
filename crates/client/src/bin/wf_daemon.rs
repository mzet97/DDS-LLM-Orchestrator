//! `wf-daemon`: executor persistente nativo de DAG em Rust (Fase 919 A5).
//!
//! Mantém um único `Arc<DdsClientDds>` persistente (reúso total de
//! `DomainParticipant`, `DataWriter<Task>`, `DataReader<TaskOutput>`,
//! `SharedWaitSet` e roteamento `DashMap` O(1)) e executa todo o ciclo de vida
//! do DAG (criação, dependências, fork/join, montagem de prompts, timeout e
//! conclusão) 100% em Rust — zero idas ao Python durante o grafo ou o lote.
//!
//! Uso: `wf-daemon <domain> [--timeout-ms N] [--event-channel-capacity N]`
//!
//! Protocolo JSONL sobre stdin/stdout:
//! - Inicialização: `{"ready":true,"domain":<D>,"pid":<PID>,"participant_id":"wf-daemon-<PID>","mode":"rust-native-dag-daemon"}`
//! - Workflow único:
//!   `{"type":"workflow","req_id":"w1","structure":"seq_3","entry":"...","model":"det-v1","timeout_ms":30000}`
//! - Lote concorrente nativo (toda a concorrência e relógio monotônico em Rust):
//!   `{"type":"batch","req_id":"b1","structure":"seq_3","entries":["..."],"concurrency":8,"model":"det-v1","timeout_ms":30000}`

use client::dag_runner::{
    execute_batch_native, execute_dag_native, BatchExecOptions, DagExecOptions, DagSpec,
    StageFuture, StageOutcome, StageRequest, StageSubmitter,
};
use client::dds_impl::DdsClientDds;
use client::{ClientConfig, DdsClient};
use serde::Deserialize;
use std::io::Write;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::Mutex;

struct DdsStageSubmitter {
    dds: Arc<DdsClientDds>,
    helper: Arc<DdsClient>,
}

impl StageSubmitter for DdsStageSubmitter {
    fn submit_stage(&self, req: StageRequest) -> StageFuture<'_> {
        Box::pin(async move {
            let mut task = self
                .helper
                .create_task(&req.model, &req.messages_json, 5, false);
            task.temperature = req.temperature;
            task.max_tokens = req.max_tokens;
            if !req.target_agent.is_empty() {
                task.target_agent = req.target_agent;
            }
            let now_ns = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64;
            task.deadline_ns = now_ns.saturating_add(req.timeout_ms.saturating_mul(1_000_000));
            let r = self
                .dds
                .submit(task)
                .await
                .map_err(|e| format!("erro DDS submit ({}): {e}", req.stage))?;
            if !r.success {
                return Err(format!("task {} retornou success=false", r.task_id));
            }
            Ok(StageOutcome {
                task_id: r.task_id,
                content: r.content,
                latency_ms: r.latency_ms,
            })
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum DaemonReq {
    Workflow {
        req_id: String,
        #[serde(default = "default_structure")]
        structure: String,
        #[serde(default)]
        custom_spec: Option<DagSpec>,
        entry: String,
        #[serde(default = "default_model")]
        model: String,
        #[serde(default)]
        tag: String,
        #[serde(default)]
        temperature: Option<f32>,
        #[serde(default)]
        max_tokens: Option<u32>,
        #[serde(default)]
        timeout_ms: Option<u64>,
        #[serde(default)]
        target_agent: String,
    },
    Batch {
        req_id: String,
        #[serde(default = "default_structure")]
        structure: String,
        #[serde(default)]
        custom_spec: Option<DagSpec>,
        entries: Vec<String>,
        concurrency: usize,
        #[serde(default = "default_model")]
        model: String,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
}

fn default_structure() -> String {
    "seq_3".to_string()
}

fn default_model() -> String {
    "det-v1".to_string()
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("uso: wf-daemon <domain> [--timeout-ms N] [--event-channel-capacity N]");
        std::process::exit(2);
    }
    let domain: u32 = args[1].parse()?;
    let mut default_timeout_ms = 60_000u64;
    let mut event_channel_capacity = client::DEFAULT_EVENT_CHANNEL_CAPACITY;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--timeout-ms" => {
                default_timeout_ms = args.get(i + 1).ok_or("--timeout-ms exige valor")?.parse()?;
                i += 2;
            }
            "--event-channel-capacity" => {
                event_channel_capacity = args
                    .get(i + 1)
                    .ok_or("--event-channel-capacity exige valor")?
                    .parse()?;
                i += 2;
            }
            other => return Err(format!("argumento desconhecido: {other}").into()),
        }
    }

    let pid = std::process::id();
    let participant_id = format!("wf-daemon-{pid}");
    let config = ClientConfig {
        client_id: participant_id.clone(),
        dds_domain: domain,
        timeout_ms: default_timeout_ms,
        event_channel_capacity,
    };
    let helper = Arc::new(DdsClient::new(config.clone()));
    let dds_client = Arc::new(DdsClientDds::new(config)?);
    let submitter = Arc::new(DdsStageSubmitter {
        dds: Arc::clone(&dds_client),
        helper,
    });
    let stdout = Arc::new(Mutex::new(std::io::stdout()));

    {
        let mut out = stdout.lock().await;
        writeln!(
            out,
            "{}",
            serde_json::json!({
                "ready": true,
                "domain": domain,
                "pid": pid,
                "participant_id": participant_id,
                "mode": "rust-native-dag-daemon"
            })
        )?;
        out.flush()?;
    }

    let stdin = BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();
    let mut handles = tokio::task::JoinSet::new();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: DaemonReq = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let mut out = stdout.lock().await;
                writeln!(
                    out,
                    "{}",
                    serde_json::json!({"req_id": "", "success": false, "error": format!("json invalido: {e}")})
                )?;
                out.flush()?;
                continue;
            }
        };

        let sub = Arc::clone(&submitter);
        let dds = Arc::clone(&dds_client);
        let out_lock = Arc::clone(&stdout);
        let pid_str = participant_id.clone();

        handles.spawn(async move {
            let payload = match req {
                DaemonReq::Workflow {
                    req_id,
                    structure,
                    custom_spec,
                    entry,
                    model,
                    tag,
                    temperature,
                    max_tokens,
                    timeout_ms,
                    target_agent,
                } => {
                    let spec_res = match custom_spec {
                        Some(s) => Ok(s),
                        None => DagSpec::canonical(&structure),
                    };
                    match spec_res {
                        Ok(spec) => {
                            let t_ms = timeout_ms.unwrap_or(default_timeout_ms);
                            let opts = DagExecOptions {
                                workflow_id: req_id.clone(),
                                entry,
                                model,
                                tag,
                                temperature: temperature.unwrap_or(0.0),
                                max_tokens: max_tokens.unwrap_or(128),
                                node_timeout_ms: t_ms,
                                workflow_timeout_ms: t_ms.saturating_mul(2),
                                target_agent,
                            };
                            match execute_dag_native(&spec, opts, sub).await {
                                Ok(r) => serde_json::json!({
                                    "req_id": req_id,
                                    "success": true,
                                    "participant_id": pid_str,
                                    "output_bytes_peak": dds.output_bytes_peak(),
                                    "result": r,
                                }),
                                Err(e) => serde_json::json!({
                                    "req_id": req_id,
                                    "success": false,
                                    "participant_id": pid_str,
                                    "error": e,
                                }),
                            }
                        }
                        Err(e) => serde_json::json!({
                            "req_id": req_id,
                            "success": false,
                            "participant_id": pid_str,
                            "error": e,
                        }),
                    }
                }
                DaemonReq::Batch {
                    req_id,
                    structure,
                    custom_spec,
                    entries,
                    concurrency,
                    model,
                    timeout_ms,
                } => {
                    let spec_res = match custom_spec {
                        Some(s) => Ok(s),
                        None => DagSpec::canonical(&structure),
                    };
                    match spec_res {
                        Ok(spec) => {
                            let t_ms = timeout_ms.unwrap_or(default_timeout_ms);
                            let br = execute_batch_native(
                                Arc::new(spec),
                                BatchExecOptions {
                                    batch_id: req_id.clone(),
                                    entries,
                                    concurrency,
                                    model,
                                    node_timeout_ms: t_ms,
                                    workflow_timeout_ms: t_ms.saturating_mul(2),
                                },
                                sub,
                            )
                            .await;
                            serde_json::json!({
                                "req_id": req_id,
                                "success": br.errors == 0,
                                "participant_id": pid_str,
                                "output_bytes_peak": dds.output_bytes_peak(),
                                "batch": br,
                            })
                        }
                        Err(e) => serde_json::json!({
                            "req_id": req_id,
                            "success": false,
                            "participant_id": pid_str,
                            "error": e,
                        }),
                    }
                }
            };

            let mut out = out_lock.lock().await;
            let _ = writeln!(out, "{payload}");
            let _ = out.flush();
        });
    }

    while handles.join_next().await.is_some() {}
    Ok(())
}
