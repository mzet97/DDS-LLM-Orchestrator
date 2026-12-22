//! W2 — testes de integracao do gateway OpenRouter contra mock server local.
//!
//! Loopback, ZERO rede externa e ZERO inferencia paga.

use futures_util::StreamExt;
use openrouter::{
    Budget, ChatMessage, ChatRequest, OpenRouterClient, OpenRouterConfig, OpenRouterError,
};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

type Reply = (u16, Option<String>, String);

async fn fake_server(replies: Vec<Reply>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let replies = Arc::new(replies);
    let counter = Arc::new(AtomicUsize::new(0));
    let c2 = counter.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let replies = replies.clone();
            let counter = c2.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 32 * 1024];
                let _ = socket.read(&mut buf).await;
                let idx = counter.fetch_add(1, Ordering::SeqCst);
                let (status, retry_after, body) =
                    replies
                        .get(idx)
                        .cloned()
                        .unwrap_or((500, None, "{}".to_string()));
                let mut head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                if let Some(ra) = retry_after {
                    head.push_str(&format!("Retry-After: {ra}\r\n"));
                }
                head.push_str("\r\n");
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
                let _ = socket.flush().await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), counter)
}

fn cfg(base: &str) -> OpenRouterConfig {
    OpenRouterConfig {
        base_url: base.to_string(),
        timeout: Duration::from_millis(3_000),
        max_retries: 0,
        live_requests_enabled: true,
        reserve_microusd_per_call: 1_000,
        max_concurrent: 4,
        ..OpenRouterConfig::default()
    }
}

fn req(model: &str) -> ChatRequest {
    ChatRequest {
        model: model.to_string(),
        messages: vec![ChatMessage {
            role: "user".into(),
            content: "oi".into(),
            ..Default::default()
        }],
        response_format: None,
        max_tokens: Some(64),
        temperature: None,
        stream: false,
        provider: None,
        ..Default::default()
    }
}

