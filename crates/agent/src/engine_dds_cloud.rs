//! Engine DDS-First para o Cloud Inference Plane (`llm-gateway`).
//!
//! Publica `CloudInferenceRequest` (`LLM.CloudRequest`) e consome
//! `CloudInferenceResult` (`LLM.CloudResult`) / `CloudInferenceError`
//! (`LLM.CloudError`) correlacionados por `request_id`.
//!
//! Suporta os dois caminhos do agente sobre o barramento DDS:
//! - streaming SSE (`Engine::infer_stream`)
//! - turnos com function calling (`TurnModel::turn` para `tool_loop.rs`)
//!
//! Sem HTTP/HTTPS no agente: todo o egress externo fica encapsulado no
//! `llm-gateway` com governança distribuída fail-closed e ledger.

use crate::engine::{EngineError, InferRequest, ProviderConstraint};
use crate::tool_loop::{TurnContext, TurnOutput};
use dds_contract::cloud_inference::dds_llm_cloud_v2::{
    CloudInferenceError, CloudInferenceRequest, CloudInferenceResult,
};
use openrouter::{ChatMessage, ToolCall, ToolDefinition};
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Monta uma `CloudInferenceRequest` de streaming a partir de `InferRequest`.
pub fn build_stream_cloud_request(
    agent_id: &str,
    constraint: ProviderConstraint,
    req: &InferRequest,
) -> CloudInferenceRequest {
    CloudInferenceRequest {
        request_id: req.request_id.clone(),
        task_id: req.request_id.clone(),
        workflow_id: String::new(),
        agent_id: agent_id.to_string(),
        model_name: req.model_name.clone(),
        messages_json: req.messages_json.clone(),
        tools_json: String::new(),
        tool_choice: String::new(),
        temperature: req.temperature,
        max_tokens: req.max_tokens,
        stream: req.stream,
        lenient_truncation: false,
        security_level: 0,
        provider_constraint: constraint.as_idl_literal().to_string(),
        created_at_ns: now_ns(),
    }
}

/// Monta uma `CloudInferenceRequest` de turno com ferramentas (`TurnModel`).
pub fn build_turn_cloud_request(
    agent_id: &str,
    constraint: ProviderConstraint,
    ctx: &TurnContext,
    messages: &[ChatMessage],
    tools: &[ToolDefinition],
    turn_index: u32,
) -> Result<CloudInferenceRequest, EngineError> {
    let messages_json = serde_json::to_string(messages)
        .map_err(|e| EngineError::InferenceFailed(format!("serializar messages: {e}")))?;
    let tools_json = if tools.is_empty() {
        String::new()
    } else {
        serde_json::to_string(tools)
            .map_err(|e| EngineError::InferenceFailed(format!("serializar tools: {e}")))?
    };
    let tool_choice = if tools.is_empty() {
        String::new()
    } else {
        "auto".to_string()
    };

    Ok(CloudInferenceRequest {
        request_id: format!("{}#t{turn_index}", ctx.request_id),
        task_id: ctx.request_id.clone(),
        workflow_id: String::new(),
        agent_id: agent_id.to_string(),
        model_name: ctx.model_name.clone(),
        messages_json,
        tools_json,
        tool_choice,
        temperature: ctx.temperature,
        max_tokens: ctx.max_tokens,
        stream: false,
        lenient_truncation: true,
        security_level: 0,
        provider_constraint: constraint.as_idl_literal().to_string(),
        created_at_ns: now_ns(),
    })
}

/// Converte um `CloudInferenceResult` terminal em `TurnOutput` para `tool_loop`.
pub fn parse_turn_cloud_result(res: CloudInferenceResult) -> Result<TurnOutput, EngineError> {
    let tool_calls: Vec<ToolCall> = if res.tool_calls_json.trim().is_empty() {
        Vec::new()
    } else {
        serde_json::from_str(&res.tool_calls_json)
            .map_err(|e| EngineError::InferenceFailed(format!("tool_calls_json invalido: {e}")))?
    };
    Ok(TurnOutput {
        content: res.content,
        tool_calls,
        prompt_tokens: u64::from(res.tokens_prompt),
        completion_tokens: u64::from(res.tokens_completion),
    })
}

