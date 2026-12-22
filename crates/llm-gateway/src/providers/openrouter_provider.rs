//! Adaptador OpenRouter para o `llm-gateway` (Cloud Inference Plane).
//!
//! Usa `openrouter::OpenRouterClient` (com `Budget` / `Ledger` SQLite fail-closed,
//! redação de segredos e `allow_fallbacks = false` explícito).

use std::sync::Arc;

use dds_contract::cloud_finish_reason;
use dds_contract::cloud_inference::dds_llm_cloud_v2::{
    CloudInferenceError, CloudInferenceRequest, CloudInferenceResult,
};
use dds_contract::generated::orchestrator::{LLMInferenceRequest, LLMInferenceResult};
use futures_util::StreamExt;
use openrouter::{
    ChatMessage, ChatRequest, OpenRouterClient, OpenRouterError, ProviderRouting, ToolDefinition,
};

use crate::providers::{now_ns, ChunkSink, CloudInferenceProvider};
use crate::{GatewayError, LlmProvider, Provider};

/// Adaptador OpenRouter que implementa tanto `CloudInferenceProvider` (overlay v2
/// com streaming + function calling + custo/generation_id) quanto `LlmProvider`
/// (contrato legado `LLM.*`).
pub struct OpenRouterCloudProvider {
    client: Arc<OpenRouterClient>,
    provider_label: String,
}

impl OpenRouterCloudProvider {
    pub fn new(client: OpenRouterClient) -> Self {
        Self {
            client: Arc::new(client),
            provider_label: "openrouter".to_string(),
        }
    }

    pub fn from_arc(client: Arc<OpenRouterClient>) -> Self {
        Self {
            client,
            provider_label: "openrouter".to_string(),
        }
    }

    pub fn client(&self) -> &Arc<OpenRouterClient> {
        &self.client
    }

    fn build_chat_request(
        &self,
        req: &CloudInferenceRequest,
    ) -> Result<ChatRequest, CloudInferenceError> {
        if req.model_name.trim().is_empty() {
            return Err(self.error_of(
                &req.request_id,
                400,
                "invalid_model",
                "model_name vazio na requisicao",
                false,
            ));
        }
        let messages: Vec<ChatMessage> = serde_json::from_str(&req.messages_json).map_err(|e| {
            self.error_of(
                &req.request_id,
                400,
                "invalid_messages",
                &format!("messages_json invalido: {e}"),
                false,
            )
        })?;
        if messages.is_empty() {
            return Err(self.error_of(
                &req.request_id,
                400,
                "invalid_messages",
                "messages_json nao pode ser vazio",
                false,
            ));
        }

        let tools: Option<Vec<ToolDefinition>> = if req.tools_json.trim().is_empty() {
            None
        } else {
            let parsed: Vec<ToolDefinition> =
                serde_json::from_str(&req.tools_json).map_err(|e| {
                    self.error_of(
                        &req.request_id,
                        400,
                        "invalid_tools",
                        &format!("tools_json invalido: {e}"),
                        false,
                    )
                })?;
            if parsed.is_empty() {
                None
            } else {
                Some(parsed)
            }
        };

        Ok(ChatRequest {
            model: req.model_name.clone(),
            messages,
            temperature: Some(f64::from(req.temperature)),
            max_tokens: (req.max_tokens > 0).then_some(req.max_tokens),
            stream: req.stream && tools.is_none(),
            response_format: None,
            provider: Some(ProviderRouting {
                require_parameters: Some(true),
                allow_fallbacks: Some(false),
                ..ProviderRouting::default()
            }),
            tools,
        })
    }

    fn error_of(
        &self,
        request_id: &str,
        code: i32,
        kind: &str,
        message: &str,
        retriable: bool,
    ) -> CloudInferenceError {
        CloudInferenceError {
            request_id: request_id.to_string(),
            error_code: code,
            error_kind: kind.to_string(),
            error_message: message.to_string(),
            provider: self.provider_label.clone(),
            retriable,
            emitted_at_ns: now_ns(),
        }
    }

