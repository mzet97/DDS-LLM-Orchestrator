//! P1-10 (review de 2026-12-18), com DDS real: prazo do ack do chunk final
//! esgotado → a task vai a FAILED e NENHUM chunk final fantasma fica na malha.
//!
//! Um engine que despeja uma rajada de chunks instantânea deixa o chunk final
//! atrás de milhares de chunks na fila do pool; com o prazo do ack em 1 ms o
//! agente desiste do ack e publica FAILED. O observador (reader cru de
//! `TaskOutput`, no papel de um consumidor que só lê outputs) não pode ver
//! `is_final` — antes via, depois do FAILED.
//!
//! Rode com: `CYCLONEDDS_STATIC=1 cargo test -p agent --features dds --test output_ghost_final -- --nocapture`
#![cfg(feature = "dds")]

use agent::claim::Specialization;
use agent::dds::AgentDds;
use agent::engine::{Chunk, Engine, EngineError, InferRequest};
use agent::AgentConfig;
use cyclonedds::{DataReader, DomainParticipant, Subscriber, Topic};
use dds_contract::generated::dds_llm_orchestrator::{Task, TaskOutput};
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::qos;
use dds_dataspace::DataSpace;
use futures_util::StreamExt;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DOMAIN: u32 = 117;
const TASK_ID: &str = "p1-10-ghost";
/// Chunks da rajada: fica abaixo da fila de 4096 do pool, então nenhum enqueue
/// é rejeitado e a única falha da task é a do ack do final.
const BURST: u32 = 3000;

/// Engine que despeja a rajada inteira de uma vez, sem espera entre chunks.
struct BurstEngine;

impl Engine for BurstEngine {
    fn infer_stream(
        &self,
        _req: InferRequest,
    ) -> Pin<Box<dyn futures_core::Stream<Item = Result<Chunk, EngineError>> + Send>> {
        let chunks = (0..=BURST).map(|i| {
            Ok(Chunk {
                content: String::new(),
                seq_num: i,
                is_final: i == BURST,
                tokens_prompt: 0,
                tokens_completion: 1,
            })
        });
        Box::pin(futures_util::stream::iter(chunks))
    }
}

fn make_task(id: &str) -> Task {
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    Task {
        task_id: id.into(),
        client_id: "p1-10-client".into(),
        assigned_agent: String::new(),
        target_agent: String::new(),
        model_required: 0,
        model_name: "qwen".into(),
        messages_json: r#"[{"role":"user","content":"oi"}]"#.into(),
        temperature: 0.7,
        max_tokens: 16,
        stream: true,
        status: 0,
        priority: 5,
        created_at_ns: now_ns,
        assigned_at_ns: 0,
        started_at_ns: 0,
        completed_at_ns: 0,
        deadline_ns: now_ns + 120_000_000_000,
        retry_count: 0,
        finish_reason: String::new(),
        t_serialization_ns: 0,
        t_transport_send_ns: 0,
        t_agent_queue_ns: 0,
        t_inference_ns: 0,
        t_transport_return_ns: 0,
        t_deserialization_ns: 0,
    }
}