/// Mapeia `CloudInferenceError` do barramento em `EngineError` tipado.
pub fn map_cloud_error(err: &CloudInferenceError) -> EngineError {
    match err.error_code {
        504 => EngineError::Timeout(0),
        401 | 403 => EngineError::ModelUnavailable(format!(
            "{} ({}/{}): {}",
            err.provider, err.error_code, err.error_kind, err.error_message
        )),
        _ => EngineError::InferenceFailed(format!(
            "{} ({}/{}): {}",
            err.provider, err.error_code, err.error_kind, err.error_message
        )),
    }
}

#[cfg(feature = "dds")]
mod dds_impl {
    use super::*;
    use crate::engine::{Chunk, Engine};
    use crate::llm_mailbox;
    use crate::tool_loop::TurnModel;
    use async_stream::stream;
    use cyclonedds::{DataReader, DataWriter, DomainParticipant, Publisher, Subscriber, Topic};
    use dashmap::DashMap;
    use dds_contract::cloud_inference_topics;
    use dds_dataspace::dispatch::SharedWaitSet;
    use dds_dataspace::qos::profiles;
    use futures_core::Stream;
    use std::future::Future;
    use std::io::Write;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use tokio::sync::mpsc;

    /// Caixas de entrega por request — bounded, com entrega por `try_send` no
    /// demuxer (P1-2 do review de 2026-12-18; ver `llm_mailbox`).
    type PendingCloudMap =
        Arc<DashMap<String, mpsc::Sender<Result<CloudInferenceResult, EngineError>>>>;

    struct PendingCloudGuard {
        pending: PendingCloudMap,
        req_id: String,
    }

    impl Drop for PendingCloudGuard {
        fn drop(&mut self) {
            self.pending.remove(&self.req_id);
        }
    }

    async fn settle_once() {
        // `OnceCell` assíncrono serializa os primeiros chamadores: com
        // `OnceLock` + `get().is_none()`, as N primeiras requests concorrentes
        // pagavam 250 ms cada (P2 do review de 2026-12-18).
        static SETTLED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
        SETTLED
            .get_or_init(|| async {
                tokio::time::sleep(Duration::from_millis(250)).await;
            })
            .await;
    }

    /// Engine DDS-First que delega toda inferência cloud ao `llm-gateway`.
    ///
    /// Mantém 1 `DataWriter<CloudInferenceRequest>`, 1 `DataReader<CloudInferenceResult>`,
    /// 1 `DataReader<CloudInferenceError>` e 1 `SharedWaitSet` persistentes durante toda
    /// a vida do engine, demultiplexando respostas por `request_id` via `DashMap` (sem
    /// recriar readers/WaitSets nem disparar discovery SEDP a cada turno ou chamada).
    pub struct DdsCloudGatewayEngine {
        request_writer: Arc<DataWriter<CloudInferenceRequest>>,
        pending: PendingCloudMap,
        demux_handles: [tokio::task::JoinHandle<()>; 2],
        #[allow(dead_code)]
        shared_waitset: Arc<SharedWaitSet>,
        #[allow(dead_code)]
        participant: DomainParticipant,
        agent_id: String,
        provider_constraint: ProviderConstraint,
        turn_timeout: Duration,
        telemetry_jsonl: Option<Arc<Mutex<std::fs::File>>>,
    }

    impl Drop for DdsCloudGatewayEngine {
        fn drop(&mut self) {
            for h in &self.demux_handles {
                h.abort();
            }
        }
    }

    impl DdsCloudGatewayEngine {
        pub fn new(
            domain_id: u32,
            agent_id: String,
            provider_constraint: ProviderConstraint,
            turn_timeout: Duration,
        ) -> Result<Self, EngineError> {
            let err = |e: cyclonedds::DdsError| EngineError::DdsError(e.to_string());
            let participant = DomainParticipant::new(domain_id).map_err(err)?;
            Self::from_participant(participant, agent_id, provider_constraint, turn_timeout)
        }

        #[cfg(feature = "security")]
        pub fn new_secure(
            domain_id: u32,
            security: &dds_dataspace::SecurityConfig,
            agent_id: String,
            provider_constraint: ProviderConstraint,
            turn_timeout: Duration,
        ) -> Result<Self, EngineError> {
            let err = |e: cyclonedds::DdsError| EngineError::DdsError(e.to_string());
            let participant = DomainParticipant::with_security(domain_id, security).map_err(err)?;
            Self::from_participant(participant, agent_id, provider_constraint, turn_timeout)
        }

