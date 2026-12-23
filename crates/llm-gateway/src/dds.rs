//! Runtime DDS do `llm-gateway` (Cloud Inference Plane DDS-First).
//!
//! - Assina `Security.PolicySnapshot` e `Security.PolicyUpdate` (Governance Plane fail-closed);
//! - Assina `LLM.CloudRequest` (CloudInferenceV2) e publica em `LLM.CloudResult` / `LLM.CloudError`;
//! - Publica heartbeat de saúde e disponibilidade em `LLM.ProviderStatus` (`CloudProviderStatus`)
//!   e também no `ServerStatus` canônico (compatibilidade de descoberta).

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use cyclonedds::{DataReader, DataWriter, DomainParticipant, Publisher, Subscriber, Topic};
use dds_contract::cloud_inference::dds_llm_cloud_v2::{
    CloudInferenceError, CloudInferenceRequest, CloudInferenceResult, CloudProviderStatus,
};
use dds_contract::generated::dds_llm_orchestrator::{
    ExecutionTraceEvent, SecurityPolicySnapshot, SecurityPolicyUpdate,
};
use dds_contract::generated::orchestrator::ServerStatus;
use dds_contract::{cloud_inference_topics, topics};
use dds_dataspace::dispatch::SharedWaitSet;
use dds_dataspace::qos::profiles;

use crate::cloud_service::CloudGatewayService;

/// Serviço DDS completo do `llm-gateway`.
pub struct LlmGatewayDds {
    service: Arc<CloudGatewayService>,
    req_reader: DataReader<CloudInferenceRequest>,
    res_writer: Arc<DataWriter<CloudInferenceResult>>,
    err_writer: Arc<DataWriter<CloudInferenceError>>,
    status_writer: Arc<DataWriter<CloudProviderStatus>>,
    legacy_status_writer: Arc<DataWriter<ServerStatus>>,
    trace_writer: Arc<DataWriter<ExecutionTraceEvent>>,
    policy_snap_reader: DataReader<SecurityPolicySnapshot>,
    policy_upd_reader: DataReader<SecurityPolicyUpdate>,
    #[allow(dead_code)]
    participant: DomainParticipant,
}

impl LlmGatewayDds {
    pub fn new(domain_id: u32, service: Arc<CloudGatewayService>) -> Result<Self> {
        let participant =
            DomainParticipant::new(domain_id).context("criar DomainParticipant llm-gateway")?;
        Self::from_participant(participant, service)
    }

    #[cfg(feature = "security")]
    pub fn new_secure(
        domain_id: u32,
        security: &dds_dataspace::SecurityConfig,
        service: Arc<CloudGatewayService>,
    ) -> Result<Self> {
        let participant = dds_dataspace::create_secure_participant(domain_id, security)
            .context("criar DomainParticipant seguro llm-gateway")?;
        Self::from_participant(participant, service)
    }

