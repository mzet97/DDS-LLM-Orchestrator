//! # openrouter
//!
//! Gateway cloud-only do DDS-LLM-Orchestrator: unico egress externo de
//! inferencia (POST /chat/completions), com catalogo de modelos versionado,
//! budget com reserva atomica, erros tipados e redacao de segredo.

pub mod catalog;
pub mod client;

pub use catalog::{
    CatalogError, ModelCatalog, ModelCatalogSnapshot, ModelMetadata, Tier, PLANNER_MODEL,
    TIER_MODELS,
};
pub use client::{
    read_key_from_dotenv, Budget, ChatMessage, ChatRequest, ChatResponse, ChatStream,
    JsonSchemaFormat, OpenRouterClient, OpenRouterConfig, OpenRouterError, ProviderRouting,
    ResponseFormat, StreamChunk, Usage,
};