    fn map_openrouter_err(&self, request_id: &str, err: OpenRouterError) -> CloudInferenceError {
        let (code, kind, retriable) = match &err {
            OpenRouterError::LiveDisabled => (403, "live_disabled", false),
            OpenRouterError::Auth(c) => (i32::from(*c), "auth", false),
            OpenRouterError::RateLimit { .. } => (429, "rate_limited", true),
            OpenRouterError::Provider { status, .. } => {
                (i32::from(*status), "upstream_server", true)
            }
            OpenRouterError::Timeout(_)
            | OpenRouterError::ConnectTimeout(_)
            | OpenRouterError::FirstTokenTimeout(_)
            | OpenRouterError::IdleTimeout(_)
            | OpenRouterError::TotalTimeout(_) => (504, "timeout", true),
            OpenRouterError::BudgetExceeded | OpenRouterError::PaymentRequired => {
                (402, "budget_exceeded", false)
            }
            OpenRouterError::Ledger(_) => (402, "ledger_denied", false),
            OpenRouterError::BadRequest { status, .. } => {
                (i32::from(*status), "bad_request", false)
            }
            OpenRouterError::Refusal => (422, "refusal", false),
            OpenRouterError::LengthCut => (422, "truncated", false),
            OpenRouterError::StreamCut(_) => (502, "stream_cut", true),
            OpenRouterError::Transport(_) => (503, "network", true),
            _ => (500, "provider_error", false),
        };
        self.error_of(request_id, code, kind, &err.to_string(), retriable)
    }
}

fn finish_reason_code(reason: Option<&str>, has_tools: bool) -> i32 {
    if has_tools {
        return cloud_finish_reason::TOOL_CALLS;
    }
    match reason {
        Some("stop") => cloud_finish_reason::STOP,
        Some("length") => cloud_finish_reason::LENGTH,
        Some("tool_calls") => cloud_finish_reason::TOOL_CALLS,
        Some(_) => cloud_finish_reason::STOP,
        None => cloud_finish_reason::NONE,
    }
}

#[async_trait::async_trait]
impl CloudInferenceProvider for OpenRouterCloudProvider {
    fn provider_name(&self) -> &str {
        &self.provider_label
    }

    async fn execute_cloud(
        &self,
        request: &CloudInferenceRequest,
        sink: ChunkSink<'_>,
    ) -> Result<(), CloudInferenceError> {
        let chat_req = self.build_chat_request(request)?;

        if chat_req.stream {
            let mut stream = self
                .client
                .chat_stream(&chat_req)
                .await
                .map_err(|e| self.map_openrouter_err(&request.request_id, e))?;

            let mut seq = 0u32;
            let mut generation_id = String::new();
            let mut model_used = request.model_name.clone();
            let mut last_prompt_tokens = 0u32;
            let mut last_completion_tokens = 0u32;
            let mut cost_microusd = 0u64;
            let mut cost_known = false;
            let mut emitted_final = false;

            while let Some(item) = stream.next().await {
                let chunk = item.map_err(|e| self.map_openrouter_err(&request.request_id, e))?;
                if let Some(id) = chunk.id {
                    generation_id = id;
                }
                if let Some(m) = chunk.model {
                    if !m.is_empty() {
                        model_used = m;
                    }
                }
                if let Some(u) = chunk.usage {
                    last_prompt_tokens = u32::try_from(u.prompt_tokens).unwrap_or(u32::MAX);
                    last_completion_tokens = u32::try_from(u.completion_tokens).unwrap_or(u32::MAX);
                    if let Some(c) = u.cost_microusd {
                        cost_microusd = c;
                        cost_known = true;
                    }
                }
                let is_final = chunk.finish_reason.is_some();
                let fr = finish_reason_code(chunk.finish_reason.as_deref(), false);

                if !chunk.delta.is_empty() || is_final {
                    let msg = CloudInferenceResult {
                        request_id: request.request_id.clone(),
                        seq_num: seq,
                        content: chunk.delta,
                        tool_calls_json: String::new(),
                        is_final,
                        finish_reason: fr,
                        model_used: model_used.clone(),
                        provider_used: self.provider_label.clone(),
                        generation_id: generation_id.clone(),
                        tokens_prompt: last_prompt_tokens,
                        tokens_completion: last_completion_tokens,
                        cost_microusd,
                        cost_known,
                        emitted_at_ns: now_ns(),
                    };
                    seq = seq.saturating_add(1);
                    if is_final {
                        emitted_final = true;
                    }
                    sink(msg).map_err(|e| {
                        self.error_of(&request.request_id, 500, "dds_publish", &e, false)
                    })?;
                }
            }

            if !emitted_final {
                let msg = CloudInferenceResult {
                    request_id: request.request_id.clone(),
                    seq_num: seq,
                    content: String::new(),
                    tool_calls_json: String::new(),
                    is_final: true,
                    finish_reason: cloud_finish_reason::STOP,
                    model_used,
                    provider_used: self.provider_label.clone(),
                    generation_id,
                    tokens_prompt: last_prompt_tokens,
                    tokens_completion: last_completion_tokens,
                    cost_microusd,
                    cost_known,
                    emitted_at_ns: now_ns(),
                };
                sink(msg).map_err(|e| {
                    self.error_of(&request.request_id, 500, "dds_publish", &e, false)
                })?;
            }
            Ok(())
        } else {
            let resp = if request.lenient_truncation {
                self.client.chat_lenient(&chat_req).await
            } else {
                self.client.chat(&chat_req).await
            }
            .map_err(|e| self.map_openrouter_err(&request.request_id, e))?;

            let tool_calls_json = if resp.tool_calls.is_empty() {
                String::new()
            } else {
                serde_json::to_string(&resp.tool_calls).map_err(|e| {
                    self.error_of(
                        &request.request_id,
                        500,
                        "serialize_tool_calls",
                        &e.to_string(),
                        false,
                    )
                })?
            };

            let cost = resp.usage.cost_microusd;
            let tokens_prompt = u32::try_from(resp.usage.prompt_tokens).unwrap_or(u32::MAX);
            let tokens_completion = u32::try_from(resp.usage.completion_tokens).unwrap_or(u32::MAX);
            let cost_microusd = cost.unwrap_or(0);
            let cost_known = cost.is_some();

            let msg = CloudInferenceResult {
                request_id: request.request_id.clone(),
                seq_num: 0,
                content: resp.content,
                tool_calls_json,
                is_final: true,
                finish_reason: finish_reason_code(
                    resp.finish_reason.as_deref(),
                    !resp.tool_calls.is_empty(),
                ),
                model_used: resp.model,
                provider_used: resp.provider.unwrap_or_else(|| self.provider_label.clone()),
                generation_id: resp.id,
                tokens_prompt,
                tokens_completion,
                cost_microusd,
                cost_known,
                emitted_at_ns: now_ns(),
            };
            sink(msg)
                .map_err(|e| self.error_of(&request.request_id, 500, "dds_publish", &e, false))?;
            Ok(())
        }
    }
}

