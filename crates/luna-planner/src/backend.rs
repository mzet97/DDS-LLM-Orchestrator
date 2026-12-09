//! PlannerBackend: seam de provedor do planejador (F3).
//!
//! A trait e assincrona e independente de provider; a implementacao inicial e
//! OpenAI Luna (Responses API + Structured Outputs estrito). Um backend local
//! futuro implementa a MESMA trait sem tocar em contratos nem no compilador.
//!
//! Fail-closed: timeout, refusal, incomplete, JSON invalido, schema violado e
//! estouro de orcamento sao erros tipados — NUNCA um plano inventado nem
//! fallback silencioso para outro modelo ou template.

use crate::prompt::SYSTEM_PROMPT;
use crate::proposal::{plan_proposal_json_schema, PlanProposal, ProposalError, SCHEMA_NAME};
#[cfg(feature = "research-openai")]
use frontier_openai::{ResponsesClient, ResponsesConfig, ResponsesError};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
#[cfg(feature = "research-openai")]
use std::time::Instant;

/// Entrada do planejador (instrucoes + contexto + contrato de saida).
#[derive(Debug, Clone)]
pub struct PlannerInput {
    pub instructions: String,
    pub input: String,
    pub schema_name: &'static str,
    pub schema: serde_json::Value,
}

impl PlannerInput {
    /// Entrada canonica: system prompt versionado + RUNTIME_CONTEXT/USER_INTENT.
    pub fn from_context(ctx: &crate::prompt::RuntimeContext) -> Self {
        Self {
            instructions: SYSTEM_PROMPT.to_string(),
            input: ctx.render_input(),
            schema_name: SCHEMA_NAME,
            schema: plan_proposal_json_schema(),
        }
    }
}

/// Resultado de uma chamada bem-sucedida (proposta + telemetria).
#[derive(Debug, Clone, PartialEq)]
pub struct PlannerOutcome {
    pub proposal: PlanProposal,
    pub model_reported: String,
    pub provider_request_id: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
    pub cost_microusd: u64,
    pub latency_ms: u64,
}

/// Falha de provedor do planejador, INDEPENDENTE de fornecedor.
///
/// O caminho ativo usa OpenRouter (`backend_openrouter`, com seu proprio
/// `PlannerErrorV2`); o backend OpenAI v1 e research-only e fica atras da
/// feature `research-openai`. Este tipo existe para que o crate NAO dependa
/// de `frontier-openai` no build padrao, preservando os mesmos codigos
/// estaveis (`code()`) que o resto do engine consome.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlannerProviderError {
    #[error("timeout do provider apos {0} ms")]
    Timeout(u64),
    #[error("rate limit (429) esgotado apos retries")]
    RateLimit,
    #[error("autenticacao/autorizacao recusada (HTTP {0})")]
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
    #[error("chave de API ausente")]
    MissingApiKey,
    #[error("transporte: {0}")]
    Transport(String),
}

impl PlannerProviderError {
    /// Causa estavel para audit/telemetria (mesmos codigos de
    /// `frontier_openai::ResponsesError`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Timeout(_) => "RC_TIMEOUT",
            Self::RateLimit => "RC_RATE_LIMIT",
            Self::Auth(_) => "RC_AUTH",
            Self::Provider { .. } => "RC_PROVIDER_ERROR",
            Self::Refusal => "RC_REFUSAL",
            Self::Incomplete(_) => "RC_INCOMPLETE",
            Self::EmptyOutput => "RC_SCHEMA_MISMATCH",
            Self::BudgetExceeded => "RC_BUDGET_EXCEEDED",
            Self::MissingApiKey => "RC_AUTH",
            Self::Transport(_) => "RC_PROVIDER_ERROR",
        }
    }

    /// Causa tipada e retentavel?
    pub fn retryable(&self) -> bool {
        match self {
            Self::RateLimit | Self::Timeout(_) => true,
            Self::Provider { status, .. } => *status >= 500,
            _ => false,
        }
    }
}

#[cfg(feature = "research-openai")]
impl From<ResponsesError> for PlannerProviderError {
    fn from(e: ResponsesError) -> Self {
        match e {
            ResponsesError::Timeout(ms) => Self::Timeout(ms),
            ResponsesError::RateLimit => Self::RateLimit,
            ResponsesError::Auth(s) => Self::Auth(s),
            ResponsesError::Provider { status, body } => Self::Provider { status, body },
            ResponsesError::Refusal => Self::Refusal,
            ResponsesError::Incomplete(r) => Self::Incomplete(r),
            ResponsesError::EmptyOutput => Self::EmptyOutput,
            ResponsesError::BudgetExceeded => Self::BudgetExceeded,
            ResponsesError::MissingApiKey => Self::MissingApiKey,
            ResponsesError::Transport(t) => Self::Transport(t),
        }
    }
}

