//! WorkflowSpaceV2 — os 4 tópicos do planejador de fronteira (FD-F1).
//!
//! Trait própria (`WorkflowSpaceV2Api`) em vez de estender `WorkflowSpaceApi`:
//! os 5 tópicos da fase 900 e seus implementadores ficam intactos (nenhuma
//! mudança em `workflow_space.rs`). Os tipos vêm de
//! `dds_contract::workflow_v2::dds_llm_workflow_v2` (módulo
//! `dds_llm_workflow_v2`, autocontido — ver ADR-02).
//!
//! Semântica de admissão (espelha o contrato v1, sem degradação silenciosa):
//! - `schema_version` deve ser 1 (erro tipado `InvalidSchemaVersion`);
//! - capacidade por tópico (erro tipado `CapacityFull`, nunca truncar);
//! - mesma chave com identidade diferente é `Conflict` (a primeira amostra
//!   vence; replay idêntico é idempotente e não republica);
//! - escrita valida ANTES de publicar: amostra inválida não circula na malha.

use dds_contract::workflow_v2::dds_llm_workflow_v2::{
    WorkflowApproval, WorkflowPlanMeta, WorkflowRequest, WorkflowResult,
};
use futures_core::Stream;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::broadcast;

/// Versão de schema aceita nos tópicos v2 (validada por contrato, não IDL).
pub const SCHEMA_VERSION_V2: u16 = 1;

/// Limites por tópico (proposta de engenharia, não medição).
#[derive(Debug, Clone, Copy)]
pub struct WorkflowSpaceV2Limits {
    pub max_instances_request: usize,
    pub max_instances_plan_meta: usize,
    pub max_instances_approval: usize,
    pub max_instances_result: usize,
}

impl Default for WorkflowSpaceV2Limits {
    fn default() -> Self {
        Self {
            max_instances_request: 64,
            max_instances_plan_meta: 32,
            max_instances_approval: 64,
            max_instances_result: 32,
        }
    }
}

/// Erros tipados do espaço v2 (causa explícita; nunca descarte silencioso).
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum WorkflowSpaceV2Error {
    #[error("capacidade cheia no tópico {topic}: {have}/{limit} instâncias")]
    CapacityFull {
        topic: &'static str,
        have: usize,
        limit: usize,
    },
    #[error("schema_version inválido no tópico {topic}: esperado {expected}, recebido {got}")]
    InvalidSchemaVersion {
        topic: &'static str,
        expected: u16,
        got: u16,
    },
    #[error("conflito no tópico {topic} chave {key}: mesma chave com identidade diferente")]
    Conflict { topic: &'static str, key: String },
    #[error("DDS error: {0}")]
    Dds(String),
    #[error("write failed: {0}")]
    WriteFailed(String),
}

type SharedStream<T> = Pin<Box<dyn Stream<Item = Arc<T>> + Send>>;

/// Amostra de tópico v2: chave lógica, versão e identidade de conflito.
///
/// Implementado para os tipos gerados (feature `dds`, campos `DdsString`) e
/// para os mocks (sem `dds`, campos `String`) — por isso só usamos `Display`.
trait V2Sample: Clone + Send + Sync + 'static {
    const TOPIC: &'static str;
    fn v2_key(&self) -> String;
    fn v2_schema_version(&self) -> u16;
    fn v2_identity(&self) -> String;
}

impl V2Sample for WorkflowRequest {
    const TOPIC: &'static str = "Workflow.Request";
    fn v2_key(&self) -> String {
        self.request_id.to_string()
    }
    fn v2_schema_version(&self) -> u16 {
        self.schema_version
    }
    fn v2_identity(&self) -> String {
        format!("{}|{}", self.payload_hash, self.created_at_ns)
    }
}

impl V2Sample for WorkflowPlanMeta {
    const TOPIC: &'static str = "Workflow.PlanMeta";
    fn v2_key(&self) -> String {
        format!("{}|{}", self.workflow_id, self.plan_revision)
    }
    fn v2_schema_version(&self) -> u16 {
        self.schema_version
    }
    fn v2_identity(&self) -> String {
        self.plan_hash.to_string()
    }
}