fn ok_body(content: &str, model: &str) -> String {
    json!({
        "id": "gen-1",
        "model": model,
        "choices": [{"message": {"content": content}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15, "cost": 0.0005}
    })
    .to_string()
}

fn client(base: &str, budget: u64) -> OpenRouterClient {
    OpenRouterClient::with_key(cfg(base), Budget::new(budget), "k".into()).unwrap()
}

#[tokio::test]
async fn chat_200_reports_cost_and_generation_id() {
    let (base, hits) = fake_server(vec![(200, None, ok_body("ok", "z-ai/glm-5.3"))]).await;
    let c = client(&base, 1_000_000);
    let r = c.chat(&req("z-ai/glm-5.3")).await.unwrap();
    assert_eq!(r.id, "gen-1");
    assert_eq!(r.model, "z-ai/glm-5.3");
    assert_eq!(r.content, "ok");
    assert_eq!(r.usage.cost_microusd, Some(500));
    assert_eq!(c.budget().spent_micro(), 500);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn temporary_429_retries_then_succeeds() {
    let (base, hits) = fake_server(vec![
        (
            429,
            Some("0".into()),
            json!({"error":{"code":"rate_limit_exceeded"}}).to_string(),
        ),
        (200, None, ok_body("ok", "z-ai/glm-5.3")),
    ])
    .await;
    let mut c = cfg(&base);
    c.max_retries = 2;
    let client = OpenRouterClient::with_key(c, Budget::new(1_000_000), "k".into()).unwrap();
    let r = client.chat(&req("z-ai/glm-5.3")).await.unwrap();
    assert_eq!(r.content, "ok");
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn payment_402_stops_without_retry() {
    let (base, hits) = fake_server(vec![(
        402,
        None,
        json!({"error":{"code":"insufficient_credits"}}).to_string(),
    )])
    .await;
    let mut c = cfg(&base);
    c.max_retries = 3;
    let client = OpenRouterClient::with_key(c, Budget::new(1_000_000), "k".into()).unwrap();
    let err = client.chat(&req("z-ai/glm-5.3")).await.unwrap_err();
    assert_eq!(err, OpenRouterError::PaymentRequired);
    assert_eq!(hits.load(Ordering::SeqCst), 1, "credito nao retenta");
}

#[tokio::test]
async fn server_error_retries_then_fails() {
    let (base, hits) = fake_server(vec![(500, None, "{}".into()), (503, None, "{}".into())]).await;
    let mut c = cfg(&base);
    c.max_retries = 1;
    let client = OpenRouterClient::with_key(c, Budget::new(1_000_000), "k".into()).unwrap();
    let err = client.chat(&req("z-ai/glm-5.3")).await.unwrap_err();
    assert!(matches!(err, OpenRouterError::Provider { status: 503, .. }));
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn refusal_and_length_cut_are_distinct() {
    let (base, _) = fake_server(vec![(
        200,
        None,
        json!({"id":"g","model":"z-ai/glm-5.3","choices":[{"message":{"content":"x"},"finish_reason":"content_filter"}]}).to_string(),
    )])
    .await;
    let c = client(&base, 1_000_000);
    assert_eq!(
        c.chat(&req("z-ai/glm-5.3")).await.unwrap_err(),
        OpenRouterError::Refusal
    );

    let (base, _) = fake_server(vec![(
        200,
        None,
        json!({"id":"g","model":"z-ai/glm-5.3","choices":[{"message":{"content":"x"},"finish_reason":"length"}]}).to_string(),
    )])
    .await;
    let c = client(&base, 1_000_000);
    assert_eq!(
        c.chat(&req("z-ai/glm-5.3")).await.unwrap_err(),
        OpenRouterError::LengthCut
    );
}

#[tokio::test]
async fn fallback_to_another_model_is_forbidden() {
    let (base, _) = fake_server(vec![(200, None, ok_body("ok", "outro/modelo-x"))]).await;
    let c = client(&base, 1_000_000);
    let err = c.chat(&req("z-ai/glm-5.3")).await.unwrap_err();
    assert!(matches!(err, OpenRouterError::FallbackForbidden { .. }));
}

#[tokio::test]
async fn moving_alias_may_resolve_to_concrete_model() {
    let (base, _) = fake_server(vec![(200, None, ok_body("ok", "google/gemini-4-carbon"))]).await;
    let c = client(&base, 1_000_000);
    // alias movel (til): resolucao diferente e ACEITA e registrada
    let r = c.chat(&req("~google/gemini-carbon-latest")).await.unwrap();
    assert_eq!(r.model, "google/gemini-4-carbon");
}

#[tokio::test]
async fn absent_cost_is_unknown_and_never_zero() {
    let (base, _) = fake_server(vec![(
        200,
        None,
        json!({"id":"g","model":"z-ai/glm-5.3","choices":[{"message":{"content":"ok"},"finish_reason":"stop"}],
               "usage":{"prompt_tokens":1,"completion_tokens":1,"total_tokens":2}}).to_string(),
    )])
    .await;
    let c = client(&base, 1_000_000);
    let r = c.chat(&req("z-ai/glm-5.3")).await.unwrap();
    assert_eq!(r.usage.cost_microusd, None);
    // custo desconhecido cobra a reserva integral
    assert_eq!(c.budget().spent_micro(), 1_000);
}

#[tokio::test]
async fn live_disabled_refuses_before_any_network() {
    let (base, hits) = fake_server(vec![(200, None, ok_body("ok", "z-ai/glm-5.3"))]).await;
    let mut c = cfg(&base);
    c.live_requests_enabled = false;
    let client = OpenRouterClient::with_key(c, Budget::new(1_000_000), "k".into()).unwrap();
    let err = client.chat(&req("z-ai/glm-5.3")).await.unwrap_err();
    assert_eq!(err, OpenRouterError::LiveDisabled);
    assert_eq!(hits.load(Ordering::SeqCst), 0, "nenhuma conexao aberta");
}

#[tokio::test]
async fn budget_blocks_before_the_call() {
    let (base, hits) = fake_server(vec![(200, None, ok_body("ok", "z-ai/glm-5.3"))]).await;
    let c = client(&base, 100); // teto menor que a reserva por chamada
    let err = c.chat(&req("z-ai/glm-5.3")).await.unwrap_err();
    assert_eq!(err, OpenRouterError::BudgetExceeded);
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "bloqueia antes de abrir conexao"
    );
}

#[tokio::test]
async fn sse_emits_monotone_chunks_and_final_only_at_completion() {
    let body = concat!(
        "data: {\"model\":\"z-ai/glm-5.3\",\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\n",
        "data: {\"model\":\"z-ai/glm-5.3\",\"choices\":[{\"delta\":{\"content\":\"b\"}}]}\n\n",
        "data: {\"model\":\"z-ai/glm-5.3\",\"choices\":[{\"delta\":{\"content\":\"c\"},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n"
    );
    let (base, _) = fake_server(vec![(200, None, body.to_string())]).await;
    let c = client(&base, 1_000_000);
    let mut stream = c.chat_stream(&req("z-ai/glm-5.3")).await.unwrap();
    let mut deltas = String::new();
    let mut finals = 0;
    let mut chunks = 0;
    while let Some(item) = stream.next().await {
        let ch = item.unwrap();
        deltas.push_str(&ch.delta);
        if ch.is_final {
            finals += 1;
        }
        chunks += 1;
    }
    assert_eq!(deltas, "abc");
    assert!(chunks >= 3);
    assert_eq!(finals, 1, "is_final so na completude");
}

/// M8: o stream reporta generation id + usage e o orcamento fecha com o
/// custo REAL (a reserva e liberada).
#[tokio::test]
async fn sse_reports_usage_and_settles_the_real_cost() {
    let chunk1 = json!({
        "id": "gen-sse-1",
        "model": "z-ai/glm-5.3",
        "choices": [{"delta": {"content": "a"}}]
    });
    let chunk2 = json!({
        "id": "gen-sse-1",
        "model": "z-ai/glm-5.3",
        "choices": [{"delta": {"content": "b"}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 11, "completion_tokens": 7, "total_tokens": 18, "cost": 0.0005}
    });
    let body = format!("data: {chunk1}\n\ndata: {chunk2}\n\ndata: [DONE]\n\n");
    let (base, _) = fake_server(vec![(200, None, body.to_string())]).await;
    let c = client(&base, 1_000_000);
    let mut stream = c.chat_stream(&req("z-ai/glm-5.3")).await.unwrap();
    let mut last = None;
    while let Some(item) = stream.next().await {
        last = Some(item.unwrap());
    }
    let final_chunk = last.expect("chunk final");
    assert!(final_chunk.is_final);
    assert_eq!(final_chunk.id.as_deref(), Some("gen-sse-1"));
    let usage = final_chunk.usage.expect("usage reportado no stream");
    assert_eq!(usage.prompt_tokens, 11);
    assert_eq!(usage.completion_tokens, 7);
    assert_eq!(usage.cost_microusd, Some(500));
    drop(stream);
    assert_eq!(c.budget().spent_micro(), 500, "custo real fecha a reserva");
    assert_eq!(c.budget().reserved_micro(), 0, "reserva liberada");
}

/// 2026-12-09 (piloto cloud): o provedor real envia `usage` em chunk POSTERIOR
/// ao `finish_reason`. O chunk final fica retido e sai no `[DONE]` com o usage
/// acumulado — antes, tokens e custo se perdiam (telemetria zerada no agente).
#[tokio::test]
async fn sse_keeps_final_chunk_and_attaches_trailing_usage() {
    let chunk1 = json!({
        "id": "gen-sse-2",
        "model": "z-ai/glm-5.3",
        "choices": [{"delta": {"content": "a"}}]
    });
    let chunk2 = json!({
        "id": "gen-sse-2",
        "model": "z-ai/glm-5.3",
        "choices": [{"delta": {"content": "b"}, "finish_reason": "stop"}]
    });
    let chunk3 = json!({
        "id": "gen-sse-2",
        "model": "z-ai/glm-5.3",
        "choices": [],
        "usage": {"prompt_tokens": 11, "completion_tokens": 7, "total_tokens": 18, "cost": 0.0005}
    });
    let body = format!("data: {chunk1}\n\ndata: {chunk2}\n\ndata: {chunk3}\n\ndata: [DONE]\n\n");
    let (base, _) = fake_server(vec![(200, None, body)]).await;
    let c = client(&base, 1_000_000);
    let mut stream = c.chat_stream(&req("z-ai/glm-5.3")).await.unwrap();
    let mut deltas = String::new();
    let mut finals = 0;
    let mut last = None;
    while let Some(item) = stream.next().await {
        let ch = item.unwrap();
        deltas.push_str(&ch.delta);
        if ch.is_final {
            finals += 1;
        }
        last = Some(ch);
    }
    assert_eq!(deltas, "ab");
    assert_eq!(finals, 1, "um unico chunk final");
    let final_chunk = last.expect("chunk final");
    assert!(final_chunk.is_final);
    let usage = final_chunk.usage.expect("usage posterior anexado ao final");
    assert_eq!(usage.prompt_tokens, 11);
    assert_eq!(usage.completion_tokens, 7);
    assert_eq!(usage.cost_microusd, Some(500));
    drop(stream);
    assert_eq!(c.budget().spent_micro(), 500, "custo real fecha a reserva");
}

/// O chunk final retido tolera fim abrupto do corpo (sem `[DONE]`):
/// comportamento anterior preservado quando já houve `finish_reason`.
#[tokio::test]
async fn sse_without_done_after_finish_still_emits_the_held_final() {
    let chunk = json!({
        "id": "gen-sse-3",
        "model": "z-ai/glm-5.3",
        "choices": [{"delta": {"content": "a"}, "finish_reason": "stop"}]
    });
    let body = format!("data: {chunk}\n\n");
    let (base, _) = fake_server(vec![(200, None, body)]).await;
    let c = client(&base, 1_000_000);
    let mut stream = c.chat_stream(&req("z-ai/glm-5.3")).await.unwrap();
    let mut last = None;
    while let Some(item) = stream.next().await {
        last = Some(item.unwrap());
    }
    let final_chunk = last.expect("chunk final");
    assert!(final_chunk.is_final);
    assert_eq!(final_chunk.delta, "a");
}

/// M8: sem usage no stream, o custo e DESCONHECIDO — cobra a reserva
/// integral (nunca zero) e a reserva nao vaza.
#[tokio::test]
async fn sse_without_usage_charges_the_reservation() {
    let body = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"a\"},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n"
    );
    let (base, _) = fake_server(vec![(200, None, body.to_string())]).await;
    let c = client(&base, 1_000_000);
    let mut stream = c.chat_stream(&req("z-ai/glm-5.3")).await.unwrap();
    while let Some(item) = stream.next().await {
        item.unwrap();
    }
    drop(stream);
    assert_eq!(
        c.budget().spent_micro(),
        1_000,
        "custo desconhecido cobra a reserva integral"
    );
    assert_eq!(c.budget().reserved_micro(), 0, "reserva nao vaza");
}

/// M5: fallback de modelo e proibido tambem no streaming.
#[tokio::test]
async fn sse_fallback_to_another_model_is_forbidden() {
    let body = concat!(
        "data: {\"id\":\"g\",\"model\":\"outro/modelo-x\",\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\n",
        "data: [DONE]\n\n"
    );
    let (base, _) = fake_server(vec![(200, None, body.to_string())]).await;
    let c = client(&base, 1_000_000);
    let mut stream = c.chat_stream(&req("z-ai/glm-5.3")).await.unwrap();
    let mut err = None;
    while let Some(item) = stream.next().await {
        if let Err(e) = item {
            err = Some(e);
            break;
        }
    }
    assert!(matches!(
        err,
        Some(OpenRouterError::FallbackForbidden { .. })
    ));
    drop(stream);
    assert_eq!(c.budget().reserved_micro(), 0, "reserva fechada no erro");
}

#[tokio::test]
async fn sse_without_done_is_a_cut() {
    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\n";
    let (base, _) = fake_server(vec![(200, None, body.to_string())]).await;
    let c = client(&base, 1_000_000);
    let mut stream = c.chat_stream(&req("z-ai/glm-5.3")).await.unwrap();
    let mut saw_cut = false;
    while let Some(item) = stream.next().await {
        if let Err(e) = item {
            assert!(matches!(e, OpenRouterError::StreamCut(_)));
            saw_cut = true;
            break;
        }
    }
    assert!(saw_cut, "fim sem [DONE] deve ser corte tipado");
}

#[tokio::test]
async fn list_models_preflight_has_no_inference_cost() {
    let (base, _) = fake_server(vec![(
        200,
        None,
        json!({"data":[{"id":"openai/gpt-6-luna","name":"Luna","context_length":200000}]})
            .to_string(),
    )])
    .await;
    let c = client(&base, 0); // orcamento zero: preflight continua possivel
    let models = c.list_models().await.unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "openai/gpt-6-luna");
    assert_eq!(c.budget().spent_micro(), 0);
}

#[tokio::test]
async fn concurrency_is_bounded() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let inflight = Arc::new(AtomicUsize::new(0));
    let max_seen = Arc::new(AtomicUsize::new(0));
    let i2 = inflight.clone();
    let m2 = max_seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let inflight = i2.clone();
            let max_seen = m2.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 32 * 1024];
                let _ = socket.read(&mut buf).await;
                let now = inflight.fetch_add(1, Ordering::SeqCst) + 1;
                max_seen.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(120)).await;
                inflight.fetch_sub(1, Ordering::SeqCst);
                let body = ok_body("ok", "z-ai/glm-5.3");
                let head = format!(
                    "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
            });
        }
    });

    let mut c = cfg(&format!("http://127.0.0.1:{port}"));
    c.max_concurrent = 2;
    let client =
        Arc::new(OpenRouterClient::with_key(c, Budget::new(10_000_000), "k".into()).unwrap());
    let mut tasks = vec![];
    for _ in 0..6 {
        let client = client.clone();
        tasks.push(tokio::spawn(async move {
            client.chat(&req("z-ai/glm-5.3")).await
        }));
    }
    for t in tasks {
        t.await.unwrap().unwrap();
    }
    assert!(
        max_seen.load(Ordering::SeqCst) <= 2,
        "no maximo 2 chamadas simultaneas"
    );
}

