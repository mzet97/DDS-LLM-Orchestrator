//! # frontier-openai
//!
//! Cliente da Responses API da OpenAI para os modelos de fronteira do
//! projeto (gpt-6-luna). Responsabilidades:
//!
//! - montar o corpo com `instructions` + `input`, `store: false`,
//!   `text.format = json_schema` estrito e `reasoning.effort`;
//! - NAO enviar `temperature`, `tools`, memoria ou web;
//! - retries apenas em 429 temporario (Retry-After / rate_limit / slow_down)
//!   e 5xx, com backoff exponencial e jitter;
//! - 400/401/403 nunca retentam; refusal, incomplete, saida vazia e JSON
//!   invalido sao erros distintos;
//! - budget em micro-USD bloqueia ANTES da chamada;
//! - SSRF: base_url so HTTPS, exceto loopback (testes com fake server);
//! - segredo so de OPENAI_API_KEY; erros sao truncados/redigidos.
//!
//! Nenhuma chamada de rede acontece em teste: a suite usa um fake server
//! HTTP local em loopback.

pub mod dotenv;

use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Precos versionados (USD por 1M tokens) — configuracao, nao constante eterna.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceTable {
    pub version: &'static str,
    pub input_per_m: f64,
    pub cached_per_m: f64,
    pub output_per_m: f64,
}

impl Default for PriceTable {
    /// Pagina oficial consultada em 2026-12-08 (developers.openai.com/pricing).
    fn default() -> Self {
        Self {
            version: "openai-pricing-2026-12-08",
            input_per_m: 0.10,
            cached_per_m: 0.01,
            output_per_m: 0.50,
        }
    }
}

/// Uso reportado pela Responses API.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
}

impl PriceTable {
    /// Custo em micro-USD (arredondado para cima) de um uso.
    pub fn cost_micro(&self, u: &Usage) -> u64 {
        let fresh = u.input_tokens.saturating_sub(u.cached_tokens);
        let usd = (fresh as f64 * self.input_per_m
            + u.cached_tokens as f64 * self.cached_per_m
            + u.output_tokens as f64 * self.output_per_m)
            / 1_000_000.0;
        (usd * 1_000_000.0).ceil() as u64
    }
}

/// Saida bruta da Responses API (antes da validacao de dominio).
#[derive(Debug, Clone, PartialEq)]
pub struct ResponsesOutput {
    /// Texto JSON devolvido pelo modelo (ainda nao validado).
    pub json_text: String,
    pub model_reported: String,
    pub provider_request_id: String,
    pub usage: Usage,
}

/// Erros tipados do cliente.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResponsesError {
    #[error("timeout do provider apos {0} ms")]
    Timeout(u64),
    #[error("rate limit (429) esgotado apos retries")]
    RateLimit,
    #[error("autenticacao/autorizacao recusada (HTTP {0}) — nao repetir")]
    Auth(u16),
    #[error("erro do provider (HTTP {status}): {body}")]
    Provider { status: u16, body: String },
    #[error("modelo recusou a resposta (refusal)")]
    Refusal,
    #[error("resposta incompleta: {0}")]
    Incomplete(String),
    #[error("resposta sem conteudo de texto utilizavel")]
    EmptyOutput,
    #[error("orcamento excedido antes da chamada")]
    BudgetExceeded,
    #[error("chave de API ausente (OPENAI_API_KEY)")]
    MissingApiKey,
    #[error("transporte: {0}")]
    Transport(String),
}

impl ResponsesError {
    /// Nome estavel para audit/metricas (sem detalhe sensivel).
    pub fn code(&self) -> &'static str {
        match self {
            ResponsesError::Timeout(_) => "RC_TIMEOUT",
            ResponsesError::RateLimit => "RC_RATE_LIMIT",
            ResponsesError::Auth(_) => "RC_AUTH",
            ResponsesError::Provider { .. } => "RC_PROVIDER_ERROR",
            ResponsesError::Refusal => "RC_REFUSAL",
            ResponsesError::Incomplete(_) => "RC_INCOMPLETE",
            ResponsesError::EmptyOutput => "RC_SCHEMA_MISMATCH",
            ResponsesError::BudgetExceeded => "RC_BUDGET_EXCEEDED",
            ResponsesError::MissingApiKey => "RC_AUTH",
            ResponsesError::Transport(_) => "RC_PROVIDER_ERROR",
        }
    }

    /// Causa tipada e retentavel?
    pub fn retryable(&self) -> bool {
        match self {
            ResponsesError::RateLimit | ResponsesError::Timeout(_) => true,
            ResponsesError::Provider { status, .. } => *status >= 500,
            _ => false,
        }
    }
}

