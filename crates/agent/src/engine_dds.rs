//! DdsEngine — ponte com o llama-server C++ via tópicos `LLM.*` (REQ-204, T-205).
//!
//! Publica `LLMInferenceRequest` e consome `LLMInferenceResult`/`LLMInferenceError`
//! correlacionados por `request_id` usando 1 `DataReader<Result>`, 1 `DataReader<Error>`
//! e 1 `SharedWaitSet` persistentes + demuxer `DashMap` (sem criar readers/WaitSets
//! ou disparar discovery SEDP a cada chamada).

use crate::engine::{Chunk, Engine, EngineError, InferRequest, ProviderConstraint};
use crate::llm_mailbox;
use async_stream::stream;
use cyclonedds::{DataReader, DataWriter, DomainParticipant, Publisher, Subscriber, Topic};
use dashmap::DashMap;
use dds_contract::generated::orchestrator::{
    LLMInferenceError, LLMInferenceRequest, LLMInferenceResult,
};
use dds_contract::topics;
use dds_dataspace::dispatch::SharedWaitSet;
use dds_dataspace::qos::profiles;
use futures_core::Stream;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}

/// Caixas de entrega por request — bounded, com entrega por `try_send` no
/// demuxer (P1-2 do review de 2026-12-18; ver `llm_mailbox`).
type PendingLlmMap = Arc<DashMap<String, mpsc::Sender<Result<LLMInferenceResult, EngineError>>>>;

struct PendingLlmGuard {
    pending: PendingLlmMap,
    req_id: String,
}

impl Drop for PendingLlmGuard {
    fn drop(&mut self) {
        self.pending.remove(&self.req_id);
    }
}

/// Engine DDS real: llama-server (ou gateway compatível com `orchestrator::LLM*`).
/// Writer e readers são persistentes durante toda a vida do engine, multiplexados
/// por `request_id` via `SharedWaitSet` único.
pub struct DdsEngine {
    request_writer: Arc<DataWriter<LLMInferenceRequest>>,
    pending: PendingLlmMap,
    demux_handles: [tokio::task::JoinHandle<()>; 2],
    #[allow(dead_code)]
    shared_waitset: Arc<SharedWaitSet>,
    #[allow(dead_code)]
    participant: DomainParticipant,
    agent_id: String,
    provider_constraint: ProviderConstraint,
}

impl Drop for DdsEngine {
    fn drop(&mut self) {
        for h in &self.demux_handles {
            h.abort();
        }
    }
}

impl DdsEngine {
    pub fn new(domain_id: u32, agent_id: String) -> Result<Self, EngineError> {
        Self::new_with_constraint(domain_id, agent_id, ProviderConstraint::default())
    }

