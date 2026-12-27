//! `submit-daemon`: cliente DDS persistente (JSONL sobre stdin/stdout) para
//! submissão concorrente sem custo de criação de `DomainParticipant`/SEDP por
//! chamada (Fase 916).
//!
//! Uso: `submit-daemon <domain> [--timeout-ms N] [--event-channel-capacity N]`
//!
//! Protocolo:
//! - Ao inicializar o participante DDS, imprime `{"ready":true,"domain":<D>}` em stdout.
//! - Lê linhas JSON em stdin:
//!   `{"req_id":"...","model":"det-v1","messages":[...],"temperature":0.0,"max_tokens":128,"timeout_ms":30000,"target_agent":""}`
//! - Despacha cada linha concorrentemente em uma task Tokio sobre o mesmo
//!   `Arc<DdsClientDds>` e escreve a resposta JSON em stdout correlacionada por `req_id`.

use client::dds_impl::DdsClientDds;
use client::{ClientConfig, DdsClient};
use serde::Deserialize;
use std::io::{BufWriter, Write};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;

#[derive(Debug, Deserialize)]
struct SubmitReq {
    req_id: String,
    model: String,
    messages: serde_json::Value,
    #[serde(default)]
    temperature: Option<f32>,
    #[serde(default)]
    max_tokens: Option<u32>,
    #[serde(default)]
    stream: bool,
    #[serde(default)]
    target_agent: String,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("uso: submit-daemon <domain> [--timeout-ms N] [--event-channel-capacity N]");
        std::process::exit(2);
    }
    let domain: u32 = args[1].parse()?;
    let mut timeout_ms = 60_000u64;
    let mut event_channel_capacity = client::DEFAULT_EVENT_CHANNEL_CAPACITY;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--timeout-ms" => {
                timeout_ms = args.get(i + 1).ok_or("--timeout-ms exige valor")?.parse()?;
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

    let config = ClientConfig {
        client_id: format!("submit-daemon-{}", std::process::id()),
        dds_domain: domain,
        timeout_ms,
        event_channel_capacity,
    };
    let helper = Arc::new(DdsClient::new(config.clone()));
    let dds_client = Arc::new(DdsClientDds::new(config)?);

    // Canal dedicado para escrita em stdout numa thread bloqueante própria:
    // evita `tokio::sync::Mutex<Stdout>` + `flush()` bloqueando worker threads.
    let (out_tx, mut out_rx) = mpsc::channel::<String>(4096);
    let writer_thread = std::thread::Builder::new()
        .name("submit-daemon-stdout".into())
        .spawn(move || {
            let stdout = std::io::stdout();
            let mut writer = BufWriter::with_capacity(64 * 1024, stdout.lock());
            while let Some(mut line) = out_rx.blocking_recv() {
                if !line.ends_with('\n') {
                    line.push('\n');
                }
                if writer.write_all(line.as_bytes()).is_err() {
                    break;
                }
                // Drena respostas prontas em rajada antes de um único flush.
                while let Ok(mut more) = out_rx.try_recv() {
                    if !more.ends_with('\n') {
                        more.push('\n');
                    }
                    if writer.write_all(more.as_bytes()).is_err() {
                        return;
                    }
                }
                if writer.flush().is_err() {
                    break;
                }
            }
            let _ = writer.flush();
        })?;

    let ready_line = serde_json::json!({"ready": true, "domain": domain}).to_string();
    let _ = out_tx.send(ready_line).await;

    let stdin = BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();
    let mut handles = tokio::task::JoinSet::new();

    loop {
        tokio::select! {
            // Reap contínuo de tasks concluídas: sem isto o `JoinSet` retinha
            // todas as 50k+ entradas concluídas na RAM até o EOF de stdin.
            Some(_) = handles.join_next(), if !handles.is_empty() => {
                while handles.try_join_next().is_some() {}
            }
            next = lines.next_line() => {
                let Some(line) = next? else {
                    break;
                };
                while handles.try_join_next().is_some() {}
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let req: SubmitReq = match serde_json::from_str(trimmed) {
                    Ok(r) => r,
                    Err(e) => {
                        let msg = serde_json::json!({
                            "req_id": "",
                            "success": false,
                            "error": format!("json invalido: {e}")
                        }).to_string();
                        let _ = out_tx.send(msg).await;
                        continue;
                    }
                };

                let dds = Arc::clone(&dds_client);
                let hlp = Arc::clone(&helper);
                let tx = out_tx.clone();
                handles.spawn(async move {
                    let messages_json = req.messages.to_string();
                    let mut task = hlp.create_task(&req.model, &messages_json, 5, req.stream);
                    task.temperature = req.temperature.unwrap_or(0.0);
                    task.max_tokens = req.max_tokens.unwrap_or(128);
                    if !req.target_agent.is_empty() {
                        task.target_agent = req.target_agent;
                    }
                    if let Some(t_ms) = req.timeout_ms {
                        let now_ns = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos() as u64;
                        task.deadline_ns = now_ns.saturating_add(t_ms.saturating_mul(1_000_000));
                    }
                    let payload = match dds.submit(task).await {
                        Ok(r) => serde_json::json!({
                            "req_id": req.req_id,
                            "task_id": r.task_id,
                            "content": r.content,
                            "success": r.success,
                            "latency_ms": r.latency_ms,
                            "ttfc_ms": r.ttfc_ms,
                            "tokens_prompt": r.tokens_prompt,
                            "tokens_completion": r.tokens_completion,
                            "output_bytes_peak": dds.output_bytes_peak(),
                        }),
                        Err(e) => serde_json::json!({
                            "req_id": req.req_id,
                            "success": false,
                            "error": e.to_string(),
                        }),
                    };
                    let _ = tx.send(payload.to_string()).await;
                });
            }
        }
    }

    while handles.join_next().await.is_some() {}
    drop(out_tx);
    let _ = writer_thread.join();
    Ok(())
}