/// Configuracao do cliente (sem segredo — a chave vem do ambiente).
#[derive(Debug, Clone)]
pub struct ResponsesConfig {
    pub base_url: String,
    pub model: String,
    pub reasoning_effort: String,
    pub timeout: Duration,
    pub max_output_tokens: u32,
    pub max_retries: u32,
    /// Teto de gasto em micro-USD; 0 = sem teto.
    pub budget_micro_usd: u64,
    pub prices: PriceTable,
}

impl Default for ResponsesConfig {
    fn default() -> Self {
        Self {
            base_url: "https://api.openai.com".into(),
            model: "gpt-6-luna".into(),
            reasoning_effort: "none".into(),
            timeout: Duration::from_millis(30_000),
            max_output_tokens: 2_048,
            max_retries: 3,
            budget_micro_usd: 0,
            prices: PriceTable::default(),
        }
    }
}

/// Cliente da Responses API (pool reqwest) + contador de gasto.
pub struct ResponsesClient {
    client: reqwest::Client,
    cfg: ResponsesConfig,
    api_key: String,
    spent_micro: AtomicU64,
}

impl ResponsesClient {
    /// Le OPENAI_API_KEY do ambiente; sem chave, erro tipado (o chamador
    /// continua capaz de rodar offline/mock).
    pub fn from_env(cfg: ResponsesConfig) -> Result<Self, ResponsesError> {
        let key = std::env::var("OPENAI_API_KEY")
            .ok()
            .filter(|k| !k.trim().is_empty())
            .ok_or(ResponsesError::MissingApiKey)?;
        Self::with_key(cfg, key)
    }

    /// Variável de ambiente tem precedencia; se ausente, le OPENAI_API_KEY de
    /// um arquivo .env (nunca versionado). Sem os dois, erro tipado.
    pub fn from_env_or_dotenv(
        cfg: ResponsesConfig,
        dotenv_path: &std::path::Path,
    ) -> Result<Self, ResponsesError> {
        if let Ok(key) = std::env::var("OPENAI_API_KEY") {
            if !key.trim().is_empty() {
                return Self::with_key(cfg, key);
            }
        }
        match dotenv::read_api_key(dotenv_path) {
            Some(key) => Self::with_key(cfg, key),
            None => Err(ResponsesError::MissingApiKey),
        }
    }

    pub fn with_key(cfg: ResponsesConfig, api_key: String) -> Result<Self, ResponsesError> {
        let client = reqwest::Client::builder()
            .timeout(cfg.timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| ResponsesError::Transport(redact(&e.to_string())))?;
        Ok(Self {
            client,
            cfg,
            api_key,
            spent_micro: AtomicU64::new(0),
        })
    }

