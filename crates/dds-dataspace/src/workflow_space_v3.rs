//! WorkflowSpaceV3 — overlay de tier/modelo (W4): 2 tópicos novos.
//!
//! `Workflow.TierDirective` (tier do usuário por request, IMUTÁVEL para o
//! modelo) e `Workflow.NodeTiers` (tier/modelo por nó do plano congelado).
//! Nenhum tópico v1/v2 é alterado; os tipos vêm de
//! `dds_contract::workflow_v3::dds_llm_workflow_v3`.
//!
//! Mesma semântica de admissão do v2: `schema_version` validado, capacidade
//! por tópico, conflito por chave e escrita validada ANTES de publicar.

use dds_contract::workflow_v3::dds_llm_workflow_v3::{TierDirective, WorkflowNodeTiers};
use futures_core::Stream;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::broadcast;

/// Versão de schema aceita nos tópicos v3.
pub const SCHEMA_VERSION_V3: u16 = 1;

/// Limites por tópico (proposta de engenharia, não medição).
#[derive(Debug, Clone, Copy)]
pub struct WorkflowSpaceV3Limits {
    pub max_instances_tier_directive: usize,
    pub max_instances_node_tiers: usize,
}

impl Default for WorkflowSpaceV3Limits {
    fn default() -> Self {
        Self {
            max_instances_tier_directive: 64,
            max_instances_node_tiers: 32,
        }
    }
}

/// Erros tipados do espaço v3 (causa explícita; nunca descarte silencioso).
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum WorkflowSpaceV3Error {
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

/// Amostra v3: chave lógica, versão e identidade de conflito (só `Display`,
/// para funcionar com tipos gerados e com o mock).
trait V3Sample: Clone + Send + Sync + 'static {
    const TOPIC: &'static str;
    fn v3_key(&self) -> String;
    fn v3_schema_version(&self) -> u16;
    fn v3_identity(&self) -> String;
}

impl V3Sample for TierDirective {
    const TOPIC: &'static str = "Workflow.TierDirective";
    fn v3_key(&self) -> String {
        self.request_id.to_string()
    }
    /// O `TierDirective` não tem campo de versão: a chave é a própria
    /// request e a identidade é (tier, created_at_ns).
    fn v3_schema_version(&self) -> u16 {
        SCHEMA_VERSION_V3
    }
    fn v3_identity(&self) -> String {
        format!("{}|{}", self.tier, self.created_at_ns)
    }
}

impl V3Sample for WorkflowNodeTiers {
    const TOPIC: &'static str = "Workflow.NodeTiers";
    fn v3_key(&self) -> String {
        format!("{}|{}", self.workflow_id, self.plan_revision)
    }
    fn v3_schema_version(&self) -> u16 {
        self.schema_version
    }
    fn v3_identity(&self) -> String {
        format!("{}|{}", self.plan_hash, self.created_at_ns)
    }
}

/// Cache por tópico com admissão fail-closed e broadcast das amostras aceitas.
struct Store<T: V3Sample> {
    limit: usize,
    items: RwLock<HashMap<String, (Arc<T>, String)>>,
    tx: broadcast::Sender<Arc<T>>,
}

impl<T: V3Sample> Store<T> {
    fn new(limit: usize) -> Self {
        let (tx, _rx) = broadcast::channel(256);
        Self {
            limit,
            items: RwLock::new(HashMap::new()),
            tx,
        }
    }