    fn from_participant(
        participant: DomainParticipant,
        service: Arc<CloudGatewayService>,
    ) -> Result<Self> {
        let publisher = Publisher::new(&participant).context("Publisher llm-gateway")?;
        let subscriber = Subscriber::new(&participant).context("Subscriber llm-gateway")?;

        let qos_llm = profiles::cloud_request().context("qos cloud_request")?;
        let qos_result = profiles::llm_result().context("qos llm_result")?;
        let qos_status = profiles::server_status().context("qos status")?;
        let qos_policy_snap = profiles::security_snapshot().context("qos security_snapshot")?;
        let qos_policy_upd = profiles::security_update().context("qos security_update")?;
        let qos_trace = profiles::execution_trace().context("qos execution_trace")?;

        let req_topic = Topic::<CloudInferenceRequest>::with_qos(
            &participant,
            cloud_inference_topics::CLOUD_REQUEST,
            Some(&qos_llm),
        )?;
        let res_topic = Topic::<CloudInferenceResult>::with_qos(
            &participant,
            cloud_inference_topics::CLOUD_RESULT,
            Some(&qos_result),
        )?;
        let err_topic = Topic::<CloudInferenceError>::with_qos(
            &participant,
            cloud_inference_topics::CLOUD_ERROR,
            Some(&qos_llm),
        )?;
        let status_topic = Topic::<CloudProviderStatus>::with_qos(
            &participant,
            cloud_inference_topics::CLOUD_PROVIDER_STATUS,
            Some(&qos_status),
        )?;
        let legacy_status_topic = Topic::<ServerStatus>::with_qos(
            &participant,
            topics::SERVER_STATUS,
            Some(&qos_status),
        )?;
        let snap_topic = Topic::<SecurityPolicySnapshot>::with_qos(
            &participant,
            topics::SECURITY_POLICY_SNAPSHOT,
            Some(&qos_policy_snap),
        )?;
        let upd_topic = Topic::<SecurityPolicyUpdate>::with_qos(
            &participant,
            topics::SECURITY_POLICY_UPDATE,
            Some(&qos_policy_upd),
        )?;
        let trace_topic = Topic::<ExecutionTraceEvent>::with_qos(
            &participant,
            topics::EXECUTION_TRACE,
            Some(&qos_trace),
        )?;

        let req_reader =
            DataReader::with_qos(&subscriber, &req_topic, Some(&qos_llm)).context("req_reader")?;
        let res_writer = DataWriter::with_qos(&publisher, &res_topic, Some(&qos_result))
            .context("res_writer")?;
        let err_writer =
            DataWriter::with_qos(&publisher, &err_topic, Some(&qos_llm)).context("err_writer")?;
        let status_writer = DataWriter::with_qos(&publisher, &status_topic, Some(&qos_status))
            .context("status_writer")?;
        let legacy_status_writer =
            DataWriter::with_qos(&publisher, &legacy_status_topic, Some(&qos_status))
                .context("legacy_status_writer")?;
        let trace_writer = DataWriter::with_qos(&publisher, &trace_topic, Some(&qos_trace))
            .context("trace_writer")?;
        let policy_snap_reader =
            DataReader::with_qos(&subscriber, &snap_topic, Some(&qos_policy_snap))
                .context("policy_snap_reader")?;
        let policy_upd_reader =
            DataReader::with_qos(&subscriber, &upd_topic, Some(&qos_policy_upd))
                .context("policy_upd_reader")?;

        Ok(Self {
            participant,
            service,
            req_reader,
            res_writer: Arc::new(res_writer),
            err_writer: Arc::new(err_writer),
            status_writer: Arc::new(status_writer),
            legacy_status_writer: Arc::new(legacy_status_writer),
            trace_writer: Arc::new(trace_writer),
            policy_snap_reader,
            policy_upd_reader,
        })
    }

