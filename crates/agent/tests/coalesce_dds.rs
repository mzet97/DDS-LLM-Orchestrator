//! FIX11/FIX14 — comparação da coalescência LIGADA × DESLIGADA com `AgentDds`
//! real (DDS real, inferência simulada, zero gasto).
//!
//! Mede, no mesmo workload (200 deltas de 64 bytes), quantos chunks de
//! `TaskOutput` chegam ao cliente e prova que o conteúdo montado é idêntico,
//! a sequência é contígua a partir de 0 e há exatamente um `is_final`.
//!
//! `CYCLONEDDS_STATIC=1 cargo test -p agent --features dds --test coalesce_dds -- --test-threads=1 --nocapture`
#![cfg(feature = "dds")]

use agent::claim::Specialization;
use agent::coalesce::CoalescingConfig;
use agent::dds::AgentDds;
use agent::engine::{Chunk, Engine, EngineError, InferRequest};
use agent::AgentConfig;
use async_stream::stream;
use dds_contract::generated::dds_llm_orchestrator::Task;
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::DataSpace;
use futures_core::Stream;
use futures_util::StreamExt;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DELTAS: u32 = 200;
const BYTES_PER_DELTA: usize = 64;

/// Engine que emite muitos deltas pequenos e encerra.
struct ManyDeltas {
    chunks: u32,
    bytes: usize,
}

impl Engine for ManyDeltas {
    fn infer_stream(
        &self,
        _req: InferRequest,
    ) -> Pin<Box<dyn Stream<Item = Result<Chunk, EngineError>> + Send>> {
        let n = self.chunks;
        let b = self.bytes;
        Box::pin(stream! {
            for i in 0..n {
                yield Ok(Chunk {
                    content: "x".repeat(b),
                    seq_num: i,
                    is_final: i == n - 1,
                    tokens_prompt: 1,
                    tokens_completion: 1,
                });
            }
        })
    }
}

fn make_task(id: &str) -> Task {
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    Task {
        task_id: id.into(),
        client_id: "coalesce-client".into(),
        assigned_agent: String::new(),
        target_agent: String::new(),
        model_required: 0,
        model_name: "deepseek/deepseek-v4.1-flash-1017".into(),
        messages_json: r#"[{"role":"user","content":"oi"}]"#.into(),
        temperature: 0.1,
        max_tokens: 64,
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

fn agent_cfg(id: &str, domain: u32) -> AgentConfig {
    AgentConfig {
        agent_id: id.into(),
        hostname: "coalesce-host".into(),
        model: "deepseek/deepseek-v4.1-flash-1017".into(),
        specialization: Specialization::Text,
        slots: 1,
        dds_domain: domain,
        target_agent_prefix: String::new(),
    }
}

/// Roda um caso completo e devolve `(nº de chunks, conteúdo montado)`.
async fn run_case(
    domain: u32,
    task_id: &str,
    agent_id: &str,
    coalescing: Option<CoalescingConfig>,
) -> (usize, String) {
    let orq = DataSpace::new(domain, DataSpace::STRENGTH_CLIENT).unwrap();
    let mut out_stream = Box::pin(orq.stream_task_outputs());
    let out_feeder = tokio::spawn(async move { while out_stream.next().await.is_some() {} });
    let mut task_stream = Box::pin(orq.stream_tasks());
    let task_feeder = tokio::spawn(async move { while task_stream.next().await.is_some() {} });
    let mut agent_stream = Box::pin(orq.stream_agent_states());
    let agent_feeder = tokio::spawn(async move { while agent_stream.next().await.is_some() {} });

    let mut built = AgentDds::new(agent_cfg(agent_id, domain)).unwrap();
    if let Some(cfg) = coalescing {
        built = built.with_coalescing(cfg);
    }
    let a = Arc::new(built);
    let hb = a.clone().spawn_heartbeat(Duration::from_secs(5));
    let a2 = a.clone();
    let loop_a = tokio::spawn(async move {
        a2.run(Arc::new(ManyDeltas {
            chunks: DELTAS,
            bytes: BYTES_PER_DELTA,
        }))
        .await
    });

    tokio::time::sleep(Duration::from_millis(2_000)).await;
    orq.write_task(make_task(task_id)).await.unwrap();

    let deadline = Instant::now() + Duration::from_secs(40);
    let mut done = false;
    while Instant::now() < deadline {
        if let Ok(tasks) = orq.all_tasks().await {
            if let Some(t) = tasks.iter().find(|t| t.task_id == task_id) {
                if t.status == 3 {
                    done = true;
                    break;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(done, "task {task_id} nao chegou a DONE");

    let mut outs = orq.read_task_outputs(task_id).await.unwrap();
    outs.sort_by_key(|o| o.seq_num);
    // contiguidade a partir de 0 e exatamente um `is_final` (o último)
    for (i, o) in outs.iter().enumerate() {
        assert_eq!(
            o.seq_num as usize, i,
            "sequencia nao contigua a partir de 0"
        );
    }
    let finals = outs.iter().filter(|o| o.is_final).count();
    assert_eq!(finals, 1, "esperava exatamente um chunk final");
    assert!(
        outs.last().map(|o| o.is_final).unwrap_or(false),
        "o final deve ser o ultimo"
    );
    let content: String = outs.iter().map(|o| o.content.as_str()).collect();
    let n = outs.len();

    loop_a.abort();
    hb.abort();
    out_feeder.abort();
    task_feeder.abort();
    agent_feeder.abort();
    orq.shutdown().await.unwrap();
    drop(a);
    (n, content)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn coalescing_reduces_chunks_and_preserves_content() {
    let (off_chunks, off_content) = run_case(95, "coalesce-off-1", "coal-off", None).await;
    let (on_chunks, on_content) = run_case(
        96,
        "coalesce-on-1",
        "coal-on",
        Some(CoalescingConfig {
            target_chunk_bytes: 4_096,
            max_chunk_bytes: 16_384,
            flush_interval: Duration::from_millis(25),
            ..CoalescingConfig::default()
        }),
    )
    .await;

    println!("chunks sem coalescencia: {off_chunks}");
    println!("chunks com coalescencia: {on_chunks}");
    println!(
        "bytes de conteudo: {} / {}",
        off_content.len(),
        on_content.len()
    );

    assert_eq!(
        off_content, on_content,
        "o conteudo montado tem de ser IDENTICO com e sem coalescencia"
    );
    assert_eq!(
        off_content.len(),
        DELTAS as usize * BYTES_PER_DELTA,
        "todo o conteudo dos deltas tem de chegar"
    );
    assert_eq!(
        off_chunks, DELTAS as usize,
        "sem coalescencia: um chunk por delta"
    );
    assert!(
        on_chunks < off_chunks,
        "a coalescencia tem de reduzir o numero de chunks ({on_chunks} vs {off_chunks})"
    );
}
