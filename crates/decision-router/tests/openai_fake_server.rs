//! Testes do provider OpenAI contra um fake server HTTP local (offline,
//! custo zero). Cobrem sucesso, refusal, 429-com-retry, 401 sem retry e
//! budget — nunca a API real.

use decision_router::contract::Q12Decision;
use decision_router::provider::openai::{OpenAiConfig, OpenAiProvider};
use decision_router::provider::{DecisionProvider, ProviderError};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn q12_json() -> String {
    serde_json::to_string(&Q12Decision {
        qos_profile: "QI_STREAM_LIKE".into(),
        needs_planning: true,
        complexity: 2,
        urgency: 1,
        cap__rust_refactor: false,
        cap__python_refactor: false,
        cap__unit_testing: false,
        cap__security_audit: false,
        cap__code_review: false,
        cap__research: true,
        cap__summarization: false,
        cap__translation: true,
    })
    .unwrap()
}

fn response_body(status: u16, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn ok_responses_body() -> String {
    serde_json::json!({
        "id": "resp_fake",
        "model": "gpt-6-luna",
        "status": "completed",
        "output": [{"type": "message", "content": [{"type": "output_text", "text": q12_json()}]}],
        "usage": {"input_tokens": 500, "output_tokens": 60, "input_tokens_details": {"cached_tokens": 0}}
    })
    .to_string()
}

/// Sobe um servidor descartável que responde `responses` em sequência.
fn spawn_server(responses: Vec<String>) -> (String, Arc<AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits2 = hits.clone();
    std::thread::spawn(move || {
        for expected in responses {
            let (mut stream, _) = match listener.accept() {
                Ok(s) => s,
                Err(_) => return,
            };
            hits2.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 8192];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(expected.as_bytes());
        }
    });
    (format!("http://{addr}"), hits)
}

fn provider(base: String, retries: u32) -> OpenAiProvider {
    let mut cfg = OpenAiConfig {
        base_url: base,
        max_retries: retries,
        ..OpenAiConfig::default()
    };
    cfg.timeout = std::time::Duration::from_millis(5_000);
    OpenAiProvider::with_key(cfg, "test-key-not-real".into()).unwrap()
}

#[tokio::test]
async fn fake_server_success_parses_q12() {
    let (base, hits) = spawn_server(vec![response_body(200, &ok_responses_body())]);
    let out = provider(base, 0)
        .classify("sys", "stream each section")
        .await
        .unwrap();
    let q = Q12Decision::from_json_str(&out.json_text).unwrap();
    assert_eq!(q.qos_profile, "QI_STREAM_LIKE");
    assert!(q.cap__translation);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn fake_server_429_then_success_retries() {
    let (base, hits) = spawn_server(vec![
        response_body(
            429,
            r#"{"error":{"code":"rate_limit_exceeded","message":"slow"}}"#,
        ),
        response_body(200, &ok_responses_body()),
    ]);
    let out = provider(base, 2).classify("sys", "x").await.unwrap();
    assert!(out.json_text.contains("QI_STREAM_LIKE"));
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn fake_server_401_never_retries() {
    let (base, hits) = spawn_server(vec![response_body(
        401,
        r#"{"error":{"code":"invalid_api_key","message":"bad key"}}"#,
    )]);
    let e = provider(base, 3).classify("sys", "x").await.unwrap_err();
    assert_eq!(e, ProviderError::Auth(401));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn fake_server_500_exhausts_retries() {
    let body = response_body(500, r#"{"error":{"code":"server_error","message":"boom"}}"#);
    let (base, hits) = spawn_server(vec![body.clone(), body.clone(), body]);
    let e = provider(base, 2).classify("sys", "x").await.unwrap_err();
    assert!(matches!(e, ProviderError::Provider { status: 500, .. }));
    assert_eq!(hits.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn budget_zero_calls_when_spent_reaches_cap() {
    let (base, hits) = spawn_server(vec![response_body(200, &ok_responses_body())]);
    let mut cfg = OpenAiConfig {
        base_url: base,
        max_retries: 0,
        ..OpenAiConfig::default()
    };
    cfg.budget_micro_usd = 1; // 1 micro-USD: primeira chamada estoura o teto depois
    let p = OpenAiProvider::with_key(cfg, "k".into()).unwrap();
    let _ = p.classify("s", "x").await.unwrap();
    let e = p.classify("s", "x").await.unwrap_err();
    assert_eq!(e, ProviderError::BudgetExceeded);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}
