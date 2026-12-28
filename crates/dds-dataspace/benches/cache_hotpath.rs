//! Microbenchmark estatístico (Criterion.rs) do hot-path de `TopicCaches`
//! (`dds-dataspace/src/cache.rs`):
//! - `push_output` em streams de 64, 512 e 2048 chunks (mede O(N^2) vs O(log N))
//! - `push_output` com dedup/reentrega do último chunk
//! - `outputs_of` + leitura de `Task` sob cache populado
//!
//! Execute:
//! `cargo bench -p dds-dataspace --bench cache_hotpath`

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use dds_contract::generated::dds_llm_orchestrator::{Task, TaskOutput};
use dds_dataspace::cache::TopicCaches;
use std::hint::black_box;

fn make_chunk(task_id: &str, seq: u32, is_final: bool) -> TaskOutput {
    TaskOutput {
        task_id: task_id.to_string(),
        seq_num: seq,
        content: format!("delta-chunk-{seq}-texto-representativo-de-resposta-streaming"),
        is_final,
        finish_reason: if is_final { 1 } else { 0 },
        agent_id: "agent-bench-01".to_string(),
        token_count: seq + 1,
        emitted_at_ns: (seq as u64 + 1) * 1_000,
    }
}

fn bench_push_output_stream(c: &mut Criterion) {
    let mut group = c.benchmark_group("topic_caches_push_output");
    for &n_chunks in &[64u32, 512, 2048] {
        group.bench_with_input(
            BenchmarkId::new("stream_chunks", n_chunks),
            &n_chunks,
            |b, &n| {
                let chunks: Vec<TaskOutput> = (0..n)
                    .map(|i| make_chunk("task-stream-bench", i, i + 1 == n))
                    .collect();
                b.iter(|| {
                    let caches = TopicCaches::new();
                    for ch in &chunks {
                        let (_, accepted) = caches.push_output(ch.clone());
                        debug_assert!(accepted);
                    }
                    let out = caches.outputs_of("task-stream-bench");
                    black_box(out.len());
                });
            },
        );
    }
    group.finish();
}

fn bench_upsert_and_read_task(c: &mut Criterion) {
    let caches = TopicCaches::new();
    for i in 0..500u32 {
        caches.upsert_task(Task {
            task_id: format!("task-{i:04}"),
            status: 0,
            ..Task::default()
        });
    }
    let mut tick = 0u64;
    c.bench_function("topic_caches_upsert_and_read_task", |b| {
        b.iter(|| {
            tick = tick.wrapping_add(1);
            let idx = (tick % 500) as u32;
            let id = format!("task-{idx:04}");
            let res = caches.upsert_task(Task {
                task_id: id.clone(),
                status: 2,
                retry_count: 0,
                ..Task::default()
            });
            black_box(res.is_accepted());
            black_box(caches.read_task(&id));
        });
    });
}

/// REQ-914-10 (T10): separa explicitamente 2 048 tarefas distintas (e 1 bloco
/// por tarefa) de 2 048 blocos de um único ID (`stream_chunks/2048`).
fn bench_distinct_tasks_2048(c: &mut Criterion) {
    let ids: Vec<String> = (0..2048u32)
        .map(|i| format!("distinct-task-{i:04}"))
        .collect();
    c.bench_function("topic_caches_2048_distinct_tasks_and_outputs", |b| {
        b.iter(|| {
            let caches = TopicCaches::new();
            for id in &ids {
                let res = caches.upsert_task(Task {
                    task_id: id.clone(),
                    status: 3,
                    ..Task::default()
                });
                debug_assert!(res.is_accepted());
                let (_, acc) = caches.push_output(make_chunk(id, 0, true));
                debug_assert!(acc);
            }
            black_box(caches.task_cache_stats().tasks_len);
        });
    });
}

/// Benchmark de pressão contínua (Fase 919 A2): 10.000 tarefas distintas + outputs
/// sobre o teto padrão (2.048), exercitando `make_room` e `make_room_outputs`
/// ~7.952 vezes por iteração.
fn bench_pressure_10k_distinct_tasks_and_outputs(c: &mut Criterion) {
    let ids: Vec<String> = (0..10_000u32)
        .map(|i| format!("press-task-{i:05}"))
        .collect();
    c.bench_function("topic_caches_pressure_10k_evictions", |b| {
        b.iter(|| {
            let caches = TopicCaches::new();
            for (i, id) in ids.iter().enumerate() {
                let res = caches.upsert_task(Task {
                    task_id: id.clone(),
                    status: 3,
                    completed_at_ns: (i as u64 + 1) * 1_000,
                    ..Task::default()
                });
                debug_assert!(res.is_accepted());
                let (_, acc) = caches.push_output(make_chunk(id, 0, true));
                debug_assert!(acc);
            }
            let stats = caches.eviction_perf_stats();
            black_box((stats.make_room_index_hits, stats.make_room_fallback_scans));
        });
    });
}

criterion_group!(
    benches,
    bench_push_output_stream,
    bench_upsert_and_read_task,
    bench_distinct_tasks_2048,
    bench_pressure_10k_distinct_tasks_and_outputs
);
criterion_main!(benches);
