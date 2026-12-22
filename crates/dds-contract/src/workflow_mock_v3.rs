// Mock do `WorkflowPlanningV3.idl` para build sem `dds` (W4).
// Campos idênticos ao IDL; a paridade com o gerado é travada por teste.

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NodeTier {
    pub node_id: String,                    // bound 64
    pub difficulty_tier_requested: i32,     // -1 = ausente
    pub difficulty_tier_effective: i32,     // -1 = ausente
    pub openrouter_model_requested: String, // bound 256
    pub openrouter_model_resolved: String,  // bound 256
}

/// Chaves lógicas (IDL @key): request_id.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TierDirective {
    pub request_id: String, // bound 64
    pub tier: i32,
    pub created_at_ns: u64,
    pub payload_hash: String, // bound 64
}

/// Chaves lógicas (IDL @key): plan_revision, workflow_id.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowNodeTiers {
    pub workflow_id: String, // bound 64
    pub plan_revision: u32,
    pub schema_version: u16,
    pub plan_hash: String,          // bound 64
    pub nodes: Vec<NodeTier>,       // bound seq 32
    pub created_at_ns: u64,
}
