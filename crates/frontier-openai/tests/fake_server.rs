//! Testes de integracao contra um fake server HTTP local (loopback).
//!
//! NENHUMA chamada de rede externa: tudo em 127.0.0.1 com porta efemera.
//! Cobre: 200 valido, 429 temporario com retry, 401 sem retry, 5xx com retry
//! e falha, orcamento bloqueando antes da proxima chamada, refusal,
//! incomplete, timeout e guarda SSRF.

use frontier_openai::{ResponsesClient, ResponsesConfig, ResponsesError};
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

type Reply = (u16, Option<String>, String);

/// Sobe um servidor que responde as replicas na ordem, contando conexoes.
async fn fake_server(replies: Vec<Reply>) -> (String, Arc<Mutex<usize>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let replies = Arc::new(replies);
    let counter = Arc::new(Mutex::new(0usize));
    let counter_task = counter.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let replies = replies.clone();
            let counter = counter_task.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 16 * 1024];
                let _ = socket.read(&mut buf).await;
                let idx = {
                    let mut c = counter.lock().expect("lock");
                    let i = *c;
                    *c += 1;
                    i
                };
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

fn ok_body(text: &str) -> String {
    json!({
        "id": "resp_1",
        "model": "gpt-6-luna",
        "status": "completed",
        "output": [{"type": "message", "role": "assistant",
                    "content": [{"type": "output_text", "text": text}]}],
        "usage": {"input_tokens": 100, "output_tokens": 10,
                  "input_tokens_details": {"cached_tokens": 0}}
    })
    .to_string()
}

fn cfg(base: &str) -> ResponsesConfig {
    ResponsesConfig {
        base_url: base.to_string(),
        model: "gpt-6-luna".into(),
        reasoning_effort: "none".into(),
        timeout: Duration::from_millis(2_000),
        max_output_tokens: 256,
        max_retries: 2,
        budget_micro_usd: 0,
        prices: Default::default(),
    }
}

fn schema() -> serde_json::Value {
    json!({"type": "object", "additionalProperties": false})
}

#[tokio::test]
async fn ok_response_is_parsed_and_cost_is_counted() {
    let (base, counter) = fake_server(vec![(200, None, ok_body("{\"status\":\"ready\"}"))]).await;
    let client = ResponsesClient::with_key(cfg(&base), "k".into()).unwrap();
    let out = client
        .call("instr", "entrada", "plan_proposal_v1", &schema())
        .await
        .unwrap();
    assert_eq!(out.json_text, "{\"status\":\"ready\"}");
    assert_eq!(out.model_reported, "gpt-6-luna");
    assert_eq!(out.usage.input_tokens, 100);
    assert!(client.spent_micro() > 0);
    assert_eq!(*counter.lock().unwrap(), 1);
}

#[tokio::test]
async fn temporary_429_retries_then_succeeds() {
    let (base, counter) = fake_server(vec![
        (
            429,
            Some("0".to_string()),
            json!({"error": {"code": "rate_limit_exceeded"}}).to_string(),
        ),
        (200, None, ok_body("{\"status\":\"ready\"}")),
    ])
    .await;
    let client = ResponsesClient::with_key(cfg(&base), "k".into()).unwrap();
    let out = client
        .call("instr", "entrada", "plan_proposal_v1", &schema())
        .await
        .unwrap();
    assert!(out.json_text.contains("ready"));
    assert_eq!(*counter.lock().unwrap(), 2, "deve ter retentado uma vez");
}

#[tokio::test]
async fn quota_429_without_retry_after_is_not_retried() {
    let (base, counter) = fake_server(vec![(
        429,
        None,
        json!({"error": {"code": "insufficient_quota"}}).to_string(),
    )])
    .await;
    let mut c = cfg(&base);
    c.max_retries = 3;
    let client = ResponsesClient::with_key(c, "k".into()).unwrap();
    let err = client
        .call("instr", "entrada", "plan_proposal_v1", &schema())
        .await
        .unwrap_err();
    assert!(matches!(err, ResponsesError::Provider { status: 429, .. }));
    assert_eq!(*counter.lock().unwrap(), 1, "quota/billing nao retenta");
}

#[tokio::test]
async fn auth_401_never_retries() {
    let (base, counter) = fake_server(vec![(401, None, "{}".to_string())]).await;
    let mut c = cfg(&base);
    c.max_retries = 3;
    let client = ResponsesClient::with_key(c, "k".into()).unwrap();
    let err = client
        .call("instr", "entrada", "plan_proposal_v1", &schema())
        .await
        .unwrap_err();
    assert_eq!(err, ResponsesError::Auth(401));
    assert_eq!(*counter.lock().unwrap(), 1);
}

