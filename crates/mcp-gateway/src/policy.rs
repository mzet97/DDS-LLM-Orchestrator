//! Re-exporta a política distribuída fail-closed canônica do Governance Plane
//! (`policy_engine::distributed`), mantendo a API pública do `mcp-gateway`
//! estável enquanto compartilha a mesma semântica com `llm-gateway` e
//! `frontier-runtime`.

pub use policy_engine::distributed::{
    DenialReason, DistributedPolicy, DistributedPolicyDecision as PolicyDecision,
    PolicyIngestError, DEFAULT_FUTURE_SKEW, DEFAULT_POLICY_ID, DEFAULT_POLICY_MAX_AGE,
};