    fn admit(&self, sample: T) -> Result<Arc<T>, WorkflowSpaceV3Error> {
        let version = sample.v3_schema_version();
        if version != SCHEMA_VERSION_V3 {
            return Err(WorkflowSpaceV3Error::InvalidSchemaVersion {
                topic: T::TOPIC,
                expected: SCHEMA_VERSION_V3,
                got: version,
            });
        }
        let key = sample.v3_key();
        let identity = sample.v3_identity();
        {
            let mut items = self.items.write();
            if let Some((existing, existing_identity)) = items.get(&key) {
                if *existing_identity == identity {
                    return Ok(existing.clone()); // replay idempotente
                }
                return Err(WorkflowSpaceV3Error::Conflict {
                    topic: T::TOPIC,
                    key,
                });
            }
            if items.len() >= self.limit {
                return Err(WorkflowSpaceV3Error::CapacityFull {
                    topic: T::TOPIC,
                    have: items.len(),
                    limit: self.limit,
                });
            }
            let arc = Arc::new(sample);
            items.insert(key, (arc.clone(), identity));
            let _ = self.tx.send(arc.clone());
            Ok(arc)
        }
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

fn tiers_key(workflow_id: &str, plan_revision: u32) -> String {
    format!("{workflow_id}|{plan_revision}")
}

/// Interface dos 2 tópicos do overlay de tier/modelo.
#[async_trait::async_trait]
pub trait WorkflowSpaceV3Api: Send + Sync {
    async fn write_tier_directive(
        &self,
        directive: TierDirective,
    ) -> Result<(), WorkflowSpaceV3Error>;
    async fn read_tier_directive(
        &self,
        request_id: &str,
    ) -> Result<Option<Arc<TierDirective>>, WorkflowSpaceV3Error>;
    fn subscribe_tier_directives(&self) -> SharedStream<TierDirective>;

    async fn write_node_tiers(&self, tiers: WorkflowNodeTiers) -> Result<(), WorkflowSpaceV3Error>;
    async fn read_node_tiers(
        &self,
        workflow_id: &str,
        plan_revision: u32,
    ) -> Result<Option<Arc<WorkflowNodeTiers>>, WorkflowSpaceV3Error>;
    fn subscribe_node_tiers(&self) -> SharedStream<WorkflowNodeTiers>;

    fn instance_counts(&self) -> HashMap<&'static str, usize>;
}

/// Backend in-memory (testes offline e ablação).
pub struct InMemoryWorkflowSpaceV3 {
    directives: Store<TierDirective>,
    node_tiers: Store<WorkflowNodeTiers>,
}

impl InMemoryWorkflowSpaceV3 {
    pub fn new(limits: WorkflowSpaceV3Limits) -> Self {
        Self {
            directives: Store::new(limits.max_instances_tier_directive),
            node_tiers: Store::new(limits.max_instances_node_tiers),
        }
    }
}

impl Default for InMemoryWorkflowSpaceV3 {
    fn default() -> Self {
        Self::new(WorkflowSpaceV3Limits::default())
    }
}

#[async_trait::async_trait]
impl WorkflowSpaceV3Api for InMemoryWorkflowSpaceV3 {
    async fn write_tier_directive(
        &self,
        directive: TierDirective,
    ) -> Result<(), WorkflowSpaceV3Error> {
        self.directives.admit(directive).map(|_| ())
    }

    async fn read_tier_directive(
        &self,
        request_id: &str,
    ) -> Result<Option<Arc<TierDirective>>, WorkflowSpaceV3Error> {
        Ok(self.directives.read(request_id))
    }

    fn subscribe_tier_directives(&self) -> SharedStream<TierDirective> {
        self.directives.subscribe()
    }

    async fn write_node_tiers(&self, tiers: WorkflowNodeTiers) -> Result<(), WorkflowSpaceV3Error> {
        self.node_tiers.admit(tiers).map(|_| ())
    }

    async fn read_node_tiers(
        &self,
        workflow_id: &str,
        plan_revision: u32,
    ) -> Result<Option<Arc<WorkflowNodeTiers>>, WorkflowSpaceV3Error> {
        Ok(self.node_tiers.read(&tiers_key(workflow_id, plan_revision)))
    }

    fn subscribe_node_tiers(&self) -> SharedStream<WorkflowNodeTiers> {
        self.node_tiers.subscribe()
    }

    fn instance_counts(&self) -> HashMap<&'static str, usize> {
        let mut counts = HashMap::new();
        counts.insert("Workflow.TierDirective", self.directives.len());
        counts.insert("Workflow.NodeTiers", self.node_tiers.len());
        counts
    }
}

#[cfg(feature = "dds")]
pub mod dds_impl {
    //! Backend DDS real dos 2 tópicos do overlay de tier/modelo.

    use super::*;
    use cyclonedds::{DataReader, DataWriter, DomainParticipant, Publisher, Subscriber, Topic};
    use dds_contract::workflow_v3_topics as t3;

    fn err(e: cyclonedds::DdsError) -> WorkflowSpaceV3Error {
        WorkflowSpaceV3Error::Dds(e.to_string())
    }

    pub struct DdsWorkflowSpaceV3 {
        _participant: DomainParticipant,
        subscriber: Subscriber,
        directive_topic: Arc<Topic<TierDirective>>,
        directive_writer: DataWriter<TierDirective>,
        tiers_topic: Arc<Topic<WorkflowNodeTiers>>,
        tiers_writer: DataWriter<WorkflowNodeTiers>,
        directives: Arc<Store<TierDirective>>,
        node_tiers: Arc<Store<WorkflowNodeTiers>>,
    }