impl V2Sample for WorkflowApproval {
    const TOPIC: &'static str = "Workflow.Approval";
    fn v2_key(&self) -> String {
        format!("{}|{}", self.workflow_id, self.plan_revision)
    }
    fn v2_schema_version(&self) -> u16 {
        self.schema_version
    }
    fn v2_identity(&self) -> String {
        format!(
            "{}|{}|{}",
            self.decision, self.approved_by, self.created_at_ns
        )
    }
}

impl V2Sample for WorkflowResult {
    const TOPIC: &'static str = "Workflow.Result";
    fn v2_key(&self) -> String {
        format!("{}|{}", self.workflow_id, self.plan_revision)
    }
    fn v2_schema_version(&self) -> u16 {
        self.schema_version
    }
    fn v2_identity(&self) -> String {
        format!("{}|{}|{}", self.plan_hash, self.status, self.created_at_ns)
    }
}

/// Cache por tópico com admissão fail-closed e broadcast das amostras aceitas.
struct Store<T: V2Sample> {
    limit: usize,
    items: RwLock<HashMap<String, (Arc<T>, String)>>,
    tx: broadcast::Sender<Arc<T>>,
}

impl<T: V2Sample> Store<T> {
    fn new(limit: usize) -> Self {
        let (tx, _rx) = broadcast::channel(256);
        Self {
            limit,
            items: RwLock::new(HashMap::new()),
            tx,
        }
    }

    fn admit(&self, sample: T) -> Result<Arc<T>, WorkflowSpaceV2Error> {
        let version = sample.v2_schema_version();
        if version != SCHEMA_VERSION_V2 {
            return Err(WorkflowSpaceV2Error::InvalidSchemaVersion {
                topic: T::TOPIC,
                expected: SCHEMA_VERSION_V2,
                got: version,
            });
        }
        let key = sample.v2_key();
        let identity = sample.v2_identity();
        let arc = {
            let mut items = self.items.write();
            if let Some((existing, current)) = items.get(&key) {
                if *current == identity {
                    return Ok(existing.clone()); // replay idempotente
                }
                return Err(WorkflowSpaceV2Error::Conflict {
                    topic: T::TOPIC,
                    key,
                });
            }
            if items.len() >= self.limit {
                return Err(WorkflowSpaceV2Error::CapacityFull {
                    topic: T::TOPIC,
                    have: items.len(),
                    limit: self.limit,
                });
            }
            let arc = Arc::new(sample);
            items.insert(key, (arc.clone(), identity));
            arc
        };
        let _ = self.tx.send(arc.clone());
        Ok(arc)
    }

    fn read(&self, key: &str) -> Option<Arc<T>> {
        self.items.read().get(key).map(|(s, _)| s.clone())
    }

    fn len(&self) -> usize {
        self.items.read().len()
    }

