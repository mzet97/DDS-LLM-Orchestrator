//! Adaptador fino sobre frontier-openai (B1).
//!
//! O roteador Q12 continua com sua propria superficie (OpenAiConfig,
//! OpenAiProvider, ProviderError), mas o TRANSPORTE, os retries, o budget, a
//! guarda SSRF e a redacao de segredo vivem em `frontier-openai` — um unico
//! cliente HTTP pago no workspace.
//!
//! Diferenca de forma do pedido: o system prompt vai em `instructions` e a
//! entrada do usuario em `input` (padrao da Responses API), em vez de duas
//! mensagens. Semanticamente equivalente para a classificacao Q12.

use super::{DecisionProvider, ProviderError, ProviderOutput, Usage};
use crate::schema::{q12_json_schema, SCHEMA_NAME};
use frontier_openai::{ResponsesClient, ResponsesConfig, ResponsesError};
use std::sync::atomic::AtomicU64;

/// Precos versionados (compartilhados com o planejador).
pub use frontier_openai::PriceTable;

/// Configuracao do provider (sem segredo — a chave vem do ambiente).
#[derive(Debug, Clone)]
pub struct OpenAiConfig {
    pub base_url: String,
    pub model: String,
    pub reasoning_effort: String,
    pub timeout: std::time::Duration,
    pub max_output_tokens: u32,
    pub max_retries: u32,
    pub budget_micro_usd: u64,
    pub prices: PriceTable,
}

impl Default for OpenAiConfig {
    fn default() -> Self {
        Self {
            base_url: "https://api.openai.com".into(),
            model: "gpt-6-luna".into(),
            reasoning_effort: "none".into(),
            timeout: std::time::Duration::from_millis(30_000),
            max_output_tokens: 512,
            max_retries: 3,
            budget_micro_usd: 0,
            prices: PriceTable::default(),
        }
    }
}

impl OpenAiConfig {
    fn to_responses(&self) -> ResponsesConfig {
        ResponsesConfig {
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            reasoning_effort: self.reasoning_effort.clone(),
            timeout: self.timeout,
            max_output_tokens: self.max_output_tokens,
            max_retries: self.max_retries,
            budget_micro_usd: self.budget_micro_usd,
            prices: self.prices,
        }
    }
}

/// Mapeia o erro do cliente compartilhado para o erro do roteador.
fn map_err(e: ResponsesError) -> ProviderError {
    match e {
        ResponsesError::Timeout(ms) => ProviderError::Timeout(ms),
        ResponsesError::RateLimit => ProviderError::RateLimit,
        ResponsesError::Auth(code) => ProviderError::Auth(code),
        ResponsesError::Provider { status, body } => ProviderError::Provider { status, body },
        ResponsesError::Refusal => ProviderError::Refusal,
        ResponsesError::Incomplete(reason) => ProviderError::Incomplete(reason),
        ResponsesError::EmptyOutput => ProviderError::EmptyOutput,
        ResponsesError::BudgetExceeded => ProviderError::BudgetExceeded,
        ResponsesError::MissingApiKey => ProviderError::MissingApiKey,
        ResponsesError::Transport(msg) => ProviderError::Transport(msg),
    }
}

fn to_output(o: frontier_openai::ResponsesOutput) -> ProviderOutput {
    ProviderOutput {
        json_text: o.json_text,
        model_reported: o.model_reported,
        provider_request_id: o.provider_request_id,
        usage: Usage {
            input_tokens: o.usage.input_tokens,
            output_tokens: o.usage.output_tokens,
            cached_tokens: o.usage.cached_tokens,
        },
    }
}

/// Cliente Responses (pool reqwest) + contador de gasto.
pub struct OpenAiProvider {
    client: ResponsesClient,
}

impl OpenAiProvider {
    /// Le OPENAI_API_KEY do ambiente; sem chave, erro tipado.
    pub fn from_env(cfg: OpenAiConfig) -> Result<Self, ProviderError> {
        ResponsesClient::from_env(cfg.to_responses())
            .map(|client| Self { client })
            .map_err(map_err)
    }

    pub fn with_key(cfg: OpenAiConfig, api_key: String) -> Result<Self, ProviderError> {
        ResponsesClient::with_key(cfg.to_responses(), api_key)
            .map(|client| Self { client })
            .map_err(map_err)
    }

    /// Base customizada so em HTTPS, exceto loopback (testes locais).
    pub fn validate_base_url(url: &str) -> Result<(), ProviderError> {
        ResponsesClient::validate_base_url(url).map_err(map_err)
    }

    pub fn spent_micro(&self) -> u64 {
        self.client.spent_micro()
    }
}

/// Parse tipado do output da Responses API (delega ao cliente compartilhado).
pub fn parse_response(
    text: &str,
    prices: &PriceTable,
    spent_micro: &AtomicU64,
) -> Result<ProviderOutput, ProviderError> {
    frontier_openai::parse_response(text, prices, spent_micro)
        .map(to_output)
        .map_err(map_err)
}

#[async_trait::async_trait]
impl DecisionProvider for OpenAiProvider {
    async fn classify(
        &self,
        system_prompt: &str,
        user_text: &str,
    ) -> Result<ProviderOutput, ProviderError> {
        let out = self
            .client
            .call(system_prompt, user_text, SCHEMA_NAME, &q12_json_schema())
            .await
            .map_err(map_err)?;
        Ok(to_output(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::Ordering;

    fn ok_body() -> String {
        json!({
            "id": "resp_123",
            "model": "gpt-6-luna",
            "status": "completed",
            "output": [{
                "type": "message", "role": "assistant",
                "content": [{"type": "output_text", "text": "{\"qos_profile\":\"QI_BALANCED\"}"}]
            }],
            "usage": {"input_tokens": 1000, "output_tokens": 100, "input_tokens_details": {"cached_tokens": 200}}
        })
        .to_string()
    }

    #[test]
    fn parses_output_text_anywhere_and_usage() {
        let spent = AtomicU64::new(0);
        let o = parse_response(&ok_body(), &PriceTable::default(), &spent).unwrap();
        assert!(o.json_text.contains("QI_BALANCED"));
        assert_eq!(o.usage.input_tokens, 1000);
        assert_eq!(o.usage.cached_tokens, 200);
        assert!(spent.load(Ordering::SeqCst) > 0);
    }

    #[test]
    fn refusal_and_incomplete_are_distinct_errors() {
        let spent = AtomicU64::new(0);
        let refusal = json!({"status":"completed","output":[{"content":[{"type":"refusal","refusal":"no"}]}]}).to_string();
        assert_eq!(
            parse_response(&refusal, &PriceTable::default(), &spent),
            Err(ProviderError::Refusal)
        );
        let inc = json!({"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"output":[]}).to_string();
        assert!(matches!(
            parse_response(&inc, &PriceTable::default(), &spent),
            Err(ProviderError::Incomplete(_))
        ));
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
        assert!(OpenAiProvider::validate_base_url("https://api.openai.com").is_ok());
        assert!(OpenAiProvider::validate_base_url("http://127.0.0.1:8080").is_ok());
        assert!(OpenAiProvider::validate_base_url("http://evil.example").is_err());
    }

    #[test]
    fn missing_key_is_typed_error() {
        std::env::remove_var("OPENAI_API_KEY");
        assert_eq!(
            OpenAiProvider::from_env(OpenAiConfig::default()).map(|_| ()),
            Err(ProviderError::MissingApiKey)
        );
    }
}
