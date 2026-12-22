//! Medição Fase 3 (9.3): custo do modelo "1 writer + 2 readers + settle por
//! invocação" do `DdsEngine`, sob concorrência 1/4/16. Responder mock DDS
//! responde na hora — o tempo medido é overhead puro do fan-out de entidades.
//!
//! Rode com: `cargo test -p agent --features dds --test engine_overhead -- --test-threads=1 --nocapture`
//!
//! Limite conhecido do SISTEMA (não do engine), achado do review de
//! 2026-12-18: o tópico `LLM.InferenceRequest` tem `KeepLast(10)`
//! (`LLM_HISTORY_DEPTH` em `dds-dataspace/src/qos.rs`) e a rajada de C
//! requests chega inteira antes do primeiro `take` do responder. Até a
//! profundidade do histórico a entrega é completa; acima dela o RHC
//! sobrescreve e o request perdido vira timeout de 15 s no consumidor —
//! reproduzido também com o driver anterior ao P1-5 (flaky nas duas
//! versões; evidência em
//! `specs/913-code-review-2026-12-18/evidence/llm-request-burst-keeplast10.log`).
//! Por isso a concorrência 16 é MEDIDA (perda reportada), não exigida.
#![cfg(feature = "dds")]

use agent::engine::{Engine, InferRequest};
use agent::engine_dds::DdsEngine;
use dds_contract::generated::orchestrator::LLMInferenceResult;
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::DataSpace;
use futures_util::StreamExt;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}

/// Responder mock: para cada LLMInferenceRequest publica 5 chunks + final
/// com o mesmo request_id (sem inferência — overhead do engine isolado).
async fn spawn_responder(ds: DataSpace) {
    tokio::spawn(async move {
        let mut stream = Box::pin(ds.stream_llm_requests());
        while let Some(req) = stream.next().await {
            for seq in 0..5u32 {
                let _ = ds
                    .write_llm_result(LLMInferenceResult {
                        request_id: req.request_id.clone(),
                        seq_num: seq,
                        content: format!("c{seq}"),
                        is_final: seq == 4,
                        finish_reason: if seq == 4 { 1 } else { 0 },
                        model_used: "mock".into(),
                        tokens_prompt: 4,
                        tokens_completion: seq + 1,
                        emitted_at_ns: now_ns(),
                    })
                    .await;
            }
        }
    });
}

fn make_infer(id: &str) -> InferRequest {
    InferRequest {
        request_id: id.into(),
        messages_json: "[]".into(),
        model_name: "mock".into(),
        temperature: 0.7,
        max_tokens: 8,
        stream: true,
        timeout_ms: 15_000,
    }
}

/// Uma chamada: duração, ou o motivo de não ter concluído (request perdido no
/// RHC do responder — ver o limite descrito no cabeçalho).
async fn one_call<E: Engine>(engine: &E, id: &str) -> Result<Duration, String> {
    let t0 = Instant::now();
    let mut stream = Box::pin(engine.infer_stream(make_infer(id)));
    let mut chunks = 0usize;
    while let Some(chunk) = stream.next().await {
        match chunk {
            Ok(c) => {
                chunks += 1;
                if c.is_final {
                    break;
                }
            }
            Err(e) => return Err(format!("{id}: {e} após {chunks} chunks")),
        }
    }
    if chunks != 5 {
        return Err(format!("{id}: {chunks} chunks em vez de 5"));
    }
    Ok(t0.elapsed())
}

/// C concorrências de chamadas simultâneas; retorna o resultado por chamada.
async fn measure_concurrency(
    engine: &DdsEngine,
    c: usize,
    tag: &str,
) -> Vec<Result<Duration, String>> {
    let mut handles = Vec::new();
    for i in 0..c {
        let id = format!("{tag}-{i}");
        handles.push(async move { one_call(engine, &id).await });
    }
    futures_util::future::join_all(handles).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn dds_engine_overhead_por_invocacao() {
    let domain = 104;
    let ds = DataSpace::new(domain, DataSpace::STRENGTH_AGENT).unwrap();
    spawn_responder(ds).await;

    let engine = DdsEngine::new(domain, "agent-bench".into()).unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await; // settle/discovery

    // warm-up (primeira request do processo paga discovery extra)
    let warm = one_call(&engine, "warmup").await.expect("warm-up conclui");

    // Profundidade KeepLast do tópico de request (`LLM_HISTORY_DEPTH`).
    const REQUEST_HISTORY_DEPTH: usize = 10;

    let mut lost_total = 0usize;
    for c in [1usize, 4, 16] {
        let outcomes = measure_concurrency(&engine, c, &format!("c{c}")).await;
        let lost: Vec<String> = outcomes
            .iter()
            .filter_map(|o| o.as_ref().err().cloned())
            .collect();
        let mut ms: Vec<f64> = outcomes
            .iter()
            .filter_map(|o| o.as_ref().ok())
            .map(|d| d.as_secs_f64() * 1000.0)
            .collect();
        ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mean = ms.iter().sum::<f64>() / ms.len() as f64;
        let p95 = ms[((ms.len() as f64) * 0.95).ceil() as usize - 1];
        println!(
            "[9.3] concorrência={c}: warm-up={:.0}ms mean={:.0}ms min={:.0}ms p95={:.0}ms max={:.0}ms perdidos={}",
            warm.as_millis(),
            mean,
            ms[0],
            p95,
            ms[ms.len() - 1],
            lost.len()
        );
        for l in &lost {
            println!("[9.3]   perdido: {l}");
        }
        // Dentro da profundidade do histórico a entrega é completa; acima
        // dela a perda é medida e reportada (cabeçalho do arquivo).
        if c <= REQUEST_HISTORY_DEPTH {
            assert!(
                lost.is_empty(),
                "concorrência {c} ≤ KeepLast(10) perdeu requests: {lost:?}"
            );
        } else {
            lost_total += lost.len();
        }
    }
    if lost_total > 0 {
        println!(
            "[9.3] AVISO: {lost_total} requests perdidos no RHC do responder — KeepLast({REQUEST_HISTORY_DEPTH})              do tópico de request é menor que a rajada"
        );
    }
    // Não asserta thresholds de tempo: é MEDIÇÃO (baseline para o dispatcher
    // da Fase 10).
}
