//! # openrouter
//!
//! Gateway cloud-only do DDS-LLM-Orchestrator: unico egress externo de
//! inferencia (POST /chat/completions), com catalogo de modelos versionado,
//! budget com reserva atomica, erros tipados e redacao de segredo.

pub mod catalog;
pub mod client;
pub mod discovery;
pub mod ledger;

pub use catalog::{
    CatalogError, ModelCatalog, ModelCatalogSnapshot, ModelMetadata, Tier, PLANNER_MODEL,
    TIER_MODELS,
};
pub use client::{
    read_key_from_dotenv, Budget, ChatMessage, ChatRequest, ChatResponse, ChatStream,
    FunctionDefinition, JsonSchemaFormat, LedgerConfig, OpenRouterClient, OpenRouterConfig,
    OpenRouterError, ProviderRouting, ResponseFormat, StreamChunk, ToolCall, ToolCallFunction,
    ToolDefinition, Usage,
};
pub use discovery::{
    capabilities_from_model_entry, parse_endpoints_response, parse_models_response, EndpointInfo,
    ExperimentalLockfile, LockEntry, LockError, ModelCapabilities,
};
pub use ledger::{CallRecord, Ledger, LedgerError, LedgerStatus};
