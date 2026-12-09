//! # luna-planner
//!
//! Planejador de fronteira do DDS-LLM-Orchestrator (Frontier DAG):
//!
//! - tags: parser estrito do bloco inicial delimitado por tres hifens;
//! - request: workflow-request.v1 canonico + gate de politica;
//! - wire: projecoes para o contrato DDS v1 (intencao + decisao
//!   deterministica) e para os topicos v2;
//! - digest: payload_hash documental (mesma familia do contrato v1).
//!
//! Regra central (ADR-01): QoS e do usuario. A decisao publicada por este
//! caminho e deterministica, derivada da tag de QoS; nenhum modelo escolhe
//! QoS. O planejador (Luna) so propoe o DAG.

pub mod adapter;
pub mod adapter_v2;
pub mod audit;
pub mod backend;
pub mod backend_openrouter;
pub mod compiler;
pub mod compiler_v2;
pub mod digest;
pub mod plan_meta;
pub mod prompt;
pub mod prompt_v2;
pub mod proposal;
pub mod proposal_v2;
pub mod request;
pub mod request_v2;
pub mod tags;
pub mod token_policy;
pub mod wire;

#[cfg(feature = "research-openai")]
pub use backend::OpenAiLunaBackend;
pub use backend::{
    MockBackend, PlannerBackend, PlannerError, PlannerInput, PlannerOutcome, PlannerProviderError,
};
pub use prompt::{prompt_hash, Limits, RuntimeContext, SYSTEM_PROMPT};
pub use proposal::{PlanProposal, ProposalError, ProposalStatus};
pub use request::{
    AdminPolicy, Attachment, Directives, RequestError, RequestedStep, WorkflowRequest,
};
pub use tags::{
    parse, Approval, Mode, OutputFormat, OutputType, ParsedInput, ParsedTags, Privacy, QosProfile,
    TagError, TagErrorKind,
};