        fn from_participant(
            participant: DomainParticipant,
            agent_id: String,
            provider_constraint: ProviderConstraint,
            turn_timeout: Duration,
        ) -> Result<Self, EngineError> {
            let err = |e: cyclonedds::DdsError| EngineError::DdsError(e.to_string());
            let publisher = Publisher::new(&participant).map_err(err)?;
            let subscriber = Subscriber::new(&participant).map_err(err)?;
            let shared_waitset = SharedWaitSet::new(&participant).map_err(err)?;

            let qos = profiles::llm().map_err(err)?;
            let qos_result = profiles::llm_result().map_err(err)?;

            let req_topic = Topic::<CloudInferenceRequest>::with_qos(
                &participant,
                cloud_inference_topics::CLOUD_REQUEST,
                Some(&qos),
            )
            .map_err(err)?;
            let res_topic = Topic::<CloudInferenceResult>::with_qos(
                &participant,
                cloud_inference_topics::CLOUD_RESULT,
                Some(&qos_result),
            )
            .map_err(err)?;
            let err_topic = Topic::<CloudInferenceError>::with_qos(
                &participant,
                cloud_inference_topics::CLOUD_ERROR,
                Some(&qos),
            )
            .map_err(err)?;
            let request_writer =
                DataWriter::with_qos(&publisher, &req_topic, Some(&qos)).map_err(err)?;
            let res_reader = DataReader::<CloudInferenceResult>::with_qos(
                &subscriber,
                &res_topic,
                Some(&qos_result),
            )
            .map_err(err)?;
            let err_reader =
                DataReader::<CloudInferenceError>::with_qos(&subscriber, &err_topic, Some(&qos))
                    .map_err(err)?;

            let res_reg = shared_waitset.register(&res_reader).map_err(err)?;
            let err_reg = shared_waitset.register(&err_reader).map_err(err)?;

            let pending: PendingCloudMap = Arc::new(DashMap::new());
            let res_pending = Arc::clone(&pending);
            let res_handle = tokio::spawn(async move {
                let mut backoff = llm_mailbox::TakeBackoff::new();
                loop {
                    if res_reg.is_shutdown() {
                        return;
                    }
                    let notified = res_reg.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    loop {
                        match res_reader.take_async().await {
                            Ok(batch) if !batch.is_empty() => {
                                backoff.reset();
                                for r in batch {
                                    llm_mailbox::deliver(&res_pending, Ok(r));
                                }
                            }
                            Ok(_) => break,
                            Err(e) => {
                                // `warn!` + 10 ms fixos giravam a ~100 Hz em
                                // falha persistente; agora o primeiro é
                                // `warn!` e o backoff dobra até 500 ms.
                                if backoff.is_initial() {
                                    tracing::warn!(
                                        error = %e,
                                        "engine_dds_cloud: take_async(CloudResult) falhou; retry com backoff crescente"
                                    );
                                } else {
                                    tracing::debug!(
                                        error = %e,
                                        "engine_dds_cloud: take_async(CloudResult) falhou; retry com backoff crescente"
                                    );
                                }
                                backoff.wait().await;
                                break;
                            }
                        }
                    }
                    if res_reg.is_shutdown() {
                        return;
                    }
                    notified.await;
                }
            });

            let err_pending = Arc::clone(&pending);
            let err_handle = tokio::spawn(async move {
                let mut backoff = llm_mailbox::TakeBackoff::new();
                loop {
                    if err_reg.is_shutdown() {
                        return;
                    }
                    let notified = err_reg.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    loop {
                        match err_reader.take_async().await {
                            Ok(batch) if !batch.is_empty() => {
                                backoff.reset();
                                for e in batch {
                                    llm_mailbox::deliver_error(
                                        &err_pending,
                                        &e.request_id,
                                        map_cloud_error(&e),
                                    );
                                }
                            }
                            Ok(_) => break,
                            Err(e) => {
                                if backoff.is_initial() {
                                    tracing::warn!(
                                        error = %e,
                                        "engine_dds_cloud: take_async(CloudError) falhou; retry com backoff crescente"
                                    );
                                } else {
                                    tracing::debug!(
                                        error = %e,
                                        "engine_dds_cloud: take_async(CloudError) falhou; retry com backoff crescente"
                                    );
                                }
                                backoff.wait().await;
                                break;
                            }
                        }
                    }
                    if err_reg.is_shutdown() {
                        return;
                    }
                    notified.await;
                }
            });

            Ok(Self {
                request_writer: Arc::new(request_writer),
                pending,
                demux_handles: [res_handle, err_handle],
                shared_waitset,
                participant,
                agent_id,
                provider_constraint,
                turn_timeout,
                telemetry_jsonl: None,
            })
        }