/// Erros do planejador (tipados; mapeados para ReasonCode no engine).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlannerError {
    #[error("provider: {0}")]
    Provider(#[from] PlannerProviderError),
    #[error("proposta invalida: {0}")]
    Proposal(#[from] ProposalError),
}

#[cfg(feature = "research-openai")]
impl From<ResponsesError> for PlannerError {
    fn from(e: ResponsesError) -> Self {
        PlannerError::Provider(PlannerProviderError::from(e))
    }
}

impl PlannerError {
    /// Causa estavel para audit/telemetria (sem detalhe sensivel).
    pub fn code(&self) -> &'static str {
        match self {
            PlannerError::Provider(e) => e.code(),
            PlannerError::Proposal(ProposalError::InvalidJson(_)) => "RC_SCHEMA_MISMATCH",
            PlannerError::Proposal(ProposalError::SchemaVersion(_)) => "RC_SCHEMA_MISMATCH",
            PlannerError::Proposal(_) => "RC_OUTPUT_INVALID",
        }
    }
}

/// Seam de provedor do planejador.
#[async_trait::async_trait]
pub trait PlannerBackend: Send + Sync {
    async fn propose(&self, input: &PlannerInput) -> Result<PlannerOutcome, PlannerError>;
    fn model_id(&self) -> String;
}

/// Backend OpenAI Luna (research-only: feature `research-openai`).
#[cfg(feature = "research-openai")]
pub struct OpenAiLunaBackend {
    client: ResponsesClient,
}

#[cfg(feature = "research-openai")]
impl OpenAiLunaBackend {
    /// Le OPENAI_API_KEY do ambiente; sem chave, erro tipado.
    pub fn from_env(cfg: ResponsesConfig) -> Result<Self, PlannerError> {
        Ok(Self {
            client: ResponsesClient::from_env(cfg)?,
        })
    }

    /// Ambiente tem precedencia; sem chave, le OPENAI_API_KEY do arquivo .env
    /// (nunca versionado). Sem os dois, erro tipado — nada e gasto.
    pub fn from_env_or_dotenv(
        cfg: ResponsesConfig,
        dotenv_path: &std::path::Path,
    ) -> Result<Self, PlannerError> {
        Ok(Self {
            client: ResponsesClient::from_env_or_dotenv(cfg, dotenv_path)?,
        })
    }

    pub fn with_key(cfg: ResponsesConfig, api_key: String) -> Result<Self, PlannerError> {
        Ok(Self {
            client: ResponsesClient::with_key(cfg, api_key)?,
        })
    }

    pub fn spent_micro(&self) -> u64 {
        self.client.spent_micro()
    }
}

#[cfg(feature = "research-openai")]
#[async_trait::async_trait]
impl PlannerBackend for OpenAiLunaBackend {
    async fn propose(&self, input: &PlannerInput) -> Result<PlannerOutcome, PlannerError> {
        let started = Instant::now();
        let out = self
            .client
            .call(
                &input.instructions,
                &input.input,
                input.schema_name,
                &input.schema,
            )
            .await?;
        let proposal = PlanProposal::from_json_str(&out.json_text)?;
        Ok(PlannerOutcome {
            proposal,
            model_reported: out.model_reported,
            provider_request_id: out.provider_request_id,
            input_tokens: out.usage.input_tokens,
            output_tokens: out.usage.output_tokens,
            cached_tokens: out.usage.cached_tokens,
            cost_microusd: self.client.spent_micro(),
            latency_ms: started.elapsed().as_millis() as u64,
        })
    }

    fn model_id(&self) -> String {
        self.client.config().model.clone()
    }
}

/// Backend deterministico para testes offline (nunca chama rede).
#[derive(Debug, Clone)]
pub struct MockBackend {
    pub proposal: PlanProposal,
    pub fail_with: Option<PlannerError>,
    pub calls: Arc<AtomicU64>,
}

