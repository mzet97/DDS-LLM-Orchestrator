//! Backend da Luna via OpenRouter (W3), produzindo plan-proposal.v2.
//!
//! Trait propria (PlannerBackendV2) para nao quebrar o caminho v1, que segue
//! existindo para o roteador historico. O modelo do PLANEJADOR vem do
//! catalogo (nunca do texto do LLM); o tier por no e proposto pelo modelo e
//! validado/canonizado pelo compilador Rust.
//!
//! Fail-closed: erro do gateway, recusa, corte de stream, JSON invalido ou
//! schema violado viram erro tipado — nunca um plano inventado nem fallback
//! para outro modelo.

use crate::proposal_v2::{
    plan_proposal_v2_json_schema, PlanProposalV2, ProposalV2Error, SCHEMA_NAME,
};
use openrouter::{
    Budget, ChatMessage, ChatRequest, JsonSchemaFormat, ModelCatalog, OpenRouterClient,
    OpenRouterConfig, OpenRouterError, ProviderRouting, ResponseFormat,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// Entrada do planejador v2.
#[derive(Debug, Clone)]
pub struct PlannerInputV2 {
    pub instructions: String,
    pub input: String,
    pub schema_name: &'static str,
    pub schema: serde_json::Value,
}

impl PlannerInputV2 {
    /// Entrada canonica: system prompt v2 + RUNTIME_CONTEXT/USER_INTENT.
    pub fn from_context(ctx: &crate::prompt::RuntimeContext, instructions: &str) -> Self {
        Self {
            instructions: instructions.to_string(),
            input: ctx.render_input(),
            schema_name: SCHEMA_NAME,
            schema: plan_proposal_v2_json_schema(),
        }
    }
}

/// Resultado de uma chamada bem-sucedida (proposta + telemetria).
#[derive(Debug, Clone, PartialEq)]
pub struct PlannerOutcomeV2 {
    pub proposal: PlanProposalV2,
    pub model_reported: String,
    pub generation_id: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Custo real reportado; None = desconhecido (nunca zero).
    pub cost_microusd: Option<u64>,
    pub latency_ms: u64,
}

/// Erros do planejador v2.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlannerErrorV2 {
    #[error("gateway: {0}")]
    Gateway(#[from] OpenRouterError),
    #[error("proposta invalida: {0}")]
    Proposal(#[from] ProposalV2Error),
}

impl PlannerErrorV2 {
    pub fn code(&self) -> &'static str {
        match self {
            PlannerErrorV2::Gateway(e) => e.code(),
            PlannerErrorV2::Proposal(_) => "RC_OUTPUT_INVALID",
        }
    }
}

/// Seam de provedor do planejador v2.
#[async_trait::async_trait]
pub trait PlannerBackendV2: Send + Sync {
    async fn propose_v2(&self, input: &PlannerInputV2) -> Result<PlannerOutcomeV2, PlannerErrorV2>;
    fn model_id(&self) -> String;
}

/// Backend OpenRouter (unico de producao no MVP cloud-only).
pub struct OpenRouterLunaBackend {
    client: OpenRouterClient,
    catalog: ModelCatalog,
}

impl OpenRouterLunaBackend {
    pub fn new(client: OpenRouterClient, catalog: ModelCatalog) -> Self {
        Self { client, catalog }
    }

    /// Constroi o cliente a partir do ambiente/.env (chave nunca em argumento).
    pub fn from_env_or_dotenv(
        cfg: OpenRouterConfig,
        budget: Budget,
        env_file: &std::path::Path,
        catalog: ModelCatalog,
    ) -> Result<Self, OpenRouterError> {
        let client = OpenRouterClient::from_env_or_dotenv(cfg, budget, env_file)?;
        Ok(Self::new(client, catalog))
    }

    pub fn spent_micro(&self) -> u64 {
        self.client.budget().spent_micro()
    }

    /// Corpo da requisicao (testavel sem rede).
    pub fn build_request(&self, input: &PlannerInputV2) -> ChatRequest {
        ChatRequest {
            model: self.catalog.planner_model().to_string(),
            messages: vec![
                ChatMessage {
                    role: "system".into(),
                    content: input.instructions.clone(),
                    ..Default::default()
                },
                ChatMessage {
                    role: "user".into(),
                    content: input.input.clone(),
                    ..Default::default()
                },
            ],
            response_format: Some(ResponseFormat {
                kind: "json_schema".into(),
                json_schema: JsonSchemaFormat {
                    name: input.schema_name.to_string(),
                    strict: true,
                    schema: input.schema.clone(),
                },
            }),
            max_tokens: Some(self.catalog.limits.max_output_tokens),
            temperature: None,
            stream: false,
            provider: Some(ProviderRouting {
                require_parameters: Some(true),
                allow_fallbacks: Some(false),
                only: None,
                order: None,
            }),
            ..Default::default()
        }
    }
}

#[async_trait::async_trait]
impl PlannerBackendV2 for OpenRouterLunaBackend {
    async fn propose_v2(&self, input: &PlannerInputV2) -> Result<PlannerOutcomeV2, PlannerErrorV2> {
        let req = self.build_request(input);
        let started = Instant::now();
        let resp = self.client.chat(&req).await?;
        let proposal = PlanProposalV2::from_json_str(&resp.content)?;
        Ok(PlannerOutcomeV2 {
            proposal,
            model_reported: resp.model,
            generation_id: resp.id,
            input_tokens: resp.usage.prompt_tokens,
            output_tokens: resp.usage.completion_tokens,
            cost_microusd: resp.usage.cost_microusd,
            latency_ms: started.elapsed().as_millis() as u64,
        })
    }

    fn model_id(&self) -> String {
        self.catalog.planner_model().to_string()
    }
}

/// Backend deterministico para testes offline (nunca chama rede).
#[derive(Debug, Clone)]
pub struct MockBackendV2 {
    pub proposal: PlanProposalV2,
    pub fail_with: Option<PlannerErrorV2>,
    pub calls: Arc<AtomicU64>,
}

impl MockBackendV2 {
    pub fn new(proposal: PlanProposalV2) -> Self {
        Self {
            proposal,
            fail_with: None,
            calls: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn call_count(&self) -> u64 {
        self.calls.load(Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl PlannerBackendV2 for MockBackendV2 {
    async fn propose_v2(
        &self,
        _input: &PlannerInputV2,
    ) -> Result<PlannerOutcomeV2, PlannerErrorV2> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(e) = &self.fail_with {
            return Err(e.clone());
        }
        Ok(PlannerOutcomeV2 {
            proposal: self.proposal.clone(),
            model_reported: "mock".into(),
            generation_id: "gen-mock".into(),
            input_tokens: 10,
            output_tokens: 20,
            cost_microusd: None,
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
    use crate::proposal_v2::{Capability, NodeAction, OutputDecl, ProposalNodeV2, ProposalStatus};
    use crate::tags::OutputType;

    fn catalog() -> ModelCatalog {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../config/models.openrouter.toml");
        ModelCatalog::from_toml(&std::fs::read_to_string(path).expect("catalogo")).expect("valido")
    }

    fn input() -> PlannerInputV2 {
        PlannerInputV2 {
            instructions: "instr".into(),
            input: "ctx".into(),
            schema_name: SCHEMA_NAME,
            schema: plan_proposal_v2_json_schema(),
        }
    }

    fn proposal() -> PlanProposalV2 {
        PlanProposalV2 {
            schema_version: "plan-proposal.v2".into(),
            status: ProposalStatus::Ready,
            summary: "s".into(),
            questions: vec![],
            nodes: vec![ProposalNodeV2 {
                node_id: "a".into(),
                title: "t".into(),
                instruction: "i".into(),
                action: NodeAction::Llm,
                capability: Capability::Analysis,
                tool_id: None,
                depends_on: vec![],
                input_refs: vec![],
                outputs: vec![OutputDecl {
                    key: "o".into(),
                    output_type: OutputType::Json,
                }],
                difficulty_tier: Some(openrouter::Tier::Low),
                tier_rationale: None,
            }],
            final_node_id: Some("a".into()),
        }
    }

    fn backend() -> OpenRouterLunaBackend {
        let cfg = OpenRouterConfig {
            live_requests_enabled: true,
            ..OpenRouterConfig::default()
        };
        let client = OpenRouterClient::with_key(cfg, Budget::new(1_000_000), "k".into()).unwrap();
        OpenRouterLunaBackend::new(client, catalog())
    }

    #[test]
    fn request_uses_planner_model_and_strict_schema() {
        let b = backend();
        let req = b.build_request(&input());
        assert_eq!(req.model, "openai/gpt-6-luna");
        assert_eq!(req.messages.len(), 2);
        assert_eq!(req.messages[0].role, "system");
        let rf = req.response_format.expect("response_format");
        assert_eq!(rf.kind, "json_schema");
        assert!(rf.json_schema.strict);
        assert_eq!(rf.json_schema.name, "plan_proposal_v2");
        let pr = req.provider.expect("provider");
        assert_eq!(pr.require_parameters, Some(true));
        assert_eq!(pr.allow_fallbacks, Some(false));
        assert!(req.temperature.is_none(), "nao assumir temperature");
    }

    #[test]
    fn schema_v2_is_the_strict_one() {
        let s = plan_proposal_v2_json_schema();
        assert_eq!(
            s["properties"]["schema_version"]["enum"][0],
            "plan-proposal.v2"
        );
        assert_eq!(
            s["$defs"]["node"]["additionalProperties"],
            serde_json::json!(false)
        );
    }

    #[tokio::test]
    async fn mock_backend_returns_proposal_and_counts_calls() {
        let b = MockBackendV2::new(proposal());
        let out = b.propose_v2(&input()).await.unwrap();
        assert_eq!(out.proposal.nodes.len(), 1);
        assert_eq!(out.generation_id, "gen-mock");
        assert_eq!(out.cost_microusd, None, "custo desconhecido, nunca zero");
        assert_eq!(b.call_count(), 1);
    }

    #[tokio::test]
    async fn gateway_error_is_typed_and_never_invents_a_plan() {
        let b = MockBackendV2 {
            proposal: proposal(),
            fail_with: Some(PlannerErrorV2::Gateway(OpenRouterError::Refusal)),
            calls: Arc::new(AtomicU64::new(0)),
        };
        let err = b.propose_v2(&input()).await.unwrap_err();
        assert_eq!(err.code(), "RC_REFUSAL");
    }

    #[test]
    fn model_id_comes_from_the_catalog() {
        assert_eq!(backend().model_id(), "openai/gpt-6-luna");
    }
}