        pub fn with_telemetry_jsonl(mut self, path: &std::path::Path) -> std::io::Result<Self> {
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?;
            self.telemetry_jsonl = Some(Arc::new(Mutex::new(file)));
            Ok(self)
        }

        fn record_telemetry(
            telemetry: &Option<Arc<Mutex<std::fs::File>>>,
            res: &CloudInferenceResult,
            total_ms: u64,
        ) {
            let Some(file) = telemetry else { return };
            let Ok(mut f) = file.lock() else { return };
            let line = serde_json::json!({
                "event": "cloud_inference",
                "source": "agent_dds_gateway",
                "ts_unix_ns": now_ns(),
                "request_id": res.request_id,
                "generation_id": res.generation_id,
                "model_resolved": res.model_used,
                "provider_used": res.provider_used,
                "prompt_tokens": res.tokens_prompt,
                "completion_tokens": res.tokens_completion,
                "cost_microusd": res.cost_known.then_some(res.cost_microusd),
                "total_ms": total_ms,
                "finish_reason": res.finish_reason,
            });
            let _ = writeln!(f, "{line}");
        }
    }

    impl Engine for DdsCloudGatewayEngine {
        fn infer_stream(
            &self,
            req: InferRequest,
        ) -> Pin<Box<dyn Stream<Item = Result<Chunk, EngineError>> + Send>> {
            let req_writer = Arc::clone(&self.request_writer);
            let pending = Arc::clone(&self.pending);
            let agent_id = self.agent_id.clone();
            let constraint = self.provider_constraint;
            let telemetry = self.telemetry_jsonl.clone();

            Box::pin(stream! {
                settle_once().await;

                let cloud_req = build_stream_cloud_request(&agent_id, constraint, &req);
                let req_id = cloud_req.request_id.clone();
                let (tx, mut rx) = llm_mailbox::channel();
                pending.insert(req_id.clone(), tx);
                let _guard = PendingCloudGuard {
                    pending: Arc::clone(&pending),
                    req_id,
                };

                let started = Instant::now();
                if let Err(e) = req_writer.write(&cloud_req) {
                    yield Err(EngineError::DdsError(e.to_string()));
                    return;
                }

                let sleep = tokio::time::sleep(Duration::from_millis(req.timeout_ms));
                tokio::pin!(sleep);

                loop {
                    tokio::select! {
                        item = rx.recv() => {
                            match item {
                                Some(Ok(r)) => {
                                    let is_final = r.is_final;
                                    if is_final {
                                        Self::record_telemetry(
                                            &telemetry,
                                            &r,
                                            started.elapsed().as_millis() as u64,
                                        );
                                    }
                                    yield Ok(Chunk {
                                        content: r.content,
                                        seq_num: r.seq_num,
                                        is_final,
                                        tokens_prompt: r.tokens_prompt,
                                        tokens_completion: r.tokens_completion,
                                    });
                                    if is_final { return; }
                                }
                                Some(Err(e)) => {
                                    yield Err(e);
                                    return;
                                }
                                // Canal fechado pelo demuxer (caixa cheia):
                                // antes disto o stream terminava em silêncio,
                                // sem chunk final e sem erro (P1-2).
                                None => {
                                    yield Err(llm_mailbox::closed_error());
                                    return;
                                }
                            }
                        }
                        _ = &mut sleep => {
                            yield Err(EngineError::Timeout(req.timeout_ms));
                            return;
                        }
                    }
                }
            })
        }
    }

    /// Adaptador `TurnModel` sobre `DdsCloudGatewayEngine` (function calling via DDS → `llm-gateway`).
    pub struct DdsCloudTurnModel {
        pub engine: Arc<DdsCloudGatewayEngine>,
    }