#[async_trait::async_trait]
impl LlmProvider for OpenRouterCloudProvider {
    async fn infer(
        &self,
        request: &LLMInferenceRequest,
    ) -> Result<LLMInferenceResult, GatewayError> {
        let cloud_req = CloudInferenceRequest {
            request_id: request.request_id.clone(),
            task_id: request.task_id.clone(),
            workflow_id: String::new(),
            agent_id: request.agent_id.clone(),
            model_name: request.model_name.clone(),
            messages_json: request.messages_json.clone(),
            tools_json: String::new(),
            tool_choice: String::new(),
            temperature: request.temperature,
            max_tokens: request.max_tokens,
            stream: false,
            lenient_truncation: false,
            security_level: request.security_level,
            provider_constraint: request.provider_constraint.clone(),
            created_at_ns: request.created_at_ns,
        };
        let mut results: Vec<CloudInferenceResult> = Vec::new();
        self.execute_cloud(&cloud_req, &mut |r| {
            results.push(r);
            Ok(())
        })
        .await
        .map_err(|e| match e.error_code {
            429 => GatewayError::RateLimited(e.error_message),
            504 => GatewayError::Timeout(e.error_message),
            503 => GatewayError::ProviderUnavailable(e.error_message),
            _ => GatewayError::InferenceFailed(e.error_message),
        })?;

        let last = results
            .pop()
            .ok_or_else(|| GatewayError::InferenceFailed("resposta vazia do provedor".into()))?;
        Ok(LLMInferenceResult {
            request_id: last.request_id,
            seq_num: last.seq_num,
            content: last.content,
            is_final: last.is_final,
            finish_reason: last.finish_reason,
            model_used: last.model_used,
            tokens_prompt: last.tokens_prompt,
            tokens_completion: last.tokens_completion,
            emitted_at_ns: last.emitted_at_ns,
        })
    }

    fn kind(&self) -> Provider {
        Provider::Cloud
    }
}