    fn subscribe(&self) -> SharedStream<T> {
        let mut rx = self.tx.subscribe();
        Box::pin(async_stream::stream! {
            loop {
                match rx.recv().await {
                    Ok(sample) => yield sample,
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        })
    }
}

/// Interface dos 4 tópicos do planejador de fronteira.
#[async_trait::async_trait]
pub trait WorkflowSpaceV2Api: Send + Sync {
    async fn write_request(&self, request: WorkflowRequest) -> Result<(), WorkflowSpaceV2Error>;
    async fn read_request(
        &self,
        request_id: &str,
    ) -> Result<Option<Arc<WorkflowRequest>>, WorkflowSpaceV2Error>;
    fn subscribe_requests(&self) -> SharedStream<WorkflowRequest>;

    async fn write_plan_meta(&self, meta: WorkflowPlanMeta) -> Result<(), WorkflowSpaceV2Error>;
    async fn read_plan_meta(
        &self,
        workflow_id: &str,
        plan_revision: u32,
    ) -> Result<Option<Arc<WorkflowPlanMeta>>, WorkflowSpaceV2Error>;
    fn subscribe_plan_metas(&self) -> SharedStream<WorkflowPlanMeta>;

    async fn write_approval(&self, approval: WorkflowApproval) -> Result<(), WorkflowSpaceV2Error>;
    async fn read_approval(
        &self,
        workflow_id: &str,
        plan_revision: u32,
    ) -> Result<Option<Arc<WorkflowApproval>>, WorkflowSpaceV2Error>;
    fn subscribe_approvals(&self) -> SharedStream<WorkflowApproval>;

    async fn write_result(&self, result: WorkflowResult) -> Result<(), WorkflowSpaceV2Error>;
    async fn read_result(
        &self,
        workflow_id: &str,
        plan_revision: u32,
    ) -> Result<Option<Arc<WorkflowResult>>, WorkflowSpaceV2Error>;
    fn subscribe_results(&self) -> SharedStream<WorkflowResult>;

    fn instance_counts(&self) -> HashMap<&'static str, usize>;
}

fn plan_key(workflow_id: &str, plan_revision: u32) -> String {
    format!("{workflow_id}|{plan_revision}")
}

// ============================================================================
// InMemoryWorkflowSpaceV2
// ============================================================================

/// Backend de teste/ablação dos tópicos v2: mesma admissão do caminho DDS.
pub struct InMemoryWorkflowSpaceV2 {
    requests: Store<WorkflowRequest>,
    plan_metas: Store<WorkflowPlanMeta>,
    approvals: Store<WorkflowApproval>,
    results: Store<WorkflowResult>,
}

impl Default for InMemoryWorkflowSpaceV2 {
    fn default() -> Self {
        Self::new(WorkflowSpaceV2Limits::default())
    }
}

impl InMemoryWorkflowSpaceV2 {
    pub fn new(limits: WorkflowSpaceV2Limits) -> Self {
        Self {
            requests: Store::new(limits.max_instances_request),
            plan_metas: Store::new(limits.max_instances_plan_meta),
            approvals: Store::new(limits.max_instances_approval),
            results: Store::new(limits.max_instances_result),
        }
    }
}

#[async_trait::async_trait]
impl WorkflowSpaceV2Api for InMemoryWorkflowSpaceV2 {
    async fn write_request(&self, request: WorkflowRequest) -> Result<(), WorkflowSpaceV2Error> {
        self.requests.admit(request).map(|_| ())
    }
    async fn read_request(
        &self,
        request_id: &str,
    ) -> Result<Option<Arc<WorkflowRequest>>, WorkflowSpaceV2Error> {
        Ok(self.requests.read(request_id))
    }
    fn subscribe_requests(&self) -> SharedStream<WorkflowRequest> {
        self.requests.subscribe()
    }

    async fn write_plan_meta(&self, meta: WorkflowPlanMeta) -> Result<(), WorkflowSpaceV2Error> {
        self.plan_metas.admit(meta).map(|_| ())
    }
    async fn read_plan_meta(
        &self,
        workflow_id: &str,
        plan_revision: u32,
    ) -> Result<Option<Arc<WorkflowPlanMeta>>, WorkflowSpaceV2Error> {
        Ok(self.plan_metas.read(&plan_key(workflow_id, plan_revision)))
    }
    fn subscribe_plan_metas(&self) -> SharedStream<WorkflowPlanMeta> {
        self.plan_metas.subscribe()
    }

    async fn write_approval(&self, approval: WorkflowApproval) -> Result<(), WorkflowSpaceV2Error> {
        self.approvals.admit(approval).map(|_| ())
    }
    async fn read_approval(
        &self,
        workflow_id: &str,
        plan_revision: u32,
    ) -> Result<Option<Arc<WorkflowApproval>>, WorkflowSpaceV2Error> {
        Ok(self.approvals.read(&plan_key(workflow_id, plan_revision)))
    }
    fn subscribe_approvals(&self) -> SharedStream<WorkflowApproval> {
        self.approvals.subscribe()
    }

    async fn write_result(&self, result: WorkflowResult) -> Result<(), WorkflowSpaceV2Error> {
        self.results.admit(result).map(|_| ())
    }
    async fn read_result(
        &self,
        workflow_id: &str,
        plan_revision: u32,
    ) -> Result<Option<Arc<WorkflowResult>>, WorkflowSpaceV2Error> {
        Ok(self.results.read(&plan_key(workflow_id, plan_revision)))
    }
    fn subscribe_results(&self) -> SharedStream<WorkflowResult> {
        self.results.subscribe()
    }

    fn instance_counts(&self) -> HashMap<&'static str, usize> {
        let mut counts = HashMap::new();
        counts.insert("Workflow.Request", self.requests.len());
        counts.insert("Workflow.PlanMeta", self.plan_metas.len());
        counts.insert("Workflow.Approval", self.approvals.len());
        counts.insert("Workflow.Result", self.results.len());
        counts
    }
}

// ============================================================================
// DdsWorkflowSpaceV2 (feature `dds`)
// ============================================================================

#[cfg(feature = "dds")]
pub mod dds_impl {
    //! Backend DDS real dos 4 tópicos v2.
    //!
    //! Entidades com os perfis `qos::profiles::workflow` (mesma família
    //! estrutural dos tópicos da fase 900: Reliable/TransientLocal/KeepLast(1)/
    //! Shared). Escrita valida ANTES de publicar; leitura serve do cache local
    //! com fallback `read()` de um reader dedicado.
    //!
    //! NOTA (ADR-02): os tipos v2 não têm blobs `.c` versionados neste host
    //! (idlc ausente), logo `inject_type_metadata` não injeta metadados
    //! XTypes. Os tópicos v2 são consumidos apenas por pares Rust.