    /// Base customizada so em HTTPS, exceto loopback (testes locais).
    pub fn validate_base_url(url: &str) -> Result<(), ResponsesError> {
        if url.starts_with("https://") {
            return Ok(());
        }
        if url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost") {
            return Ok(());
        }
        Err(ResponsesError::Transport(format!(
            "base_url deve ser https (recebido: {})",
            url.chars().take(40).collect::<String>()
        )))
    }

    pub fn spent_micro(&self) -> u64 {
        self.spent_micro.load(Ordering::SeqCst)
    }

    pub fn config(&self) -> &ResponsesConfig {
        &self.cfg
    }

    fn build_body(
        &self,
        instructions: &str,
        input: &str,
        schema_name: &str,
        schema: &Value,
    ) -> Value {
        json!({
            "model": self.cfg.model,
            "store": false,
            "reasoning": {"effort": self.cfg.reasoning_effort},
            "max_output_tokens": self.cfg.max_output_tokens,
            "instructions": instructions,
            "input": [
                {"role": "user", "content": [{"type": "input_text", "text": input}]}
            ],
            "text": {
                "format": {
                    "type": "json_schema",
                    "name": schema_name,
                    "strict": true,
                    "schema": schema
                }
            }
        })
    }

    async fn attempt(
        &self,
        instructions: &str,
        input: &str,
        schema_name: &str,
        schema: &Value,
    ) -> Result<ResponsesOutput, ResponsesError> {
        if self.cfg.budget_micro_usd > 0 && self.spent_micro() >= self.cfg.budget_micro_usd {
            return Err(ResponsesError::BudgetExceeded);
        }
        Self::validate_base_url(&self.cfg.base_url)?;
        let url = format!("{}/v1/responses", self.cfg.base_url.trim_end_matches('/'));
        let resp = tokio::time::timeout(
            self.cfg.timeout,
            self.client
                .post(&url)
                .bearer_auth(&self.api_key)
                .json(&self.build_body(instructions, input, schema_name, schema))
                .send(),
        )
        .await
        .map_err(|_| ResponsesError::Timeout(self.cfg.timeout.as_millis() as u64))?
        .map_err(|e| {
            if e.is_timeout() {
                ResponsesError::Timeout(self.cfg.timeout.as_millis() as u64)
            } else {
                ResponsesError::Transport(redact(&e.to_string()))
            }
        })?;
        let status = resp.status();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok());
        let text = resp
            .text()
            .await
            .map_err(|e| ResponsesError::Transport(redact(&e.to_string())))?;
        if status.is_success() {
            return parse_response(&text, &self.cfg.prices, &self.spent_micro);
        }
        let body: String = text.chars().take(256).collect();
        let code = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| {
                v.get("error")
                    .and_then(|e| e.get("code"))
                    .and_then(|c| c.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_default();
        match status.as_u16() {
            401 | 403 => Err(ResponsesError::Auth(status.as_u16())),
            429 if is_temporary_429(&code, retry_after.is_some()) => Err(ResponsesError::RateLimit),
            429 => Err(ResponsesError::Provider {
                status: 429,
                body: format!("quota/billing sem retry: {body}"),
            }),
            s if s >= 500 => Err(ResponsesError::Provider { status: s, body }),
            s => Err(ResponsesError::Provider { status: s, body }),
        }
    }

    /// Chama a Responses API com retries seguros.
    pub async fn call(
        &self,
        instructions: &str,
        input: &str,
        schema_name: &str,
        schema: &Value,
    ) -> Result<ResponsesOutput, ResponsesError> {
        let mut last: Option<ResponsesError> = None;
        for attempt in 0..=self.cfg.max_retries {
            match self.attempt(instructions, input, schema_name, schema).await {
                Ok(o) => return Ok(o),
                Err(e) => {
                    let retryable = e.retryable();
                    last = Some(e);
                    if !retryable || attempt == self.cfg.max_retries {
                        break;
                    }
                    let base = 200u64 << attempt;
                    let jitter = (std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.subsec_millis() as u64)
                        .unwrap_or(0))
                        % 100;
                    tokio::time::sleep(Duration::from_millis(base + jitter)).await;
                }
            }
        }
        Err(last.unwrap_or(ResponsesError::EmptyOutput))
    }
}

fn is_temporary_429(code: &str, has_retry_after: bool) -> bool {
    has_retry_after || code.contains("rate_limit") || code.contains("slow_down")
}

/// Trunca/redige mensagens de erro (reqwest nunca ecoa o header Authorization).
pub fn redact(s: &str) -> String {
    s.chars().take(256).collect()
}