    pub fn new_with_constraint(
        domain_id: u32,
        agent_id: String,
        provider_constraint: ProviderConstraint,
    ) -> Result<Self, EngineError> {
        let err = |e: cyclonedds::DdsError| EngineError::DdsError(e.to_string());
        let participant = DomainParticipant::new(domain_id).map_err(err)?;
        let publisher = Publisher::new(&participant).map_err(err)?;
        let subscriber = Subscriber::new(&participant).map_err(err)?;
        let shared_waitset = SharedWaitSet::new(&participant).map_err(err)?;

        let qos = profiles::llm().map_err(err)?;
        // DDS-QOS-004 / Gate C2: o reader de Result usa o perfil profundo
        // (KeepLast 256) — com o perfil genérico (10) o RHC sobrescrevia
        // chunks antes do take drenar (perda medida: 108/128).
        let qos_result = profiles::llm_result().map_err(err)?;
        let req_topic =
            Topic::<LLMInferenceRequest>::with_qos(&participant, topics::LLM_REQUEST, Some(&qos))
                .map_err(err)?;
        let res_topic = Topic::<LLMInferenceResult>::with_qos(
            &participant,
            topics::LLM_RESULT,
            Some(&qos_result),
        )
        .map_err(err)?;
        let err_topic =
            Topic::<LLMInferenceError>::with_qos(&participant, topics::LLM_ERROR, Some(&qos))
                .map_err(err)?;
        let request_writer =
            DataWriter::with_qos(&publisher, &req_topic, Some(&qos)).map_err(err)?;
        let res_reader =
            DataReader::<LLMInferenceResult>::with_qos(&subscriber, &res_topic, Some(&qos_result))
                .map_err(err)?;
        let err_reader =
            DataReader::<LLMInferenceError>::with_qos(&subscriber, &err_topic, Some(&qos))
                .map_err(err)?;

        let res_reg = shared_waitset.register(&res_reader).map_err(err)?;
        let err_reg = shared_waitset.register(&err_reader).map_err(err)?;

        let pending: PendingLlmMap = Arc::new(DashMap::new());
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
                            // `warn!` + 10 ms fixos giravam a ~100 Hz em falha
                            // persistente; agora o primeiro é `warn!` e o
                            // backoff dobra até 500 ms.
                            if backoff.is_initial() {
                                tracing::warn!(
                                    error = %e,
                                    "engine_dds: take_async(LLMResult) falhou; retry com backoff crescente"
                                );
                            } else {
                                tracing::debug!(
                                    error = %e,
                                    "engine_dds: take_async(LLMResult) falhou; retry com backoff crescente"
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
                                let err = EngineError::InferenceFailed(format!(
                                    "{}: {}",
                                    e.error_code, e.error_message
                                ));
                                llm_mailbox::deliver_error(&err_pending, &e.request_id, err);
                            }
                        }
                        Ok(_) => break,
                        Err(e) => {
                            if backoff.is_initial() {
                                tracing::warn!(
                                    error = %e,
                                    "engine_dds: take_async(LLMError) falhou; retry com backoff crescente"
                                );
                            } else {
                                tracing::debug!(
                                    error = %e,
                                    "engine_dds: take_async(LLMError) falhou; retry com backoff crescente"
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
            participant,
            shared_waitset,
            request_writer: Arc::new(request_writer),
            pending,
            demux_handles: [res_handle, err_handle],
            agent_id,
            provider_constraint,
        })
    }

    pub const fn provider_constraint(&self) -> ProviderConstraint {
        self.provider_constraint
    }
}

impl Engine for DdsEngine {
    fn infer_stream(
        &self,
        req: InferRequest,
    ) -> Pin<Box<dyn Stream<Item = Result<Chunk, EngineError>> + Send>> {
        let req_writer = Arc::clone(&self.request_writer);
        let pending = Arc::clone(&self.pending);
        let agent_id = self.agent_id.clone();
        let provider_constraint = self.provider_constraint;

        Box::pin(stream! {
            // T-820-09: settle curto anti-corrida de discovery — UMA vez por
            // processo. `OnceCell` assíncrono serializa os primeiros chamadores:
            // com `OnceLock` + `get().is_none()`, as N primeiras requests
            // concorrentes pagavam 250 ms cada — e isso entra no TTFC medido.
            static SETTLED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
            SETTLED
                .get_or_init(|| async {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                })
                .await;

            let req_id = req.request_id.clone();
            let (tx, mut rx) = llm_mailbox::channel();
            pending.insert(req_id.clone(), tx);
            let _guard = PendingLlmGuard {
                pending: Arc::clone(&pending),
                req_id: req_id.clone(),
            };

            let llm_req = LLMInferenceRequest {
                request_id: req_id.clone(),
                task_id: req_id,
                agent_id,
                model_name: req.model_name.clone(),
                messages_json: req.messages_json.clone(),
                temperature: req.temperature,
                max_tokens: req.max_tokens,
                stream: true,
                security_level: 0,
                provider_constraint: provider_constraint.as_idl_literal().into(),
                created_at_ns: now_ns(),
            };

            if let Err(e) = req_writer.write(&llm_req) {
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
                                yield Ok(Chunk {
                                    content: r.content,
                                    seq_num: r.seq_num,
                                    is_final,
                                    tokens_prompt: r.tokens_prompt,
                                    tokens_completion: r.tokens_completion,
                                });
                                if is_final {
                                    return;
                                }
                            }
                            Some(Err(e)) => {
                                yield Err(e);
                                return;
                            }
                            // Canal fechado pelo demuxer (caixa cheia): antes
                            // disto o stream terminava em silêncio, sem chunk
                            // final e sem erro (P1-2).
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
