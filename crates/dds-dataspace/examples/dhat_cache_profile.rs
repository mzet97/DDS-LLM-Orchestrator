//! Profiling de alocações de heap via DHAT (feature opt-in `dhat-heap`).
//!
//! Mede exatamente blocos e bytes alocados no hot-path de `TopicCaches`
//! (stream de 2048 chunks + 200 upserts de task) sem contaminar o build de produção.
//!
//! Execute:
//! `cargo run --profile profiling -p dds-dataspace --features dhat-heap --example dhat_cache_profile`

#[cfg(feature = "dhat-heap")]
#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

use dds_contract::generated::dds_llm_orchestrator::{Task, TaskOutput};
use dds_dataspace::cache::TopicCaches;

fn main() {
    #[cfg(feature = "dhat-heap")]
    let _profiler = dhat::Profiler::new_heap();

    let caches = TopicCaches::new();
    for i in 0..200u32 {
        let _ = caches.upsert_task(Task {
            task_id: format!("task-dhat-{i:04}"),
            status: 0,
            ..Task::default()
        });
    }
    for seq in 0..2048u32 {
        let (_, accepted) = caches.push_output(TaskOutput {
            task_id: "task-dhat-stream".to_string(),
            seq_num: seq,
            content: format!("chunk-{seq}-conteudo-de-inferencia-para-profiling-dhat"),
            is_final: seq == 2047,
            finish_reason: if seq == 2047 { 1 } else { 0 },
            agent_id: "agent-dhat-01".to_string(),
            token_count: seq + 1,
            emitted_at_ns: (seq as u64 + 1) * 1000,
        });
        assert!(accepted);
    }
    let assembled = caches.outputs_of("task-dhat-stream");
    assert_eq!(assembled.len(), 2048);
    println!(
        "dhat_cache_profile concluido: chunks={} output_bytes={}",
        assembled.len(),
        caches.output_bytes()
    );
}
