//! Teste do DdsEngine contra o llama-server real (T-205).
//!
//! Requer o llama-server rodando com `--enable-dds --dds-domain 91`:
//!   /home/mzet/.cache/llama-build/bin/llama-server -m <modelo.gguf> \
//!       --enable-dds --dds-domain 91 --port 8091
//!
//! Rode com: `CYCLONEDDS_STATIC=1 cargo test -p agent --features dds -- --test-threads=1`
#![cfg(feature = "dds")]

use agent::engine::{Engine, EngineError, InferRequest};
use agent::engine_dds::DdsEngine;
use dds_contract::generated::orchestrator::LLMInferenceResult;
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::DataSpace;
use futures_util::StreamExt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DOMAIN: u32 = 91;

async fn llama_server_up() -> bool {
    for _ in 0..60 {
        if tokio::process::Command::new("curl")
            .args(["-sf", "http://127.0.0.1:8091/health"])
            .output()
            .await
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    false
}

// Ignorado por padrão: requer um llama-server externo real com `--enable-dds`
// no domínio 91 (ver cabeçalho). Sob `cargo test --workspace` a unificação de
// features do Cargo liga `dds` e este teste rodaria junto — mas sem o servidor
// (ou com algo respondendo `/health` sem o lado DDS) ele bloqueia até o timeout
// de 60 s e falha o gate. Rode-o deliberadamente:
//   CYCLONEDDS_STATIC=1 cargo test -p agent --features dds -- --ignored --test-threads=1
#[ignore = "requer llama-server real (--enable-dds) em 127.0.0.1:8091 no domínio 91"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dds_engine_infer_real() {
    if !llama_server_up().await {
        eprintln!("[T-205] llama-server indisponível no domínio {DOMAIN} — pulando");
        return;
    }

    let engine = DdsEngine::new(DOMAIN, "agent-test-t205".into()).unwrap();
    let req = InferRequest {
        request_id: "t205-req-1".into(),
        messages_json: r#"[{"role":"user","content":"Reply with exactly the word: OK"}]"#.into(),
        model_name: "qwen".into(),
        temperature: 0.0,
        max_tokens: 16,
        stream: true,
        timeout_ms: 60_000,
    };

    let mut chunks = Vec::new();
    let mut stream = engine.infer_stream(req);
    while let Some(c) = stream.next().await {
        chunks.push(c.expect("chunk ok"));
    }

    assert!(!chunks.is_empty(), "nenhum chunk recebido do llama-server");
    assert!(chunks.last().unwrap().is_final, "último chunk não é final");
    let text: String = chunks.iter().map(|c| c.content.clone()).collect();
    // A resposta pode ser vazia ocasionalmente (decisão do modelo); o que o
    // teste garante é o round-trip do protocolo DDS (request→result correlacionados).
    println!(
        "[T-205] resposta do llama-server: {text:?} ({} chunks)",
        chunks.len()
    );
}

/// P1-2 (review de 2026-12-18): a caixa do demuxer era `unbounded` — com o
/// consumidor parado, o backlog saía do RHC do DDS (que é limitado) para RAM
/// sem limite. Agora tem teto: o que coube é entregue e o resto vira erro
/// explícito em vez de fim silencioso do stream.
///
/// Domínio 115 (isolado dos demais testes do crate); não precisa de servidor.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn caixa_do_demuxer_tem_teto_e_erro_explicito() {
    const DOMAIN_BACKLOG: u32 = 115;
    const REQ_ID: &str = "p1-2-backlog";
    let ds = DataSpace::new(DOMAIN_BACKLOG, DataSpace::STRENGTH_AGENT).unwrap();
    let engine = DdsEngine::new(DOMAIN_BACKLOG, "agent-p1-2".into()).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await; // discovery

    let req = InferRequest {
        request_id: REQ_ID.into(),
        messages_json: "[]".into(),
        model_name: "mock".into(),
        temperature: 0.0,
        max_tokens: 1,
        stream: true,
        timeout_ms: 60_000,
    };
    let mut stream = engine.infer_stream(req);
    // Um poll registra a caixa e publica o request; em seguida o consumidor
    // fica PARADO (o stream não é polado) enquanto o "servidor" despeja.
    assert!(
        tokio::time::timeout(Duration::from_millis(600), stream.next())
            .await
            .is_err(),
        "não deveria haver chunk antes do servidor publicar"
    );

    // Servidor mock: mais chunks do que a caixa comporta, em rajadas de 64
    // (abaixo do RHC de 256) com pausa para o demuxer acompanhar — nenhuma
    // amostra se perde no RHC e a contagem do teste fica determinística.
    let total = agent::LLM_DEMUX_BACKLOG as u32 + 256;
    for seq in 0..total {
        ds.write_llm_result(LLMInferenceResult {
            request_id: REQ_ID.into(),
            seq_num: seq,
            content: String::new(),
            is_final: seq + 1 == total,
            finish_reason: i32::from(seq + 1 == total),
            model_used: "mock".into(),
            tokens_prompt: 0,
            tokens_completion: 1,
            emitted_at_ns: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos() as u64,
        })
        .await
        .expect("write_llm_result");
        if seq % 64 == 63 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    // Drena: tudo o que coube chega, e o fim é o erro explícito.
    let mut ok = 0usize;
    let end = loop {
        let item = tokio::time::timeout(Duration::from_secs(30), stream.next())
            .await
            .expect("o stream não terminou depois da caixa cheia");
        match item {
            Some(Ok(_)) => ok += 1,
            Some(Err(e)) => break e,
            None => panic!("stream terminou em silêncio (regressão do P1-2)"),
        }
    };
    assert_eq!(
        ok,
        agent::LLM_DEMUX_BACKLOG,
        "o que coube na caixa tem que chegar inteiro"
    );
    assert!(
        matches!(end, EngineError::InferenceFailed(ref m) if m.contains("4096")),
        "erro inesperado no fim do stream: {end:?}"
    );
}