    use super::{
        plan_key, SharedStream, Store, V2Sample, WorkflowSpaceV2Api, WorkflowSpaceV2Error,
        WorkflowSpaceV2Limits,
    };
    use crate::qos;
    use cyclonedds::{DataReader, DataWriter, DomainParticipant, Publisher, Subscriber, Topic};
    use dds_contract::workflow_v2::dds_llm_workflow_v2::{
        WorkflowApproval, WorkflowPlanMeta, WorkflowRequest, WorkflowResult,
    };
    use dds_contract::workflow_v2_topics as t2;
    use futures::StreamExt;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn err(e: cyclonedds::DdsError) -> WorkflowSpaceV2Error {
        WorkflowSpaceV2Error::Dds(e.to_string())
    }

    /// Stream genérica: reader dedicado + `take_aiter`; a amostra passa pela
    /// mesma admissão do cache (rejeitada não é entregue).
    fn topic_stream<T, F>(subscriber: &Subscriber, topic: &Topic<T>, admit: F) -> SharedStream<T>
    where
        T: cyclonedds::DdsType + V2Sample,
        F: Fn(T) -> Result<Arc<T>, WorkflowSpaceV2Error> + Send + 'static,
    {
        let reader = match DataReader::new(subscriber, topic) {
            Ok(r) => r,
            Err(_) => return Box::pin(futures::stream::empty()),
        };
        Box::pin(async_stream::stream! {
            let mut it = Box::pin(reader.take_aiter());
            while let Some(batch) = it.next().await {
                match batch {
                    Ok(samples) => {
                        for s in samples {
                            if let Ok(arc) = admit(s) {
                                yield arc;
                            }
                        }
                    }
                    Err(_) => {
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                }
            }
        })
    }

    pub struct DdsWorkflowSpaceV2 {
        _participant: DomainParticipant,
        subscriber: Subscriber,
        request_topic: Arc<Topic<WorkflowRequest>>,
        request_writer: DataWriter<WorkflowRequest>,
        plan_meta_topic: Arc<Topic<WorkflowPlanMeta>>,
        plan_meta_writer: DataWriter<WorkflowPlanMeta>,
        approval_topic: Arc<Topic<WorkflowApproval>>,
        approval_writer: DataWriter<WorkflowApproval>,
        result_topic: Arc<Topic<WorkflowResult>>,
        result_writer: DataWriter<WorkflowResult>,
        requests: Arc<Store<WorkflowRequest>>,
        plan_metas: Arc<Store<WorkflowPlanMeta>>,
        approvals: Arc<Store<WorkflowApproval>>,
        results: Arc<Store<WorkflowResult>>,
    }

    impl DdsWorkflowSpaceV2 {
        pub fn new(
            domain_id: u32,
            limits: WorkflowSpaceV2Limits,
        ) -> Result<Self, WorkflowSpaceV2Error> {
            let participant = DomainParticipant::new(domain_id).map_err(err)?;
            let publisher = Publisher::new(&participant).map_err(err)?;
            let subscriber = Subscriber::new(&participant).map_err(err)?;

            macro_rules! endpoint {
                ($ty:ty, $const:expr, $profile:expr) => {{
                    let q = $profile.map_err(err)?;
                    let topic =
                        Topic::<$ty>::with_qos(&participant, $const, Some(&q)).map_err(err)?;
                    let writer = DataWriter::with_qos(&publisher, &topic, Some(&q)).map_err(err)?;
                    (Arc::new(topic), writer)
                }};
            }

            let (request_topic, request_writer) = endpoint!(
                WorkflowRequest,
                t2::WORKFLOW_REQUEST,
                qos::profiles::workflow::intent()
            );
            let (plan_meta_topic, plan_meta_writer) = endpoint!(
                WorkflowPlanMeta,
                t2::WORKFLOW_PLAN_META,
                qos::profiles::workflow::plan()
            );
            let (approval_topic, approval_writer) = endpoint!(
                WorkflowApproval,
                t2::WORKFLOW_APPROVAL,
                qos::profiles::workflow::decision()
            );
            let (result_topic, result_writer) = endpoint!(
                WorkflowResult,
                t2::WORKFLOW_RESULT,
                qos::profiles::workflow::state()
            );

            Ok(Self {
                _participant: participant,
                subscriber,
                request_topic,
                request_writer,
                plan_meta_topic,
                plan_meta_writer,
                approval_topic,
                approval_writer,
                result_topic,
                result_writer,
                requests: Arc::new(Store::new(limits.max_instances_request)),
                plan_metas: Arc::new(Store::new(limits.max_instances_plan_meta)),
                approvals: Arc::new(Store::new(limits.max_instances_approval)),
                results: Arc::new(Store::new(limits.max_instances_result)),
            })
        }

        fn read_latest_where<T: cyclonedds::DdsType + Clone>(
            &self,
            topic: &Topic<T>,
            pred: impl Fn(&T) -> bool,
        ) -> Result<Option<T>, WorkflowSpaceV2Error> {
            let reader = DataReader::new(&self.subscriber, topic).map_err(err)?;
            let samples = reader.read().map_err(err)?;
            Ok(samples.iter().rfind(|s| pred(s)).cloned())
        }
    }

    #[async_trait::async_trait]
    impl WorkflowSpaceV2Api for DdsWorkflowSpaceV2 {
        async fn write_request(
            &self,
            request: WorkflowRequest,
        ) -> Result<(), WorkflowSpaceV2Error> {
            self.requests.admit(request.clone())?;
            self.request_writer
                .write(&request)
                .map_err(|e| WorkflowSpaceV2Error::WriteFailed(e.to_string()))
        }

        async fn read_request(
            &self,
            request_id: &str,
        ) -> Result<Option<Arc<WorkflowRequest>>, WorkflowSpaceV2Error> {
            if let Some(hit) = self.requests.read(request_id) {
                return Ok(Some(hit));
            }
            Ok(self
                .read_latest_where(&self.request_topic, |r| {
                    r.request_id.to_string() == request_id
                })?
                .map(Arc::new))
        }

        fn subscribe_requests(&self) -> SharedStream<WorkflowRequest> {
            let store = self.requests.clone();
            topic_stream(&self.subscriber, &self.request_topic, move |s| {
                store.admit(s)
            })
        }

        async fn write_plan_meta(
            &self,
            meta: WorkflowPlanMeta,
        ) -> Result<(), WorkflowSpaceV2Error> {
            self.plan_metas.admit(meta.clone())?;
            self.plan_meta_writer
                .write(&meta)
                .map_err(|e| WorkflowSpaceV2Error::WriteFailed(e.to_string()))
        }

        async fn read_plan_meta(
            &self,
            workflow_id: &str,
            plan_revision: u32,
        ) -> Result<Option<Arc<WorkflowPlanMeta>>, WorkflowSpaceV2Error> {
            let key = plan_key(workflow_id, plan_revision);
            if let Some(hit) = self.plan_metas.read(&key) {
                return Ok(Some(hit));
            }
            Ok(self
                .read_latest_where(&self.plan_meta_topic, |m| {
                    m.workflow_id.to_string() == workflow_id && m.plan_revision == plan_revision
                })?
                .map(Arc::new))
        }

        fn subscribe_plan_metas(&self) -> SharedStream<WorkflowPlanMeta> {
            let store = self.plan_metas.clone();
            topic_stream(&self.subscriber, &self.plan_meta_topic, move |s| {
                store.admit(s)
            })
        }

        async fn write_approval(
            &self,
            approval: WorkflowApproval,
        ) -> Result<(), WorkflowSpaceV2Error> {
            self.approvals.admit(approval.clone())?;
            self.approval_writer
                .write(&approval)
                .map_err(|e| WorkflowSpaceV2Error::WriteFailed(e.to_string()))
        }

        async fn read_approval(
            &self,
            workflow_id: &str,
            plan_revision: u32,
        ) -> Result<Option<Arc<WorkflowApproval>>, WorkflowSpaceV2Error> {
            let key = plan_key(workflow_id, plan_revision);
            if let Some(hit) = self.approvals.read(&key) {
                return Ok(Some(hit));
            }
            Ok(self
                .read_latest_where(&self.approval_topic, |a| {
                    a.workflow_id.to_string() == workflow_id && a.plan_revision == plan_revision
                })?
                .map(Arc::new))
        }

        fn subscribe_approvals(&self) -> SharedStream<WorkflowApproval> {
            let store = self.approvals.clone();
            topic_stream(&self.subscriber, &self.approval_topic, move |s| {
                store.admit(s)
            })
        }

        async fn write_result(&self, result: WorkflowResult) -> Result<(), WorkflowSpaceV2Error> {
            self.results.admit(result.clone())?;
            self.result_writer
                .write(&result)
                .map_err(|e| WorkflowSpaceV2Error::WriteFailed(e.to_string()))
        }

        async fn read_result(
            &self,
            workflow_id: &str,
            plan_revision: u32,
        ) -> Result<Option<Arc<WorkflowResult>>, WorkflowSpaceV2Error> {
            let key = plan_key(workflow_id, plan_revision);
            if let Some(hit) = self.results.read(&key) {
                return Ok(Some(hit));
            }
            Ok(self
                .read_latest_where(&self.result_topic, |r| {
                    r.workflow_id.to_string() == workflow_id && r.plan_revision == plan_revision
                })?
                .map(Arc::new))
        }

        fn subscribe_results(&self) -> SharedStream<WorkflowResult> {
            let store = self.results.clone();
            topic_stream(&self.subscriber, &self.result_topic, move |s| {
                store.admit(s)
            })
        }

        fn instance_counts(&self) -> HashMap<&'static str, usize> {
            let mut counts = HashMap::new();
            counts.insert("Workflow.Request", self.requests.len());
            counts.insert("Workflow.PlanMeta", self.plan_metas.len());
            counts.insert("Workflow.Approval", self.approvals.len());
            counts.insert("Workflow.Result", self.results.len());
            counts
        }
    }
}

// Os testes abaixo constroem os tipos v2 com literais `String`/`Vec` (forma
// do mock). Com a feature `dds` os tipos gerados usam `DdsString`/
// `DdsBoundedSequence` e estes testes não compilam — a cobertura do space v2
// em modo DDS está em `tests/workflow_space_v2_dds.rs` (round trip real
// entre dois participants).
#[cfg(all(test, not(feature = "dds")))]
mod tests {
    use super::*;

