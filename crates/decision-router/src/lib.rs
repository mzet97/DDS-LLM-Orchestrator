//! # decision-router — Frontier Decision Router 100% Rust
//!
//! Recebe `Workflow.Intent` (DDS fase 900), classifica com `gpt-6-luna`
//! (OpenAI Responses, Structured Outputs) sob `POLICY_V7`/`QUESTIONS_REVISION=2`,
//! valida os 12 eixos e publica `Routing.Decision` pelo contrato existente.
//! O `workflow-engine` continua sendo a autoridade de admissão/materialização.
//!
//! Sem feature `dds`: núcleo puro + providers testáveis offline (mock/fake
//! HTTP local). Nenhum Python em runtime (REQ-FR-001).

pub mod audit;
pub mod config;
pub mod contract;
#[cfg(feature = "dds")]
pub mod dds;
pub mod digest;
pub mod eval;
pub mod policy;
pub mod provider;
pub mod router;
pub mod schema;
pub mod wire;

pub use contract::{Q12Decision, QUESTIONS_REVISION};
pub use provider::openai::{OpenAiConfig, OpenAiProvider, PriceTable};
pub use provider::{DecisionProvider, MockProvider, ProviderError};
pub use router::{DecisionRouter, Mode, Outcome, RouterConfig};