// ---------------------------------------------------------------------
// M6 — timeouts distintos (conexao / primeiro token / inatividade / total)
// ---------------------------------------------------------------------

/// Servidor SSE com controle de tempo: `steps` = (atraso_ms, texto) escritos
/// em sequencia. Sem `Content-Length`: o corpo termina no fechamento.
async fn timed_sse_server(steps: Vec<(u64, String)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut buf = [0u8; 32 * 1024];
        let _ = socket.read(&mut buf).await;
        let head =
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
        if socket.write_all(head.as_bytes()).await.is_err() {
            return;
        }
        let _ = socket.flush().await;
        for (delay_ms, text) in steps {
            if delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            if socket.write_all(text.as_bytes()).await.is_err() {
                return;
            }
            let _ = socket.flush().await;
        }
    });
    format!("http://127.0.0.1:{port}")
}

/// Servidor nao-streaming que envia os headers imediatamente e o corpo
/// depois de `delay_ms` (exercita o teto total na leitura do corpo).
async fn slow_json_server(delay_ms: u64, body: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut buf = [0u8; 32 * 1024];
        let _ = socket.read(&mut buf).await;
        let head = format!(
            "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        if socket.write_all(head.as_bytes()).await.is_err() {
            return;
        }
        let _ = socket.flush().await;
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        let _ = socket.write_all(body.as_bytes()).await;
        let _ = socket.flush().await;
    });
    format!("http://127.0.0.1:{port}")
}