    impl TurnModel for DdsCloudTurnModel {
        fn turn<'a>(
            &'a self,
            ctx: &'a TurnContext,
            messages: &'a [ChatMessage],
            tools: &'a [ToolDefinition],
            turn_index: u32,
        ) -> Pin<Box<dyn Future<Output = Result<TurnOutput, EngineError>> + Send + 'a>> {
            let engine = Arc::clone(&self.engine);
            Box::pin(async move {
                settle_once().await;

                let cloud_req = build_turn_cloud_request(
                    &engine.agent_id,
                    engine.provider_constraint,
                    ctx,
                    messages,
                    tools,
                    turn_index,
                )?;
                let req_id = cloud_req.request_id.clone();

                let (tx, mut rx) = llm_mailbox::channel();
                engine.pending.insert(req_id.clone(), tx);
                let _guard = PendingCloudGuard {
                    pending: Arc::clone(&engine.pending),
                    req_id,
                };

                let started = Instant::now();
                engine
                    .request_writer
                    .write(&cloud_req)
                    .map_err(|e| EngineError::DdsError(e.to_string()))?;

                let sleep = tokio::time::sleep(engine.turn_timeout);
                tokio::pin!(sleep);

                loop {
                    tokio::select! {
                        item = rx.recv() => {
                            match item {
                                Some(Ok(r)) => {
                                    if r.is_final {
                                        DdsCloudGatewayEngine::record_telemetry(
                                            &engine.telemetry_jsonl,
                                            &r,
                                            started.elapsed().as_millis() as u64,
                                        );
                                        return parse_turn_cloud_result(r);
                                    }
                                }
                                Some(Err(e)) => return Err(e),
                                // Canal fechado pelo demuxer (caixa cheia):
                                // o erro diz isso, em vez de "stream closed".
                                None => return Err(llm_mailbox::closed_error()),
                            }
                        }
                        _ = &mut sleep => {
                            return Err(EngineError::Timeout(engine.turn_timeout.as_millis() as u64));
                        }
                    }
                }
            })
        }
    }
}

#[cfg(feature = "dds")]
pub use dds_impl::{DdsCloudGatewayEngine, DdsCloudTurnModel};

#[cfg(test)]
mod tests {
    use super::*;
    use openrouter::FunctionDefinition;

    #[test]
    fn turn_request_encodes_tools_and_lenient_truncation() {
        let ctx = TurnContext {
            request_id: "task-9#0".into(),
            model_name: "z-ai/glm-5.3".into(),
            temperature: 0.0,
            max_tokens: 4096,
        };
        let msgs = vec![ChatMessage {
            role: "user".into(),
            content: "audite".into(),
            ..Default::default()
        }];
        let tools = vec![ToolDefinition {
            kind: "function".into(),
            function: FunctionDefinition {
                name: "filesystem_read_file".into(),
                description: "read".into(),
                parameters: serde_json::json!({"type": "object"}),
            },
        }];

        let req = build_turn_cloud_request(
            "camp-a1",
            ProviderConstraint::CloudOnly,
            &ctx,
            &msgs,
            &tools,
            2,
        )
        .expect("build ok");

        assert_eq!(req.request_id, "task-9#0#t2");
        assert_eq!(req.agent_id, "camp-a1");
        assert_eq!(req.provider_constraint, "CLOUD_ONLY");
        assert!(!req.stream);
        assert!(req.lenient_truncation);
        assert_eq!(req.tool_choice, "auto");
        assert!(req.tools_json.contains("filesystem_read_file"));
    }

    #[test]
    fn parse_turn_result_decodes_tool_calls_and_tokens() {
        let res = CloudInferenceResult {
            request_id: "task-9#0#t0".into(),
            seq_num: 0,
            content: String::new(),
            tool_calls_json: r#"[{"id":"c1","type":"function","function":{"name":"database_list_tables","arguments":"{}"}}]"#.into(),
            is_final: true,
            finish_reason: 3,
            model_used: "z-ai/glm-5.3".into(),
            provider_used: "openrouter".into(),
            generation_id: "gen-1".into(),
            tokens_prompt: 42,
            tokens_completion: 15,
            cost_microusd: 0,
            cost_known: false,
            emitted_at_ns: 100,
        };
        let out = parse_turn_cloud_result(res).expect("parse ok");
        assert_eq!(out.tool_calls.len(), 1);
        assert_eq!(out.tool_calls[0].function.name, "database_list_tables");
        assert_eq!(out.prompt_tokens, 42);
        assert_eq!(out.completion_tokens, 15);
    }

    #[test]
    fn map_cloud_error_maps_403_to_model_unavailable_and_504_to_timeout() {
        let denied = CloudInferenceError {
            request_id: "r1".into(),
            error_code: 403,
            error_kind: "no_snapshot".into(),
            error_message: "sem politica".into(),
            provider: "llm-gateway".into(),
            retriable: false,
            emitted_at_ns: 1,
        };
        assert!(matches!(
            map_cloud_error(&denied),
            EngineError::ModelUnavailable(_)
        ));
        let timeout = CloudInferenceError {
            error_code: 504,
            ..denied
        };
        assert!(matches!(map_cloud_error(&timeout), EngineError::Timeout(_)));
    }
}