impl MockBackend {
    pub fn new(proposal: PlanProposal) -> Self {
        Self {
            proposal,
            fail_with: None,
            calls: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn failing(error: PlannerError) -> Self {
        Self {
            proposal: PlanProposal {
                schema_version: crate::proposal::SCHEMA_VERSION.to_string(),
                status: crate::proposal::ProposalStatus::Rejected,
                summary: "mock".into(),
                questions: vec![],
                nodes: vec![],
                final_node_id: None,
            },
            fail_with: Some(error),
            calls: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn call_count(&self) -> u64 {
        self.calls.load(Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl PlannerBackend for MockBackend {
    async fn propose(&self, _input: &PlannerInput) -> Result<PlannerOutcome, PlannerError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(e) = &self.fail_with {
            return Err(e.clone());
        }
        Ok(PlannerOutcome {
            proposal: self.proposal.clone(),
            model_reported: "mock".into(),
            provider_request_id: "mock-1".into(),
            input_tokens: 10,
            output_tokens: 20,
            cached_tokens: 0,
            cost_microusd: 0,
            latency_ms: 0,
        })
    }

    fn model_id(&self) -> String {
        "mock".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proposal::{ProposalStatus, SCHEMA_VERSION};

    fn ready() -> PlanProposal {
        PlanProposal {
            schema_version: SCHEMA_VERSION.to_string(),
            status: ProposalStatus::Ready,
            summary: "s".into(),
            questions: vec![],
            nodes: vec![],
            final_node_id: Some("n1".into()),
        }
    }

    fn input() -> PlannerInput {
        PlannerInput {
            instructions: SYSTEM_PROMPT.to_string(),
            input: "ctx".into(),
            schema_name: SCHEMA_NAME,
            schema: plan_proposal_json_schema(),
        }
    }

    #[tokio::test]
    async fn mock_backend_returns_the_proposal_and_counts_calls() {
        let b = MockBackend::new(ready());
        let out = b.propose(&input()).await.unwrap();
        assert_eq!(out.proposal.status, ProposalStatus::Ready);
        assert_eq!(b.call_count(), 1);
        assert_eq!(b.model_id(), "mock");
    }

    #[tokio::test]
    async fn mock_backend_failure_is_typed_and_never_invents_a_plan() {
        let b = MockBackend::failing(PlannerError::Provider(PlannerProviderError::Refusal));
        let err = b.propose(&input()).await.unwrap_err();
        assert_eq!(err.code(), "RC_REFUSAL");
        assert_eq!(b.call_count(), 1);
    }

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(
            PlannerError::Provider(PlannerProviderError::Timeout(1)).code(),
            "RC_TIMEOUT"
        );
        assert_eq!(
            PlannerError::Provider(PlannerProviderError::BudgetExceeded).code(),
            "RC_BUDGET_EXCEEDED"
        );
        assert_eq!(
            PlannerError::Proposal(ProposalError::InvalidJson("x".into())).code(),
            "RC_SCHEMA_MISMATCH"
        );
        assert_eq!(
            PlannerError::Proposal(ProposalError::ReadyWithoutPlan).code(),
            "RC_OUTPUT_INVALID"
        );
    }

    #[test]
    fn planner_input_uses_the_canonical_prompt_and_schema() {
        let parsed = crate::tags::parse("---\n#qos:critical\n---\ntexto\n").unwrap();
        let req = crate::request::build_request(
            &parsed,
            &crate::request::AdminPolicy::default(),
            "req-1".into(),
            vec![],
            vec![],
        )
        .unwrap();
        let ctx = crate::prompt::RuntimeContext {
            workflow_request: req,
            agents: vec![],
            tools: vec![],
            resources: vec![],
            limits: crate::prompt::Limits::default(),
            policy_version: "v1".into(),
            policy_hash: "ph".into(),
            catalog_hash: "ch".into(),
        };
        let input = PlannerInput::from_context(&ctx);
        assert_eq!(input.instructions, SYSTEM_PROMPT);
        assert_eq!(input.schema_name, "plan_proposal_v1");
        assert_eq!(
            input.schema["additionalProperties"],
            serde_json::json!(false)
        );
        assert!(input.input.contains("RUNTIME_CONTEXT"));
    }

    #[cfg(feature = "research-openai")]
    #[test]
    fn missing_key_is_typed_and_no_network_is_used() {
        std::env::remove_var("OPENAI_API_KEY");
        let err = OpenAiLunaBackend::from_env(ResponsesConfig::default())
            .err()
            .expect("sem chave deve falhar");
        assert_eq!(err.code(), "RC_AUTH");
    }
}