fn sse_delta(delta: &str) -> String {
    format!(
        "data: {}\n\n",
        json!({"id":"gen-t","model":"z-ai/glm-5.3","choices":[{"delta":{"content": delta}}]})
    )
}

/// M6: nenhum byte do corpo dentro do limite -> FirstTokenTimeout tipado.
#[tokio::test]
async fn first_token_timeout_when_no_body_arrives() {
    let base = timed_sse_server(vec![(2_000, sse_delta("a"))]).await;
    let mut c = cfg(&base);
    c.first_token_timeout = Duration::from_millis(200);
    c.idle_timeout = Duration::from_secs(5);
    c.timeout = Duration::from_secs(10);
    let client = OpenRouterClient::with_key(c, Budget::new(1_000_000), "k".into()).unwrap();
    let mut stream = client.chat_stream(&req("z-ai/glm-5.3")).await.unwrap();
    let mut err = None;
    while let Some(item) = stream.next().await {
        if let Err(e) = item {
            err = Some(e);
            break;
        }
    }
    assert!(
        matches!(err, Some(OpenRouterError::FirstTokenTimeout(_))),
        "esperava FirstTokenTimeout, veio {err:?}"
    );
    drop(stream);
    assert_eq!(client.budget().reserved_micro(), 0, "reserva fechada");
    assert_eq!(
        client.budget().spent_micro(),
        1_000,
        "consumo incerto cobra a reserva integral"
    );
}