    impl DdsWorkflowSpaceV3 {
        pub fn new(
            domain_id: u32,
            limits: WorkflowSpaceV3Limits,
        ) -> Result<Self, WorkflowSpaceV3Error> {
            let participant = DomainParticipant::new(domain_id).map_err(err)?;
            let publisher = Publisher::new(&participant).map_err(err)?;
            let subscriber = Subscriber::new(&participant).map_err(err)?;

            let q_d = crate::qos::profiles::workflow::intent().map_err(err)?;
            let d_topic =
                Topic::<TierDirective>::with_qos(&participant, t3::TIER_DIRECTIVE, Some(&q_d))
                    .map_err(err)?;
            let d_writer = DataWriter::with_qos(&publisher, &d_topic, Some(&q_d)).map_err(err)?;

            let q_t = crate::qos::profiles::workflow::plan().map_err(err)?;
            let t_topic =
                Topic::<WorkflowNodeTiers>::with_qos(&participant, t3::NODE_TIERS, Some(&q_t))
                    .map_err(err)?;
            let t_writer = DataWriter::with_qos(&publisher, &t_topic, Some(&q_t)).map_err(err)?;

            Ok(Self {
                _participant: participant,
                subscriber,
                directive_topic: Arc::new(d_topic),
                directive_writer: d_writer,
                tiers_topic: Arc::new(t_topic),
                tiers_writer: t_writer,
                directives: Arc::new(Store::new(limits.max_instances_tier_directive)),
                node_tiers: Arc::new(Store::new(limits.max_instances_node_tiers)),
            })
        }

        fn read_latest_where<T: cyclonedds::DdsType + Clone>(
            &self,
            topic: &Topic<T>,
            pred: impl Fn(&T) -> bool,
        ) -> Result<Option<T>, WorkflowSpaceV3Error> {
            let reader = DataReader::new(&self.subscriber, topic).map_err(err)?;
            let samples = reader.read().map_err(err)?;
            Ok(samples.iter().rfind(|s| pred(s)).cloned())
        }

        fn topic_stream<T, F>(
            subscriber: &Subscriber,
            topic: &Topic<T>,
            admit: F,
        ) -> SharedStream<T>
        where
            T: cyclonedds::DdsType + V3Sample,
            F: Fn(T) -> Result<Arc<T>, WorkflowSpaceV3Error> + Send + Sync + 'static,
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
                        Err(_) => break,
                    }
                }
            })
        }
    }

    use futures::StreamExt;

    #[async_trait::async_trait]
    impl WorkflowSpaceV3Api for DdsWorkflowSpaceV3 {
        async fn write_tier_directive(
            &self,
            directive: TierDirective,
        ) -> Result<(), WorkflowSpaceV3Error> {
            self.directives.admit(directive.clone())?;
            self.directive_writer
                .write(&directive)
                .map_err(|e| WorkflowSpaceV3Error::WriteFailed(e.to_string()))
        }

        async fn read_tier_directive(
            &self,
            request_id: &str,
        ) -> Result<Option<Arc<TierDirective>>, WorkflowSpaceV3Error> {
            if let Some(hit) = self.directives.read(request_id) {
                return Ok(Some(hit));
            }
            Ok(self
                .read_latest_where(&self.directive_topic, |d| {
                    d.request_id.to_string() == request_id
                })?
                .map(Arc::new))
        }

        fn subscribe_tier_directives(&self) -> SharedStream<TierDirective> {
            let store = self.directives.clone();
            Self::topic_stream(&self.subscriber, &self.directive_topic, move |s| {
                store.admit(s)
            })
        }

        async fn write_node_tiers(
            &self,
            tiers: WorkflowNodeTiers,
        ) -> Result<(), WorkflowSpaceV3Error> {
            self.node_tiers.admit(tiers.clone())?;
            self.tiers_writer
                .write(&tiers)
                .map_err(|e| WorkflowSpaceV3Error::WriteFailed(e.to_string()))
        }

        async fn read_node_tiers(
            &self,
            workflow_id: &str,
            plan_revision: u32,
        ) -> Result<Option<Arc<WorkflowNodeTiers>>, WorkflowSpaceV3Error> {
            let key = tiers_key(workflow_id, plan_revision);
            if let Some(hit) = self.node_tiers.read(&key) {
                return Ok(Some(hit));
            }
            Ok(self
                .read_latest_where(&self.tiers_topic, |t| {
                    t.workflow_id.to_string() == workflow_id && t.plan_revision == plan_revision
                })?
                .map(Arc::new))
        }

        fn subscribe_node_tiers(&self) -> SharedStream<WorkflowNodeTiers> {
            let store = self.node_tiers.clone();
            Self::topic_stream(&self.subscriber, &self.tiers_topic, move |s| store.admit(s))
        }

        fn instance_counts(&self) -> HashMap<&'static str, usize> {
            let mut counts = HashMap::new();
            counts.insert("Workflow.TierDirective", self.directives.len());
            counts.insert("Workflow.NodeTiers", self.node_tiers.len());
            counts
        }
    }
}