/// Parse tipado do output da Responses API (sem assumir output[0]).
pub fn parse_response(
    text: &str,
    prices: &PriceTable,
    spent_micro: &AtomicU64,
) -> Result<ResponsesOutput, ResponsesError> {
    let v: Value = serde_json::from_str(text).map_err(|_| ResponsesError::EmptyOutput)?;
    let status = v.get("status").and_then(|s| s.as_str()).unwrap_or("");
    if status == "incomplete" {
        let reason = v
            .get("incomplete_details")
            .and_then(|d| d.get("reason"))
            .and_then(|r| r.as_str())
            .unwrap_or("desconhecido")
            .to_string();
        return Err(ResponsesError::Incomplete(reason));
    }
    if status == "failed" {
        return Err(ResponsesError::Provider {
            status: 0,
            body: "response status=failed".into(),
        });
    }
    let usage = Usage {
        input_tokens: v
            .get("usage")
            .and_then(|u| u.get("input_tokens"))
            .and_then(|t| t.as_u64())
            .unwrap_or(0),
        output_tokens: v
            .get("usage")
            .and_then(|u| u.get("output_tokens"))
            .and_then(|t| t.as_u64())
            .unwrap_or(0),
        cached_tokens: v
            .get("usage")
            .and_then(|u| u.get("input_tokens_details"))
            .and_then(|u| u.get("cached_tokens"))
            .and_then(|t| t.as_u64())
            .unwrap_or(0),
    };
    spent_micro.fetch_add(prices.cost_micro(&usage), Ordering::SeqCst);
    let mut json_text: Option<String> = None;
    if let Some(output) = v.get("output").and_then(|o| o.as_array()) {
        for item in output {
            if let Some(content) = item.get("content").and_then(|c| c.as_array()) {
                for part in content {
                    match part.get("type").and_then(|t| t.as_str()) {
                        Some("refusal") => return Err(ResponsesError::Refusal),
                        Some("output_text") => {
                            if let Some(t) = part.get("text").and_then(|t| t.as_str()) {
                                json_text = Some(t.to_string());
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    let json_text = json_text.ok_or(ResponsesError::EmptyOutput)?;
    Ok(ResponsesOutput {
        json_text,
        model_reported: v
            .get("model")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string(),
        provider_request_id: v
            .get("id")
            .and_then(|i| i.as_str())
            .unwrap_or("")
            .to_string(),
        usage,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok_body() -> String {
        json!({
            "id": "resp_123",
            "model": "gpt-6-luna",
            "status": "completed",
            "output": [{
                "type": "message", "role": "assistant",
                "content": [{"type": "output_text", "text": "{\"status\":\"ready\"}"}]
            }],
            "usage": {"input_tokens": 1000, "output_tokens": 100,
                      "input_tokens_details": {"cached_tokens": 200}}
        })
        .to_string()
    }

    #[test]
    fn parses_output_text_anywhere_and_usage() {
        let spent = AtomicU64::new(0);
        let o = parse_response(&ok_body(), &PriceTable::default(), &spent).unwrap();
        assert!(o.json_text.contains("ready"));
        assert_eq!(o.usage.input_tokens, 1000);
        assert_eq!(o.usage.cached_tokens, 200);
        assert_eq!(o.model_reported, "gpt-6-luna");
        assert!(spent.load(Ordering::SeqCst) > 0);
    }

    #[test]
    fn refusal_incomplete_and_failed_are_distinct() {
        let spent = AtomicU64::new(0);
        let refusal =
            json!({"status":"completed","output":[{"content":[{"type":"refusal","refusal":"no"}]}]})
                .to_string();
        assert_eq!(
            parse_response(&refusal, &PriceTable::default(), &spent),
            Err(ResponsesError::Refusal)
        );
        let inc = json!({"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"output":[]}).to_string();
        assert!(matches!(
            parse_response(&inc, &PriceTable::default(), &spent),
            Err(ResponsesError::Incomplete(_))
        ));
        let failed = json!({"status":"failed","output":[]}).to_string();
        assert!(matches!(
            parse_response(&failed, &PriceTable::default(), &spent),
            Err(ResponsesError::Provider { .. })
        ));
        let empty = json!({"status":"completed","output":[]}).to_string();
        assert_eq!(
            parse_response(&empty, &PriceTable::default(), &spent),
            Err(ResponsesError::EmptyOutput)
        );
        assert_eq!(
            parse_response("nao é json", &PriceTable::default(), &spent),
            Err(ResponsesError::EmptyOutput)
        );
    }

    #[test]
    fn cost_formula_is_auditable() {
        let p = PriceTable::default();
        assert_eq!(
            p.cost_micro(&Usage {
                input_tokens: 1_000_000,
                output_tokens: 1_000_000,
                cached_tokens: 0
            }),
            600_000
        );
    }

    #[test]
    fn base_url_requires_https_except_loopback() {
        assert!(ResponsesClient::validate_base_url("https://api.openai.com").is_ok());
        assert!(ResponsesClient::validate_base_url("http://127.0.0.1:8080").is_ok());
        assert!(ResponsesClient::validate_base_url("http://localhost:9").is_ok());
        assert!(ResponsesClient::validate_base_url("http://evil.example").is_err());
    }

    #[test]
    fn missing_key_is_typed_error() {
        std::env::remove_var("OPENAI_API_KEY");
        assert_eq!(
            ResponsesClient::from_env(ResponsesConfig::default()).map(|_| ()),
            Err(ResponsesError::MissingApiKey)
        );
    }

    #[test]
    fn retry_policy_is_explicit() {
        assert!(ResponsesError::RateLimit.retryable());
        assert!(ResponsesError::Timeout(1).retryable());
        assert!(ResponsesError::Provider {
            status: 500,
            body: String::new()
        }
        .retryable());
        assert!(!ResponsesError::Auth(401).retryable());
        assert!(!ResponsesError::Provider {
            status: 400,
            body: String::new()
        }
        .retryable());
        assert!(!ResponsesError::Refusal.retryable());
        assert!(!ResponsesError::BudgetExceeded.retryable());
    }

    #[test]
    fn body_has_no_tools_temperature_or_store() {
        let cfg = ResponsesConfig::default();
        let client = ResponsesClient::with_key(cfg, "k".into()).unwrap();
        let body = client.build_body(
            "instr",
            "entrada",
            "plan_proposal_v1",
            &json!({"type":"object"}),
        );
        assert_eq!(body["store"], json!(false));
        assert!(body.get("tools").is_none());
        assert!(body.get("temperature").is_none());
        assert_eq!(body["instructions"], json!("instr"));
        assert_eq!(body["text"]["format"]["name"], json!("plan_proposal_v1"));
        assert_eq!(body["text"]["format"]["strict"], json!(true));
        assert_eq!(body["reasoning"]["effort"], json!("none"));
    }
}