    fn request(id: &str, payload_hash: &str) -> WorkflowRequest {
        WorkflowRequest {
            request_id: id.to_string(),
            workflow_id: "wf-1".to_string(),
            client_id: "cli".to_string(),
            schema_version: SCHEMA_VERSION_V2,
            intent: "auditar".to_string(),
            qos_profile: 1,
            mode: 0,
            max_parallelism: 3,
            deadline_ms: 180_000,
            budget_microusd: 500_000,
            output_format: 0,
            approval: 1,
            privacy: 0,
            requested_steps: vec![],
            attachments: vec![],
            policy_revision: 1,
            capability_catalog_revision: 2,
            created_at_ns: 1,
            payload_hash: payload_hash.to_string(),
        }
    }

    fn plan_meta(plan_hash: &str) -> WorkflowPlanMeta {
        WorkflowPlanMeta {
            workflow_id: "wf-1".to_string(),
            plan_revision: 1,
            schema_version: SCHEMA_VERSION_V2,
            request_id: "req-1".to_string(),
            intent_revision: 1,
            effective_decision_id: "dec-1".to_string(),
            final_node_id: "report".to_string(),
            plan_hash: plan_hash.to_string(),
            prompt_hash: "p".to_string(),
            policy_hash: "po".to_string(),
            catalog_hash: "c".to_string(),
            planner_model: "gpt-6-luna".to_string(),
            approval_state: 1,
            workflow_qos_profile: 1,
            max_parallelism: 3,
            nodes: vec![],
            created_at_ns: 2,
        }
    }