/// M6: silencio entre chunks -> IdleTimeout (o primeiro chunk foi entregue).
#[tokio::test]
async fn idle_timeout_between_chunks() {
    let base = timed_sse_server(vec![(0, sse_delta("a")), (2_000, sse_delta("b"))]).await;
    let mut c = cfg(&base);
    c.first_token_timeout = Duration::from_secs(5);
    c.idle_timeout = Duration::from_millis(200);
    c.timeout = Duration::from_secs(10);
    let client = OpenRouterClient::with_key(c, Budget::new(1_000_000), "k".into()).unwrap();
    let mut stream = client.chat_stream(&req("z-ai/glm-5.3")).await.unwrap();
    let mut deltas = String::new();
    let mut err = None;
    while let Some(item) = stream.next().await {
        match item {
            Ok(ch) => deltas.push_str(&ch.delta),
            Err(e) => {
                err = Some(e);
                break;
            }
        }
    }
    assert_eq!(
        deltas, "a",
        "o primeiro chunk foi entregue antes do timeout"
    );
    assert!(
        matches!(err, Some(OpenRouterError::IdleTimeout(_))),
        "esperava IdleTimeout, veio {err:?}"
    );
    drop(stream);
    assert_eq!(client.budget().reserved_micro(), 0, "reserva fechada");
}

