//! Fronteira do provedor de classificação. O router depende só desta trait:
//! testes usam `MockProvider`; produção usa `openai::OpenAiProvider`.

pub mod openai;

use crate::contract::Q12Decision;

/// Uso reportado pelo provedor (tokens da Responses API) — tipo unico,
/// compartilhado com frontier-openai (B1).
pub use frontier_openai::Usage;

/// Resposta bruta classificada (antes da validação Q12 do router).
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderOutput {
    /// Texto JSON devolvido pelo modelo (a validar com `Q12Decision`).
    pub json_text: String,
    pub model_reported: String,
    pub provider_request_id: String,
    pub usage: Usage,
}

/// Erros tipados do provider (mapeados para ReasonCode no router).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    #[error("timeout do provider após {0} ms")]
    Timeout(u64),
    #[error("rate limit (429) esgotado após retries")]
    RateLimit,
    #[error("autenticação/autorização recusada (HTTP {0}) — não repetir")]
    Auth(u16),
    #[error("erro do provider (HTTP {status}): {body}")]
    Provider { status: u16, body: String },
    #[error("modelo recusou a classificação (refusal)")]
    Refusal,
    #[error("resposta incompleta: {0}")]
    Incomplete(String),
    #[error("resposta sem conteúdo de texto utilizável")]
    EmptyOutput,
    #[error("orçamento excedido antes da chamada")]
    BudgetExceeded,
    #[error("chave de API ausente (OPENAI_API_KEY) no modo live")]
    MissingApiKey,
    #[error("transporte: {0}")]
    Transport(String),
}

impl ProviderError {
    /// ReasonCode DDS (ordem congelada da IDL) para a decisão DS_ERROR.
    pub fn reason_code(&self) -> i32 {
        use crate::wire::reason;
        match self {
            ProviderError::Timeout(_) => reason::TIMEOUT,
            ProviderError::RateLimit | ProviderError::BudgetExceeded => reason::OVERLOADED,
            ProviderError::Auth(_)
            | ProviderError::Provider { .. }
            | ProviderError::MissingApiKey
            | ProviderError::Transport(_) => reason::MODEL_UNAVAILABLE,
            ProviderError::Refusal | ProviderError::Incomplete(_) | ProviderError::EmptyOutput => {
                reason::OUTPUT_INVALID
            }
        }
    }

    /// Nome estável para audit/métricas (sem detalhe sensível).
    pub fn code(&self) -> &'static str {
        match self {
            ProviderError::Timeout(_) => "RC_TIMEOUT",
            ProviderError::RateLimit => "RC_RATE_LIMIT",
            ProviderError::Auth(_) => "RC_AUTH",
            ProviderError::Provider { .. } => "RC_PROVIDER_ERROR",
            ProviderError::Refusal => "RC_REFUSAL",
            ProviderError::Incomplete(_) => "RC_INCOMPLETE",
            ProviderError::EmptyOutput => "RC_SCHEMA_MISMATCH",
            ProviderError::BudgetExceeded => "RC_BUDGET_EXCEEDED",
            ProviderError::MissingApiKey => "RC_AUTH",
            ProviderError::Transport(_) => "RC_PROVIDER_ERROR",
        }
    }
}

/// Classificador remoto (única implementação de produção: OpenAI).
#[async_trait::async_trait]
pub trait DecisionProvider: Send + Sync {
    /// Classifica `user_text` (dado não confiável) com o prompt de sistema
    /// canónico já renderizado. Sem efeitos colaterais além da chamada.
    async fn classify(
        &self,
        system_prompt: &str,
        user_text: &str,
    ) -> Result<ProviderOutput, ProviderError>;
}

/// Provider determinístico para testes offline (nunca chama rede).
#[derive(Debug, Clone)]
pub struct MockProvider {
    pub decision: Q12Decision,
    pub fail_with: Option<ProviderError>,
    pub calls: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl MockProvider {
    pub fn new(decision: Q12Decision) -> Self {
        Self {
            decision,
            fail_with: None,
            calls: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }
    pub fn failing(e: ProviderError) -> Self {
        Self {
            decision: Q12Decision {
                qos_profile: "QI_BALANCED".into(),
                needs_planning: false,
                complexity: 1,
                urgency: 0,
                cap__rust_refactor: false,
                cap__python_refactor: false,
                cap__unit_testing: false,
                cap__security_audit: false,
                cap__code_review: false,
                cap__research: false,
                cap__summarization: false,
                cap__translation: false,
            },
            fail_with: Some(e),
            calls: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }
}

#[async_trait::async_trait]
impl DecisionProvider for MockProvider {
    async fn classify(
        &self,
        _system_prompt: &str,
        _user_text: &str,
    ) -> Result<ProviderOutput, ProviderError> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(e) = &self.fail_with {
            return Err(e.clone());
        }
        Ok(ProviderOutput {
            json_text: serde_json::to_string(&self.decision).expect("q12 serializável"),
            model_reported: "mock".into(),
            provider_request_id: "mock-1".into(),
            usage: Usage {
                input_tokens: 10,
                output_tokens: 20,
                cached_tokens: 0,
            },
        })
    }
}