    /// Executa o loop principal do gateway até sinal de encerramento (Ctrl-C).
    ///
    /// Multiplexa os 3 readers (`LLM.CloudRequest`, `Security.PolicySnapshot`,
    /// `Security.PolicyUpdate`) em um único [`SharedWaitSet`] event-driven
    /// (sem polling de 200 ms e usando 1 única thread de blocking-pool em vez de 3).
    pub async fn run(self, heartbeat_interval: Duration) -> Result<()> {
        let shared_waitset =
            SharedWaitSet::new(&self.participant).context("SharedWaitSet llm-gateway")?;
        let req_reg = shared_waitset
            .register(&self.req_reader)
            .context("registrar req_reader no SharedWaitSet")?;
        let snap_reg = shared_waitset
            .register(&self.policy_snap_reader)
            .context("registrar policy_snap_reader no SharedWaitSet")?;
        let upd_reg = shared_waitset
            .register(&self.policy_upd_reader)
            .context("registrar policy_upd_reader no SharedWaitSet")?;
        let mut hb_tick = tokio::time::interval(heartbeat_interval);

        tracing::info!(
            "llm-gateway DDS ativo (SharedWaitSet) — aguardando Security.PolicySnapshot e LLM.CloudRequest"
        );

        loop {
            // Registra interesse ANTES de drenar (sem janela de wakeup perdido).
            let snap_notified = snap_reg.notified();
            let upd_notified = upd_reg.notified();
            let req_notified = req_reg.notified();
            tokio::pin!(snap_notified);
            tokio::pin!(upd_notified);
            tokio::pin!(req_notified);
            snap_notified.as_mut().enable();
            upd_notified.as_mut().enable();
            req_notified.as_mut().enable();

            // 1. Drena snapshots e updates de política ANTES de novas requisições.
            loop {
                match self.policy_snap_reader.take_async().await {
                    Ok(samples) if !samples.is_empty() => {
                        for snap in samples {
                            match self.service.policy().ingest_snapshot(&snap) {
                                Ok(()) => tracing::info!(
                                    policy_id = %snap.policy_id,
                                    version = snap.version,
                                    "llm-gateway ingeriu Security.PolicySnapshot"
                                ),
                                Err(e) => tracing::warn!(
                                    policy_id = %snap.policy_id,
                                    error = %e,
                                    "llm-gateway rejeitou Security.PolicySnapshot"
                                ),
                            }
                        }
                    }
                    Ok(_) => break,
                    Err(e) => {
                        tracing::warn!(error = %e, "llm-gateway: take_async(PolicySnapshot) falhou");
                        break;
                    }
                }
            }

            loop {
                match self.policy_upd_reader.take_async().await {
                    Ok(samples) if !samples.is_empty() => {
                        for upd in samples {
                            match self.service.policy().ingest_update(&upd) {
                                Ok(()) => tracing::info!(
                                    policy_id = %upd.policy_id,
                                    new_version = upd.new_version,
                                    "llm-gateway aplicou Security.PolicyUpdate"
                                ),
                                Err(e) => tracing::warn!(
                                    policy_id = %upd.policy_id,
                                    error = %e,
                                    "llm-gateway rejeitou Security.PolicyUpdate"
                                ),
                            }
                        }
                    }
                    Ok(_) => break,
                    Err(e) => {
                        tracing::warn!(error = %e, "llm-gateway: take_async(PolicyUpdate) falhou");
                        break;
                    }
                }
            }

            // 2. Drena requisições de inferência cloud.
            loop {
                match self.req_reader.take_async().await {
                    Ok(samples) if !samples.is_empty() => {
                        for req in samples {
                            let svc = Arc::clone(&self.service);
                            let res_writer = Arc::clone(&self.res_writer);
                            let err_writer = Arc::clone(&self.err_writer);
                            let trace_writer = Arc::clone(&self.trace_writer);
                            tokio::spawn(async move {
                                let req_id = req.request_id.clone();
                                let trace_id = if !req.workflow_id.is_empty() {
                                    req.workflow_id.clone()
                                } else if !req.task_id.is_empty() {
                                    req.task_id.clone()
                                } else {
                                    req.request_id.clone()
                                };
                                let gateway_id = svc.status().gateway_id;
                                let _ = trace_writer.write(&ExecutionTraceEvent {
                                    trace_id: trace_id.clone(),
                                    seq_num: 1,
                                    event_type: 62, // LLM_GATEWAY_DISPATCHED
                                    task_id: req.task_id.clone(),
                                    request_id: req_id.clone(),
                                    agent_id: req.agent_id.clone(),
                                    component_id: gateway_id.clone(),
                                    component_type: 2, // LLM_GATEWAY
                                    payload_json: serde_json::json!({
                                        "model": req.model_name,
                                        "stream": req.stream,
                                        "has_tools": !req.tools_json.trim().is_empty(),
                                    })
                                    .to_string(),
                                    timestamp_ns: crate::providers::now_ns(),
                                });

                                let mut final_summary: Option<serde_json::Value> = None;
                                let outcome = svc
                                    .handle_request(&req, &mut |chunk| {
                                        if chunk.is_final {
                                            final_summary = Some(serde_json::json!({
                                                "generation_id": chunk.generation_id,
                                                "model_used": chunk.model_used,
                                                "provider_used": chunk.provider_used,
                                                "tokens_prompt": chunk.tokens_prompt,
                                                "tokens_completion": chunk.tokens_completion,
                                                "cost_microusd": chunk.cost_known.then_some(chunk.cost_microusd),
                                                "finish_reason": chunk.finish_reason,
                                            }));
                                        }
                                        res_writer.write(&chunk).map_err(|e| e.to_string())
                                    })
                                    .await;
                                match outcome {
                                    Ok(()) => {
                                        let _ = trace_writer.write(&ExecutionTraceEvent {
                                            trace_id,
                                            seq_num: 2,
                                            event_type: 63, // LLM_GATEWAY_COMPLETED
                                            task_id: req.task_id.clone(),
                                            request_id: req_id,
                                            agent_id: req.agent_id.clone(),
                                            component_id: gateway_id,
                                            component_type: 2,
                                            payload_json: final_summary
                                                .unwrap_or_else(|| serde_json::json!({}))
                                                .to_string(),
                                            timestamp_ns: crate::providers::now_ns(),
                                        });
                                    }
                                    Err(err) => {
                                        tracing::warn!(
                                            request_id = %req_id,
                                            code = err.error_code,
                                            kind = %err.error_kind,
                                            "llm-gateway retornando CloudInferenceError"
                                        );
                                        let _ = trace_writer.write(&ExecutionTraceEvent {
                                            trace_id,
                                            seq_num: 2,
                                            event_type: if err.error_code == 403 { 30 } else { 64 },
                                            task_id: req.task_id.clone(),
                                            request_id: req_id.clone(),
                                            agent_id: req.agent_id.clone(),
                                            component_id: gateway_id,
                                            component_type: 2,
                                            payload_json: serde_json::json!({
                                                "error_code": err.error_code,
                                                "error_kind": err.error_kind,
                                                "provider": err.provider,
                                            })
                                            .to_string(),
                                            timestamp_ns: crate::providers::now_ns(),
                                        });
                                        if let Err(we) = err_writer.write(&err) {
                                            tracing::error!(
                                                request_id = %req_id,
                                                error = %we,
                                                "falha ao publicar CloudInferenceError"
                                            );
                                        }
                                    }
                                }
                            });
                        }
                    }
                    Ok(_) => break,
                    Err(e) => {
                        tracing::warn!(error = %e, "llm-gateway: take_async(CloudRequest) falhou");
                        break;
                    }
                }
            }

            // 3. Aguarda próximo evento DDS, tick de heartbeat ou Ctrl-C.
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    tracing::info!("llm-gateway encerrando por Ctrl-C");
                    break;
                }
                _ = hb_tick.tick() => {
                    let st = self.service.status();
                    let legacy = ServerStatus {
                        server_id: st.gateway_id.clone(),
                        slots_idle: st.slots_idle,
                        slots_processing: st.slots_processing,
                        model_loaded: format!("cloud:{}", st.provider),
                        ready: st.ready,
                    };
                    if let Err(e) = self.status_writer.write(&st) {
                        tracing::warn!(error = %e, "falha ao publicar LLM.ProviderStatus");
                    }
                    if let Err(e) = self.legacy_status_writer.write(&legacy) {
                        tracing::warn!(error = %e, "falha ao publicar ServerStatus");
                    }
                }
                _ = &mut snap_notified => {}
                _ = &mut upd_notified => {}
                _ = &mut req_notified => {}
            }
        }
        drop(req_reg);
        drop(snap_reg);
        drop(upd_reg);
        drop(shared_waitset);
        Ok(())
    }
}
