// Mock do `CloudInferenceV2.idl` para build sem feature `dds`.
// Campos idênticos ao IDL; paridade garantida pelos testes de contrato.

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CloudInferenceRequest {
    pub request_id: String,
    pub task_id: String,
    pub workflow_id: String,
    pub agent_id: String,
    pub model_name: String,
    pub messages_json: String,
    pub tools_json: String,
    pub tool_choice: String,
    pub temperature: f32,
    pub max_tokens: u32,
    pub stream: bool,
    pub lenient_truncation: bool,
    pub security_level: i32,
    pub provider_constraint: String,
    pub created_at_ns: u64,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CloudInferenceResult {
    pub request_id: String,
    pub seq_num: u32,
    pub content: String,
    pub tool_calls_json: String,
    pub is_final: bool,
    pub finish_reason: i32,
    pub model_used: String,
    pub provider_used: String,
    pub generation_id: String,
    pub tokens_prompt: u32,
    pub tokens_completion: u32,
    pub cost_microusd: u64,
    pub cost_known: bool,
    pub emitted_at_ns: u64,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CloudInferenceError {
    pub request_id: String,
    pub error_code: i32,
    pub error_kind: String,
    pub error_message: String,
    pub provider: String,
    pub retriable: bool,
    pub emitted_at_ns: u64,
}

/// Chave lógica (IDL @key): gateway_id.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CloudProviderStatus {
    pub gateway_id: String,
    pub provider: String,
    pub slots_idle: i32,
    pub slots_processing: i32,
    pub circuit_state: String,
    pub ready: bool,
    pub updated_at_ns: u64,
}
