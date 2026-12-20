//! Microbenchmark estatístico (Criterion.rs) do loop de ferramentas do agente
//! (`agent::tool_loop::run_tool_loop`): compara latência de turnos com 1, 4 e 8
//! `tool_calls` simulando latência de execução de 2 ms por chamada.
//!
//! Execute:
//! `cargo bench -p agent --bench tool_loop_bench`

use agent::engine::EngineError;
use agent::tool_loop::{
    run_tool_loop, ToolExecutor, ToolLoopConfig, TurnContext, TurnModel, TurnOutput,
};
use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use openrouter::{ChatMessage, ToolCall, ToolCallFunction, ToolDefinition};
use std::future::Future;
use std::hint::black_box;
use std::pin::Pin;
use std::time::Duration;

struct BatchTurnModel {
    calls_per_turn: usize,
}

impl TurnModel for BatchTurnModel {
    fn turn<'a>(
        &'a self,
        _ctx: &'a TurnContext,
        _messages: &'a [ChatMessage],
        _tools: &'a [ToolDefinition],
        turn_index: u32,
    ) -> Pin<Box<dyn Future<Output = Result<TurnOutput, EngineError>> + Send + 'a>> {
        let n = self.calls_per_turn;
        Box::pin(async move {
            if turn_index == 0 {
                let tool_calls = (0..n)
                    .map(|i| ToolCall {
                        id: format!("call_{i}"),
                        kind: "function".to_string(),
                        function: ToolCallFunction {
                            name: "filesystem_read_file".to_string(),
                            arguments: format!(r#"{{"path":"file_{i}.rs"}}"#),
                        },
                    })
                    .collect();
                Ok(TurnOutput {
                    content: String::new(),
                    tool_calls,
                    prompt_tokens: 100,
                    completion_tokens: 40,
                })
            } else {
                Ok(TurnOutput {
                    content: "concluido".to_string(),
                    tool_calls: Vec::new(),
                    prompt_tokens: 200,
                    completion_tokens: 20,
                })
            }
        })
    }
}

struct DelayedExecutor {
    delay: Duration,
}

impl ToolExecutor for DelayedExecutor {
    fn call<'a>(
        &'a self,
        call_id: &'a str,
        tool_name: &'a str,
        _arguments_json: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        let delay = self.delay;
        let out = format!("ok:{call_id}:{tool_name}");
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            Ok(out)
        })
    }
}

fn bench_tool_loop_batches(c: &mut Criterion) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("tokio rt");

    let mut group = c.benchmark_group("agent_tool_loop_batch");
    group.sample_size(20);

    for &batch_size in &[1usize, 4, 8] {
        for &(label, concurrency) in &[
            ("sequential_calls", 1usize),
            ("concurrent_4", 4usize),
            ("concurrent_8", 8usize),
        ] {
            if concurrency > 1 && batch_size == 1 {
                continue;
            }
            group.bench_with_input(BenchmarkId::new(label, batch_size), &batch_size, |b, &n| {
                let model = BatchTurnModel { calls_per_turn: n };
                let exec = DelayedExecutor {
                    delay: Duration::from_millis(2),
                };
                let cfg = ToolLoopConfig {
                    max_turns: 4,
                    call_timeout_ms: 5_000,
                    tool_concurrency: concurrency,
                };
                let ctx = TurnContext {
                    request_id: "bench-req".to_string(),
                    model_name: "bench-model".to_string(),
                    temperature: 0.0,
                    max_tokens: 512,
                };
                b.iter(|| {
                    let msgs = vec![ChatMessage {
                        role: "user".into(),
                        content: "ler arquivos".into(),
                        ..Default::default()
                    }];
                    let res = rt
                        .block_on(run_tool_loop(&model, &exec, &cfg, &ctx, msgs, &[]))
                        .expect("tool loop");
                    black_box(res.calls.len());
                });
            });
        }
    }
    group.finish();
}

criterion_group!(benches, bench_tool_loop_batches);
criterion_main!(benches);