/// M6: stream ativo (chunks a cada 100 ms) mas acima do teto -> TotalTimeout.
#[tokio::test]
async fn total_timeout_caps_an_active_stream() {
    let steps: Vec<(u64, String)> = (0..30).map(|_| (100, sse_delta("x"))).collect();
    let base = timed_sse_server(steps).await;
    let mut c = cfg(&base);
    c.first_token_timeout = Duration::from_secs(5);
    c.idle_timeout = Duration::from_secs(5);
    c.timeout = Duration::from_millis(300);
    let client = OpenRouterClient::with_key(c, Budget::new(1_000_000), "k".into()).unwrap();
    let mut stream = client.chat_stream(&req("z-ai/glm-5.3")).await.unwrap();
    let mut chunks = 0;
    let mut err = None;
    while let Some(item) = stream.next().await {
        match item {
            Ok(_) => chunks += 1,
            Err(e) => {
                err = Some(e);
                break;
            }
        }
    }
    assert!(
        chunks >= 1,
        "o stream chegou a produzir chunks antes do teto"
    );
    assert!(
        matches!(err, Some(OpenRouterError::TotalTimeout(_))),
        "esperava TotalTimeout, veio {err:?}"
    );
    drop(stream);
    assert_eq!(client.budget().reserved_micro(), 0, "reserva fechada");
}

/// M6: caminho nao-streaming — corpo atrasado estoura o teto total.
#[tokio::test]
async fn chat_total_timeout_when_the_body_is_late() {
    let base = slow_json_server(2_000, ok_body("ok", "z-ai/glm-5.3")).await;
    let mut c = cfg(&base);
    c.timeout = Duration::from_millis(300);
    let client = OpenRouterClient::with_key(c, Budget::new(1_000_000), "k".into()).unwrap();
    let err = client.chat(&req("z-ai/glm-5.3")).await.unwrap_err();
    assert!(
        matches!(err, OpenRouterError::TotalTimeout(_)),
        "esperava TotalTimeout, veio {err:?}"
    );
    assert_eq!(client.budget().reserved_micro(), 0, "reserva fechada");
    assert_eq!(
        client.budget().spent_micro(),
        1_000,
        "consumo incerto cobra a reserva integral"
    );
}