    #[tokio::test]
    async fn write_read_and_idempotent_replay() {
        let space = InMemoryWorkflowSpaceV2::default();
        space.write_request(request("req-1", "h1")).await.unwrap();
        let got = space.read_request("req-1").await.unwrap().unwrap();
        assert_eq!(got.payload_hash, "h1");

        // replay idêntico: aceito, sem conflito
        space.write_request(request("req-1", "h1")).await.unwrap();
        assert_eq!(space.instance_counts()["Workflow.Request"], 1);
    }

    #[tokio::test]
    async fn same_key_different_identity_is_conflict() {
        let space = InMemoryWorkflowSpaceV2::default();
        space.write_plan_meta(plan_meta("h1")).await.unwrap();
        let err = space.write_plan_meta(plan_meta("h2")).await.unwrap_err();
        assert!(matches!(err, WorkflowSpaceV2Error::Conflict { .. }));
    }

    #[tokio::test]
    async fn invalid_schema_version_is_typed() {
        let space = InMemoryWorkflowSpaceV2::default();
        let mut bad = request("req-2", "h1");
        bad.schema_version = 7;
        let err = space.write_request(bad).await.unwrap_err();
        assert!(matches!(
            err,
            WorkflowSpaceV2Error::InvalidSchemaVersion {
                expected: 1,
                got: 7,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn capacity_full_never_truncates() {
        let limits = WorkflowSpaceV2Limits {
            max_instances_request: 1,
            ..Default::default()
        };
        let space = InMemoryWorkflowSpaceV2::new(limits);
        space.write_request(request("req-1", "h1")).await.unwrap();
        let err = space
            .write_request(request("req-2", "h2"))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            WorkflowSpaceV2Error::CapacityFull { limit: 1, .. }
        ));
        assert!(space.read_request("req-2").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn approval_and_result_are_keyed_by_plan_revision() {
        let space = InMemoryWorkflowSpaceV2::default();
        space
            .write_approval(WorkflowApproval {
                workflow_id: "wf-1".to_string(),
                plan_revision: 1,
                schema_version: SCHEMA_VERSION_V2,
                approved_by: "op".to_string(),
                decision: 0,
                reason: "ok".to_string(),
                created_at_ns: 3,
            })
            .await
            .unwrap();
        assert!(space.read_approval("wf-1", 1).await.unwrap().is_some());
        assert!(space.read_approval("wf-1", 2).await.unwrap().is_none());
    }
}
