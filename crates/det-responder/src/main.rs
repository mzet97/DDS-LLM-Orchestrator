//! `det-responder` — backend determinístico de benchmark no caminho DDS real.
//!
//! Fiação: tópicos `LLM.*` com os perfis QoS de produção, fila limitada,
//! atendentes limitados e log JSONL. A derivação da fixture vive em
//! [`fixture`]; o atendimento, em [`endpoint`] (com as divergências de
//! paridade vs o stub HTTP Python documentadas no header daquele módulo).
//!
//! Os timestamps do log são relativos ao t0 do processo (o driver usa epoch
//! ns — ver doc de [`endpoint`]).
//!
//! Uso: `det-responder -- --domain 78 --delay-ms 5 --capacity 4 --log resp.jsonl`

mod cloud;
mod endpoint;
mod fixture;

use cyclonedds::{DataReader, DataWriter, DomainParticipant, Publisher, Subscriber, Topic};
use dds_contract::generated::orchestrator::{
    LLMInferenceError, LLMInferenceRequest, LLMInferenceResult,
};
use dds_contract::topics;
use dds_dataspace::qos::profiles;
use endpoint::Endpoint;
use futures_util::StreamExt;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Graça máxima do dreno pós-SIGINT (REQ/T-820-14): pendências na fila são
/// concluídas dentro deste teto; o valor espelha o timeout do stub HTTP
/// Python (30 s) — pendências mais velhas já foram abandonadas pelos
/// clientes (timeout do driver = 30 s).
const DRAIN_GRACE_S: u64 = 30;

struct Config {
    protocol: String,
    domain: u32,
    delay_ms: u64,
    capacity: usize,
    queue: usize,
    model_only: Option<String>,
    log_path: String,
    chunks: u32,
    chunk_delay_ms: u64,
    fail_after_chunks: u32,
    fail_every: u64,
    fail_code: i32,
}