#[tokio::test]
async fn server_error_retries_and_then_fails() {
    let (base, counter) = fake_server(vec![
        (500, None, "{}".to_string()),
        (503, None, "{}".to_string()),
    ])
    .await;
    let mut c = cfg(&base);
    c.max_retries = 1;
    let client = ResponsesClient::with_key(c, "k".into()).unwrap();
    let err = client
        .call("instr", "entrada", "plan_proposal_v1", &schema())
        .await
        .unwrap_err();
    assert!(matches!(err, ResponsesError::Provider { status: 503, .. }));
    assert_eq!(*counter.lock().unwrap(), 2);
}

#[tokio::test]
async fn budget_blocks_before_the_next_call() {
    let (base, counter) = fake_server(vec![(200, None, ok_body("{\"status\":\"ready\"}"))]).await;
    let mut c = cfg(&base);
    c.budget_micro_usd = 1;
    let client = ResponsesClient::with_key(c, "k".into()).unwrap();
    // primeira chamada gasta mais que o teto de 1 micro-USD
    client
        .call("instr", "entrada", "plan_proposal_v1", &schema())
        .await
        .unwrap();
    assert!(client.spent_micro() >= 1);
    let err = client
        .call("instr", "entrada", "plan_proposal_v1", &schema())
        .await
        .unwrap_err();
    assert_eq!(err, ResponsesError::BudgetExceeded);
    assert_eq!(
        *counter.lock().unwrap(),
        1,
        "orcamento bloqueia ANTES de abrir conexao"
    );
}

#[tokio::test]
async fn refusal_and_incomplete_are_distinct_over_http() {
    let (base, _) = fake_server(vec![(
        200,
        None,
        json!({"status":"completed","output":[{"content":[{"type":"refusal","refusal":"nao"}]}]})
            .to_string(),
    )])
    .await;
    let client = ResponsesClient::with_key(cfg(&base), "k".into()).unwrap();
    assert_eq!(
        client
            .call("instr", "entrada", "plan_proposal_v1", &schema())
            .await
            .unwrap_err(),
        ResponsesError::Refusal
    );

    let (base, _) = fake_server(vec![(
        200,
        None,
        json!({"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"output":[]})
            .to_string(),
    )])
    .await;
    let client = ResponsesClient::with_key(cfg(&base), "k".into()).unwrap();
    assert!(matches!(
        client
            .call("instr", "entrada", "plan_proposal_v1", &schema())
            .await
            .unwrap_err(),
        ResponsesError::Incomplete(_)
    ));
}

#[tokio::test]
async fn unexpected_schema_output_is_typed() {
    let (base, _) = fake_server(vec![(200, None, ok_body("nao é json"))]).await;
    let client = ResponsesClient::with_key(cfg(&base), "k".into()).unwrap();
    // o cliente devolve o texto; quem valida o schema e o dominio (luna-planner)
    let out = client
        .call("instr", "entrada", "plan_proposal_v1", &schema())
        .await
        .unwrap();
    assert_eq!(out.json_text, "nao é json");
}

#[tokio::test]
async fn timeout_is_typed_and_bounded() {
    // servidor que aceita e nao responde
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf).await;
                tokio::time::sleep(Duration::from_secs(5)).await;
                let _ = socket
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                    .await;
            });
        }
    });
    let mut c = cfg(&format!("http://127.0.0.1:{port}"));
    c.timeout = Duration::from_millis(150);
    c.max_retries = 0;
    let client = ResponsesClient::with_key(c, "k".into()).unwrap();
    let err = client
        .call("instr", "entrada", "plan_proposal_v1", &schema())
        .await
        .unwrap_err();
    assert!(matches!(err, ResponsesError::Timeout(_)));
}

#[tokio::test]
async fn ssrf_base_url_is_rejected_without_network() {
    let mut c = cfg("http://evil.example");
    c.max_retries = 0;
    let client = ResponsesClient::with_key(c, "k".into()).unwrap();
    let err = client
        .call("instr", "entrada", "plan_proposal_v1", &schema())
        .await
        .unwrap_err();
    assert!(matches!(err, ResponsesError::Transport(_)));
    assert!(err.to_string().contains("https"));
}
