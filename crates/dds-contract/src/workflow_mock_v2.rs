// GERADO por m1_02_mock_gen.py a partir de src/rust/crates/dds-contract/idl/WorkflowPlanningV2.schema.json — não editar à mão.
// Mock do build sem `dds`; a paridade com o IDL é travada por teste.

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RequestedStep {
    pub node_id: String,  // bound 64
    pub goal: String,  // bound 2048
    pub depends_on: Vec<String>,  // bound seq 32
    pub qos_override: i32,
    pub output_type: i32,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Attachment {
    pub artifact_ref: String,  // bound 256
    pub sha256: String,  // bound 64
    pub media_type: String,  // bound 128
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PlanInputRef {
    pub name: String,  // bound 64
    pub source: i32,
    pub node_id: String,  // bound 64
    pub output_key: String,  // bound 64
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PlanOutputDecl {
    pub key: String,  // bound 64
    pub output_type: i32,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PlanNodeMeta {
    pub node_id: String,  // bound 64
    pub action: i32,
    pub effective_qos_profile: i32,
    pub endpoint_profile_id: String,  // bound 64
    pub approval_required: bool,
    pub input_refs: Vec<PlanInputRef>,  // bound seq 16
    pub outputs: Vec<PlanOutputDecl>,  // bound seq 8
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NodeResult {
    pub node_id: String,  // bound 64
    pub task_id: String,  // bound 70
    pub status: i32,
    pub result_ref: String,  // bound 256
    pub error_code: String,  // bound 64
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowError {
    pub code: String,  // bound 64
    pub message: String,  // bound 512
    pub node_id: String,  // bound 64
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowMetrics {
    pub planning_latency_ms: u32,
    pub execution_latency_ms: u32,
    pub api_input_tokens: u32,
    pub api_output_tokens: u32,
    pub api_cost_microusd: u64,
}

/// Chaves lógicas (IDL @key): request_id.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowRequest {
    pub request_id: String,  // bound 64
    pub workflow_id: String,  // bound 64
    pub client_id: String,  // bound 64
    pub schema_version: u16,
    pub intent: String,  // bound 65536
    pub qos_profile: i32,
    pub mode: i32,
    pub max_parallelism: u16,
    pub deadline_ms: u32,
    pub budget_microusd: u64,
    pub output_format: i32,
    pub approval: i32,
    pub privacy: i32,
    pub requested_steps: Vec<RequestedStep>,  // bound seq 32
    pub attachments: Vec<Attachment>,  // bound seq 16
    pub policy_revision: u32,
    pub capability_catalog_revision: u32,
    pub created_at_ns: u64,
    pub payload_hash: String,  // bound 64
}

/// Chaves lógicas (IDL @key): plan_revision, workflow_id.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowPlanMeta {
    pub workflow_id: String,  // bound 64
    pub plan_revision: u32,
    pub schema_version: u16,
    pub request_id: String,  // bound 64
    pub intent_revision: u32,
    pub effective_decision_id: String,  // bound 64
    pub final_node_id: String,  // bound 64
    pub plan_hash: String,  // bound 64
    pub prompt_hash: String,  // bound 64
    pub policy_hash: String,  // bound 64
    pub catalog_hash: String,  // bound 64
    pub planner_model: String,  // bound 256
    pub approval_state: i32,
    pub workflow_qos_profile: i32,
    pub max_parallelism: u16,
    pub nodes: Vec<PlanNodeMeta>,  // bound seq 32
    pub created_at_ns: u64,
}

/// Chaves lógicas (IDL @key): plan_revision, workflow_id.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowApproval {
    pub workflow_id: String,  // bound 64
    pub plan_revision: u32,
    pub schema_version: u16,
    pub approved_by: String,  // bound 64
    pub decision: i32,
    pub reason: String,  // bound 512
    pub created_at_ns: u64,
}

/// Chaves lógicas (IDL @key): plan_revision, workflow_id.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowResult {
    pub workflow_id: String,  // bound 64
    pub plan_revision: u32,
    pub schema_version: u16,
    pub request_id: String,  // bound 64
    pub plan_hash: String,  // bound 64
    pub status: i32,
    pub output_format: i32,
    pub final_artifact_ref: String,  // bound 256
    pub node_results: Vec<NodeResult>,  // bound seq 32
    pub metrics: WorkflowMetrics,
    pub errors: Vec<WorkflowError>,  // bound seq 32
    pub created_at_ns: u64,
}