/// Observador cru de `TaskOutput` (criado ANTES da task): conta chunks não
/// finais e finais vistos na malha para a task do teste.
async fn spawn_observer() -> Arc<(AtomicUsize, AtomicUsize)> {
    let seen = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
    let participant = DomainParticipant::new(DOMAIN).unwrap();
    let subscriber = Subscriber::new(&participant).unwrap();
    let q = qos::profiles::task_output(None).unwrap();
    let topic =
        Topic::<TaskOutput>::with_qos(&participant, dds_contract::topics::TASK_OUTPUT, Some(&q))
            .unwrap();
    let reader = DataReader::<TaskOutput>::with_qos(&subscriber, &topic, Some(&q)).unwrap();
    let seen_task = Arc::clone(&seen);
    // As entidades precisam viver enquanto o observador rodar.
    let keep = (participant, subscriber, topic);
    tokio::spawn(async move {
        let _keep = keep;
        loop {
            let mut got = false;
            while let Ok(Some(s)) = reader.take_next() {
                got = true;
                if s.data.task_id == TASK_ID {
                    if s.data.is_final {
                        seen_task.1.fetch_add(1, Ordering::SeqCst);
                    } else {
                        seen_task.0.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }
            if !got {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }
    });
    tokio::time::sleep(Duration::from_millis(500)).await; // match com o writer
    seen
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn ack_do_final_esgotado_publica_failed_sem_final_fantasma() {
    // Prazo do ack de 1 ms: a rajada deixa o final segundos atrás na fila.
    std::env::set_var("AGENT_FINAL_WRITE_ACK_TIMEOUT_MS", "1");
    let _ = tracing_subscriber::fmt().with_env_filter("info").try_init();

    let orq = DataSpace::new(DOMAIN, DataSpace::STRENGTH_CLIENT).unwrap();
    // Alimenta o cache de outputs e o de agentes, como o cliente real faz.
    let mut out_stream = Box::pin(orq.stream_task_outputs());
    let out_feeder = tokio::spawn(async move { while out_stream.next().await.is_some() {} });
    let mut agent_stream = Box::pin(orq.stream_agent_states());
    let agent_feeder = tokio::spawn(async move { while agent_stream.next().await.is_some() {} });
    let mut task_stream = Box::pin(orq.stream_tasks());
    let task_feeder = tokio::spawn(async move { while task_stream.next().await.is_some() {} });
    let seen = spawn_observer().await;

    let config = AgentConfig {
        agent_id: "agent-p1-10".into(),
        hostname: "testhost".into(),
        model: "qwen".into(),
        specialization: Specialization::Text,
        slots: 1,
        dds_domain: DOMAIN,
        target_agent_prefix: String::new(),
    };
    let runtime = Arc::new(AgentDds::new(config).unwrap());
    let _hb = runtime.clone().spawn_heartbeat(Duration::from_secs(5));
    let runtime2 = Arc::clone(&runtime);
    let claim_loop = tokio::spawn(async move { runtime2.run(Arc::new(BurstEngine)).await });

    tokio::time::sleep(Duration::from_millis(2500)).await; // settle: agente assina Tasks
    orq.write_task(make_task(TASK_ID)).await.unwrap();

    // A task tem que chegar a FAILED com a causa do ack.
    let t0 = Instant::now();
    let deadline = t0 + Duration::from_secs(60);
    let terminal = loop {
        if let Ok(Some(t)) = orq.read_task(TASK_ID).await {
            if t.status >= 3 {
                break (*t).clone();
            }
        }
        assert!(
            Instant::now() < deadline,
            "task não chegou a terminal em 60 s"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(
        terminal.status, 4,
        "ack esgotado tem que ir a FAILED (veio status {})",
        terminal.status
    );
    assert!(
        terminal
            .finish_reason
            .contains("aguardando ack do write final"),
        "causa inesperada: {}",
        terminal.finish_reason
    );

    // O worker só chega ao final na fila depois de drenar a rajada: espera o
    // pool ficar ocioso (todo pedido enfileirado já foi escrito, pulado ou
    // falhou).
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let s = runtime.writer_pool_stats();
        if s.submitted == s.completed + s.output_ghost_final + s.failed {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "o pool não drenou a rajada em 60 s; stats: {s:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Janela para qualquer final tardio (fantasma) aparecer na malha.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let stats = runtime.writer_pool_stats();
    let (non_final, final_) = (seen.0.load(Ordering::SeqCst), seen.1.load(Ordering::SeqCst));
    println!(
        "[P1-10] stats do pool: {stats:?} | observador: não finais={non_final} finais={final_}"
    );

    assert_eq!(
        stats.output_ghost_final, 1,
        "final com ack abandonado tinha que ser pulado"
    );
    assert_eq!(
        stats.output_ack_timeouts, 1,
        "o prazo esgotado é contado no pool"
    );
    assert_eq!(
        stats.submitted,
        u64::from(BURST) + 1,
        "rajada inteira + final enfileirados"
    );
    assert_eq!(
        stats.failed, 0,
        "nenhum chunk falhou definitivamente: {stats:?}"
    );
    assert_eq!(
        stats.completed,
        u64::from(BURST),
        "todos os chunks não finais escritos; o final pulado não é completed: {stats:?}"
    );
    assert_eq!(
        stats.output_write_retries, 0,
        "sem erro transiente neste cenário: {stats:?}"
    );
    assert!(non_final > 0, "observador não viu nenhum chunk da task");
    assert_eq!(final_, 0, "chunk final fantasma publicado depois do FAILED");

    claim_loop.abort();
    out_feeder.abort();
    agent_feeder.abort();
    task_feeder.abort();
    orq.shutdown().await.unwrap();
}