/// Controle negativo do M6: dentro dos limites, o stream completa.
#[tokio::test]
async fn stream_within_all_limits_completes() {
    let body = format!("{}data: [DONE]\n\n", sse_delta("a"));
    let base = timed_sse_server(vec![(50, body)]).await;
    let mut c = cfg(&base);
    c.first_token_timeout = Duration::from_secs(5);
    c.idle_timeout = Duration::from_secs(5);
    c.timeout = Duration::from_secs(10);
    let client = OpenRouterClient::with_key(c, Budget::new(1_000_000), "k".into()).unwrap();
    let mut stream = client.chat_stream(&req("z-ai/glm-5.3")).await.unwrap();
    let mut deltas = String::new();
    let mut finals = 0;
    while let Some(item) = stream.next().await {
        let ch = item.unwrap();
        deltas.push_str(&ch.delta);
        if ch.is_final {
            finals += 1;
        }
    }
    assert_eq!(deltas, "a");
    assert_eq!(finals, 1);
    drop(stream);
    assert_eq!(client.budget().reserved_micro(), 0);
}

/// Preserva sequencias UTF-8 multibyte divididas entre leituras de rede SSE.
#[tokio::test]
async fn stream_preserves_multibyte_utf8_split_across_chunks() {
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let full_sse = format!("{}data: [DONE]\n\n", sse_delta("olá 🚀 café")).into_bytes();
    // Divide exatamente no meio do caractere 'á' (0xC3 0xA1) e do emoji '🚀' (4 bytes).
    let split1 = full_sse
        .iter()
        .position(|&b| b == 0xC3)
        .expect("byte inicial de á")
        + 1;
    let split2 = full_sse
        .iter()
        .position(|&b| b == 0xF0)
        .expect("byte inicial de 🚀")
        + 2;
    tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut req_buf = [0u8; 4096];
            let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut req_buf).await;
            let header = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
            let _ = sock.write_all(header).await;
            for part in [
                &full_sse[..split1],
                &full_sse[split1..split2],
                &full_sse[split2..],
            ] {
                let chunk_hdr = format!("{:x}\r\n", part.len());
                let _ = sock.write_all(chunk_hdr.as_bytes()).await;
                let _ = sock.write_all(part).await;
                let _ = sock.write_all(b"\r\n").await;
                let _ = sock.flush().await;
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            let _ = sock.write_all(b"0\r\n\r\n").await;
        }
    });

    let base = format!("http://{addr}/api/v1");
    let client =
        OpenRouterClient::with_key(cfg(&base), Budget::new(1_000_000), "k".into()).unwrap();
    let mut stream = client.chat_stream(&req("z-ai/glm-5.3")).await.unwrap();
    let mut deltas = String::new();
    while let Some(item) = stream.next().await {
        deltas.push_str(&item.unwrap().delta);
    }
    assert_eq!(deltas, "olá 🚀 café");
    assert!(!deltas.contains('\u{FFFD}'));
}

/// Garante que `chat_stream` adquire o permit de concorrencia ANTES de enviar o HTTP.
#[tokio::test]
async fn chat_stream_acquires_permit_before_sending_request() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::AsyncWriteExt;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(AtomicUsize::new(0));
    let seen_srv = seen.clone();
    let body = format!("{}data: [DONE]\n\n", sse_delta("ok"));
    tokio::spawn(async move {
        for _ in 0..2 {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let seen_req = seen_srv.clone();
            let body_req = body.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut buf).await;
                seen_req.fetch_add(1, Ordering::SeqCst);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n{}",
                    body_req.len(),
                    body_req
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });

    let base = format!("http://{addr}/api/v1");
    let mut c = cfg(&base);
    c.max_concurrent = 1;
    let client =
        Arc::new(OpenRouterClient::with_key(c, Budget::new(1_000_000), "k".into()).unwrap());

    let stream1 = client.chat_stream(&req("z-ai/glm-5.3")).await.unwrap();
    assert_eq!(seen.load(Ordering::SeqCst), 1);

    let client2 = client.clone();
    let second = tokio::spawn(async move { client2.chat_stream(&req("z-ai/glm-5.3")).await });
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(
        seen.load(Ordering::SeqCst),
        1,
        "segunda requisicao HTTP nao deve sair antes de liberar o permit"
    );

    drop(stream1);
    let mut stream2 = second.await.unwrap().unwrap();
    assert_eq!(seen.load(Ordering::SeqCst), 2);
    let mut deltas = String::new();
    while let Some(item) = stream2.next().await {
        deltas.push_str(&item.unwrap().delta);
    }
    assert_eq!(deltas, "ok");
}