fn parse_args() -> Result<Config, String> {
    let args: Vec<String> = std::env::args().collect();
    let mut cfg = Config {
        protocol: String::from("legacy"),
        domain: 78,
        delay_ms: 5,
        capacity: 4,
        queue: 64,
        model_only: None,
        log_path: String::from("det-responder.jsonl"),
        chunks: 2,
        chunk_delay_ms: 0,
        fail_after_chunks: 0,
        fail_every: 0,
        fail_code: 500,
    };
    let mut i = 1;
    while i < args.len() {
        let val = |i: usize| -> Result<String, String> {
            args.get(i + 1)
                .cloned()
                .ok_or_else(|| format!("{} exige valor", args[i]))
        };
        match args[i].as_str() {
            "--protocol" => cfg.protocol = val(i)?,
            "--domain" => cfg.domain = val(i)?.parse().map_err(|e| format!("domain: {e}"))?,
            "--delay-ms" => cfg.delay_ms = val(i)?.parse().map_err(|e| format!("delay: {e}"))?,
            "--capacity" => cfg.capacity = val(i)?.parse().map_err(|e| format!("capacity: {e}"))?,
            "--queue" => cfg.queue = val(i)?.parse().map_err(|e| format!("queue: {e}"))?,
            "--model" => cfg.model_only = Some(val(i)?),
            "--log" => cfg.log_path = val(i)?,
            "--chunks" => cfg.chunks = val(i)?.parse().map_err(|e| format!("chunks: {e}"))?,
            "--chunk-delay-ms" => {
                cfg.chunk_delay_ms = val(i)?
                    .parse()
                    .map_err(|e| format!("chunk-delay-ms: {e}"))?
            }
            "--fail-after-chunks" => {
                cfg.fail_after_chunks = val(i)?
                    .parse()
                    .map_err(|e| format!("fail-after-chunks: {e}"))?
            }
            "--fail-every" => {
                cfg.fail_every = val(i)?.parse().map_err(|e| format!("fail-every: {e}"))?
            }
            "--fail-code" => {
                cfg.fail_code = val(i)?.parse().map_err(|e| format!("fail-code: {e}"))?
            }
            other => return Err(format!("argumento desconhecido: {other}")),
        }
        i += 2;
    }
    if cfg.capacity == 0 {
        return Err("capacity deve ser >= 1".to_string());
    }
    if cfg.protocol != "legacy" && cfg.protocol != "cloud" {
        return Err(format!(
            "protocolo invalido: '{}' (use legacy ou cloud)",
            cfg.protocol
        ));
    }
    Ok(cfg)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cfg = parse_args().map_err(|e| {
        format!("uso: det-responder -- [--protocol legacy|cloud] --domain N [--delay-ms D --capacity C --queue Q --model M --log F --chunks K --chunk-delay-ms Ms --fail-after-chunks K --fail-every N --fail-code C]\n{e}")
    })?;
    if cfg.protocol == "cloud" {
        return cloud::run_cloud(cloud::CloudConfig {
            domain: cfg.domain,
            delay_ms: cfg.delay_ms,
            capacity: cfg.capacity,
            queue: cfg.queue,
            model_only: cfg.model_only,
            log_path: cfg.log_path,
            chunks: cfg.chunks,
            chunk_delay_ms: cfg.chunk_delay_ms,
            fail_after_chunks: cfg.fail_after_chunks,
            fail_every: cfg.fail_every,
            fail_code: cfg.fail_code,
        })
        .await;
    }
    let t0 = Instant::now();

    let participant = DomainParticipant::new(cfg.domain)?;
    let publisher = Publisher::new(&participant)?;
    let subscriber = Subscriber::new(&participant)?;
    let qos = profiles::llm()?;
    let qos_result = profiles::llm_result()?;
    let req_topic =
        Topic::<LLMInferenceRequest>::with_qos(&participant, topics::LLM_REQUEST, Some(&qos))?;
    let res_topic =
        Topic::<LLMInferenceResult>::with_qos(&participant, topics::LLM_RESULT, Some(&qos_result))?;
    let err_topic =
        Topic::<LLMInferenceError>::with_qos(&participant, topics::LLM_ERROR, Some(&qos))?;
    let req_reader =
        DataReader::<LLMInferenceRequest>::with_qos(&subscriber, &req_topic, Some(&qos))?;
    let res_writer = Arc::new(DataWriter::<LLMInferenceResult>::with_qos(
        &publisher,
        &res_topic,
        Some(&qos_result),
    )?);
    let err_writer = Arc::new(DataWriter::<LLMInferenceError>::with_qos(
        &publisher,
        &err_topic,
        Some(&qos),
    )?);

    let ep = Arc::new(Endpoint {
        res_writer,
        err_writer,
        t0,
        delay_ms: cfg.delay_ms,
        model_only: cfg.model_only,
        log: Arc::new(orch_common::TraceFile::append(&cfg.log_path)?),
        seq: AtomicU64::new(0),
        n_ok: AtomicU64::new(0),
        n_err: AtomicU64::new(0),
        n_rejected: AtomicU64::new(0),
    });

    let (tx, rx) =
        tokio::sync::mpsc::channel::<(LLMInferenceRequest, std::time::Duration)>(cfg.queue);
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

    eprintln!(
        "det-responder READY domain={} delay_ms={} capacity={} queue={} log={} log_ns=relative_to_t0",
        cfg.domain, cfg.delay_ms, cfg.capacity, cfg.queue, cfg.log_path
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
                    Some(Err(e)) => eprintln!("det-responder take: {e}"),
                    None => break,
                }
            }
            _ = tokio::signal::ctrl_c() => {
                eprintln!("det-responder SIGINT — parando de aceitar; drenando fila pendente");
                break;
            }
        }
    }

    // Encerramento gracioso (REQ/T-820-14): fecha a fila para novas admissões,
    // drena as pendências com graça limitada e registra os contadores finais.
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
        eprintln!(
            "det-responder: graça de dreno de {DRAIN_GRACE_S}s esgotada — pendências abandonadas"
        );
    }
    eprintln!(
        "det-responder EXIT ok={} err={} rejected_full={}",
        ep.n_ok.load(std::sync::atomic::Ordering::SeqCst),
        ep.n_err.load(std::sync::atomic::Ordering::SeqCst),
        ep.n_rejected.load(std::sync::atomic::Ordering::SeqCst)
    );
    Ok(())
}
