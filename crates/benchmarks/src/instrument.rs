//! Núcleo testável sem DDS do instrumento de medição (T06 / T-914-15 & T-914-16).
//!
//! Mantém toda a lógica de contabilidade do barramento de status, classificação
//! mutuamente exclusiva de desfechos, atribuição de tempos/tentativas de
//! streaming (E5) e resolução de braços de QoS (E4) fora do gate `feature = "dds"`,
//! para permitir provas determinísticas com eventos sintéticos sem precisar abrir
//! um participante CycloneDDS.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use client::ClientError;
use dds_contract::attempt::ATTEMPT_SEQ_STRIDE;
use dds_contract::generated::dds_llm_orchestrator::Task;
use futures::Stream;
use qos_nfcm::decider::{QosDecider, StaticDecider};
use qos_nfcm::fcm::{FcmDecider, FcmDhlDecider};
use qos_nfcm::zadeh::ZadehDecider;
use qos_nfcm::{FixedRulesDecider, MamdaniDecider, Nfcm, QoSProfile, SwUcbDecider, Ucb1Decider};
use tokio::sync::mpsc;

use crate::metrics::RequestStatus;

/// Capacidade padrão da caixa de eventos de uma request no modo `shared`.
pub const DEFAULT_TASK_EVENT_BOX: usize = 64;

/// Modo de observação do cenário closed-loop E2 (`--e2-observe`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum E2Observe {
    /// Observa apenas o tópico `Tasks` até `DONE`/`FAILED` (controle histórico; default).
    #[default]
    Status,
    /// Observa a saída completa via `submit_stream` (`TaskOutput` até `is_final` + `DONE` + contiguidade).
    Stream,
}

impl E2Observe {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "status" => Some(Self::Status),
            "stream" => Some(Self::Stream),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Stream => "stream",
        }
    }
}

/// Modo de geração de chegadas em open-loop (`--e4-arrival`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum E4Arrival {
    /// Aguarda o término da request anterior antes de sortear o próximo intervalo (histórico; default).
    #[default]
    Serialized,
    /// Chegadas Poisson independentes no relógio monotônico com limite de concorrência (`--e4-max-inflight`).
    Open,
}

impl E4Arrival {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "serialized" => Some(Self::Serialized),
            "open" => Some(Self::Open),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Serialized => "serialized",
            Self::Open => "open",
        }
    }
}

/// Resultado de uma entrega no [`TaskEventBus`] (mutuamente exclusivo).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryOutcome {
    Routed,
    NoSubscriber,
    BoxFull,
    BoxClosed,
}

/// Snapshot dos contadores separados do fluxo de amostras de status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatusBusSnapshot {
    /// Amostras lidas dos streams `stream_tasks()` do driver (sem dupla contagem).
    pub read: u64,
    /// Amostras entregues pelo [`TaskEventBus`] na caixa de um worker (`shared`/`open`).
    pub routed: u64,
    /// Amostras efetivamente consumidas pelos workers ao esperar o desfecho.
    pub consumed: u64,
    /// Amostras lidas cujo `task_id` não tinha assinante ativo no barramento.
    pub no_subscriber: u64,
    /// Amostras descartadas porque a caixa do assinante estava cheia (`TrySendError::Full`).
    pub box_full: u64,
    /// Amostras descartadas porque o receptor da caixa já fechou (`TrySendError::Closed`).
    pub box_closed: u64,
}

/// Contadores atômicos separados do fluxo de amostras de status (T-914-15).
#[derive(Debug, Default)]
pub struct StatusBusCounters {
    pub read: AtomicU64,
    pub routed: AtomicU64,
    pub consumed: AtomicU64,
    pub no_subscriber: AtomicU64,
    pub box_full: AtomicU64,
    pub box_closed: AtomicU64,
}

impl StatusBusCounters {
    /// Registra uma amostra lida diretamente de um `stream_tasks()` por um worker
    /// (modo `per-worker` / `serialized` / `priority`): conta 1 leitura e 1 consumo,
    /// sem passar pelo barramento (`routed = 0`).
    pub fn record_direct_sample(&self) {
        self.read.fetch_add(1, Ordering::Relaxed);
        self.consumed.fetch_add(1, Ordering::Relaxed);
    }

    /// Registra uma amostra consumida por um worker a partir de uma caixa já
    /// alimentada pelo [`TaskEventBus`] (NÃO soma novamente em `read`).
    pub fn record_bus_consumed(&self) {
        self.consumed.fetch_add(1, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> StatusBusSnapshot {
        StatusBusSnapshot {
            read: self.read.load(Ordering::Relaxed),
            routed: self.routed.load(Ordering::Relaxed),
            consumed: self.consumed.load(Ordering::Relaxed),
            no_subscriber: self.no_subscriber.load(Ordering::Relaxed),
            box_full: self.box_full.load(Ordering::Relaxed),
            box_closed: self.box_closed.load(Ordering::Relaxed),
        }
    }
}

/// Barramento demux do modo `shared` (e open-loop concorrente): separa
/// exatamente `read = routed + no_subscriber + box_full + box_closed`, enquanto
/// os workers contam `consumed` ao drenar suas caixas.
pub struct TaskEventBus {
    boxes: StdMutex<HashMap<String, mpsc::Sender<Arc<Task>>>>,
    box_capacity: usize,
    counters: Arc<StatusBusCounters>,
}

impl Default for TaskEventBus {
    fn default() -> Self {
        Self::new(
            DEFAULT_TASK_EVENT_BOX,
            Arc::new(StatusBusCounters::default()),
        )
    }
}

impl TaskEventBus {
    pub fn new(box_capacity: usize, counters: Arc<StatusBusCounters>) -> Self {
        Self {
            boxes: StdMutex::new(HashMap::new()),
            box_capacity: box_capacity.max(1),
            counters,
        }
    }

    pub fn with_counters(counters: Arc<StatusBusCounters>) -> Self {
        Self::new(DEFAULT_TASK_EVENT_BOX, counters)
    }

    /// Cria a caixa da request e a registra (antes de a task ser publicada).
    pub fn subscribe(&self, task_id: &str) -> Pin<Box<dyn Stream<Item = Arc<Task>> + Send>> {
        let (tx, rx) = mpsc::channel(self.box_capacity);
        self.boxes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(task_id.to_string(), tx);
        Box::pin(futures::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|t| (t, rx))
        }))
    }

    pub fn unsubscribe(&self, task_id: &str) {
        self.boxes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(task_id);
    }

    /// Entrega uma amostra lida do stream DDS no barramento, classificando-a em
    /// exatamente uma categoria (`Routed`, `NoSubscriber`, `BoxFull`, `BoxClosed`).
    pub fn deliver(&self, t: &Arc<Task>) -> DeliveryOutcome {
        self.counters.read.fetch_add(1, Ordering::Relaxed);
        let tx = self
            .boxes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&t.task_id)
            .cloned();
        let Some(tx) = tx else {
            self.counters.no_subscriber.fetch_add(1, Ordering::Relaxed);
            return DeliveryOutcome::NoSubscriber;
        };
        match tx.try_send(Arc::clone(t)) {
            Ok(()) => {
                self.counters.routed.fetch_add(1, Ordering::Relaxed);
                DeliveryOutcome::Routed
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                self.counters.box_full.fetch_add(1, Ordering::Relaxed);
                DeliveryOutcome::BoxFull
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                self.counters.box_closed.fetch_add(1, Ordering::Relaxed);
                DeliveryOutcome::BoxClosed
            }
        }
    }

    pub fn snapshot(&self) -> StatusBusSnapshot {
        self.counters.snapshot()
    }
}

/// Mapeia qualquer [`ClientError`] para um [`RequestStatus`] mutuamente exclusivo (T-914-15).
pub fn classify_client_error(err: &ClientError) -> RequestStatus {
    match err {
        ClientError::Timeout(_) => RequestStatus::Timeout,
        ClientError::EventChannelClosed(_) | ClientError::IncompleteStream { .. } => {
            RequestStatus::StreamEnded
        }
        ClientError::DdsError(_)
        | ClientError::RuntimeUnavailable
        | ClientError::EventPumpInit(_) => RequestStatus::DdsError,
        ClientError::EventLagged { .. } => RequestStatus::Rejected,
        ClientError::TaskFailed(_) | ClientError::HttpStatus { .. } => RequestStatus::Error,
    }
}

/// Resumo das métricas de tempo/chunks de um stream (E5 / E2 stream — T-914-16).
#[derive(Debug, Clone, PartialEq)]
pub struct StreamTimingSummary {
    pub latency_ms: f64,
    pub finished_at_ns: u64,
    pub ttfc_ms: Option<f64>,
    pub icl_mean_ms: Option<f64>,
    pub n_chunks: u32,
    pub ended_final: bool,
    pub terminal_retry_count: Option<u32>,
    pub superseded_chunks: u32,
}

/// Rastreador puro (sem DDS) dos tempos de streaming por tentativa (`seq_num / ATTEMPT_SEQ_STRIDE`).
///
/// Garante que:
/// - `finished_at_ns` corresponde ao evento terminal real (chunk `is_final` da
///   tentativa vencedora ou instante do erro/fim de stream), nunca ao instante
///   de montagem pré-submissão;
/// - chunks de uma tentativa superada por retry NÃO contaminam `ttfc_ms`,
///   `icl_mean_ms`, `n_chunks`, `ended_final` nem `final_at`.
#[derive(Debug, Clone)]
pub struct StreamTimingTracker {
    submitted_at: Instant,
    active_attempt: Option<u32>,
    first_chunk: Option<Instant>,
    last_chunk: Option<Instant>,
    itl_sum: Duration,
    n_chunks: u32,
    ended_final: bool,
    final_at: Option<Instant>,
    final_at_ns: Option<u64>,
    superseded_chunks: u32,
}

impl StreamTimingTracker {
    pub fn new(submitted_at: Instant) -> Self {
        Self {
            submitted_at,
            active_attempt: None,
            first_chunk: None,
            last_chunk: None,
            itl_sum: Duration::ZERO,
            n_chunks: 0,
            ended_final: false,
            final_at: None,
            final_at_ns: None,
            superseded_chunks: 0,
        }
    }

    pub fn observe_chunk(&mut self, seq_num: u32, is_final: bool, at: Instant, at_ns: u64) {
        let attempt = seq_num / ATTEMPT_SEQ_STRIDE;
        if let Some(cur) = self.active_attempt {
            if attempt < cur {
                self.superseded_chunks = self.superseded_chunks.saturating_add(1);
                return;
            }
            if attempt > cur {
                // Nova tentativa superou a anterior: descarta parciais/final antigos.
                self.superseded_chunks = self.superseded_chunks.saturating_add(self.n_chunks);
                self.active_attempt = Some(attempt);
                self.first_chunk = None;
                self.last_chunk = None;
                self.itl_sum = Duration::ZERO;
                self.n_chunks = 0;
                self.ended_final = false;
                self.final_at = None;
                self.final_at_ns = None;
            }
        } else {
            self.active_attempt = Some(attempt);
        }

        if self.first_chunk.is_none() {
            self.first_chunk = Some(at);
        }
        if let Some(prev) = self.last_chunk {
            self.itl_sum += at.saturating_duration_since(prev);
        }
        self.last_chunk = Some(at);
        self.n_chunks = self.n_chunks.saturating_add(1);
        if is_final && !self.ended_final {
            self.ended_final = true;
            self.final_at = Some(at);
            self.final_at_ns = Some(at_ns);
        }
    }

    /// Consolida tempos finais. Para streams concluídos com `is_final` (sem erro
    /// terminal), `latency_ms` e `finished_at_ns` vêm do instante do chunk final
    /// da tentativa vencedora; em falha/truncamento, vêm de `(terminal_at, terminal_at_ns)`.
    pub fn finish(
        &self,
        had_error: bool,
        terminal_at: Instant,
        terminal_at_ns: u64,
    ) -> StreamTimingSummary {
        let (end, finished_at_ns) = if !had_error {
            match (self.final_at, self.final_at_ns) {
                (Some(at), Some(ns)) => (at, ns),
                _ => (terminal_at, terminal_at_ns),
            }
        } else {
            (terminal_at, terminal_at_ns)
        };
        let latency_ms = end
            .saturating_duration_since(self.submitted_at)
            .as_secs_f64()
            * 1000.0;
        let ttfc_ms = self
            .first_chunk
            .map(|t| t.saturating_duration_since(self.submitted_at).as_secs_f64() * 1000.0);
        let icl_mean_ms = if self.n_chunks > 1 {
            Some(self.itl_sum.as_secs_f64() * 1000.0 / f64::from(self.n_chunks - 1))
        } else {
            None
        };
        StreamTimingSummary {
            latency_ms,
            finished_at_ns,
            ttfc_ms,
            icl_mean_ms,
            n_chunks: self.n_chunks,
            ended_final: self.ended_final,
            terminal_retry_count: self.active_attempt,
            superseded_chunks: self.superseded_chunks,
        }
    }
}

/// Nome canônico do perfil no contrato DDS (`dds-contract::qos::qos_profile`).
pub const fn profile_name_of(profile: &QoSProfile) -> &'static str {
    match profile {
        QoSProfile::Critical => "QoS_Critical",
        QoSProfile::Failover => "QoS_Failover",
        QoSProfile::StreamLike => "QoS_StreamLike",
        QoSProfile::LowCost => "QoS_LowCost",
        QoSProfile::Balanced => "QoS_Balanced",
    }
}

/// Resolve um `--arm` de E4 (9 braços de `available_arms()` ou nome direto de
/// perfil canônico `QoS_*`) em um [`QosDecider`] real.
pub fn resolve_arm_decider(arm: &str) -> Result<Box<dyn QosDecider>, String> {
    match arm {
        "static" | "QoS_Balanced" => Ok(Box::new(StaticDecider::new(QoSProfile::Balanced))),
        "QoS_LowCost" => Ok(Box::new(StaticDecider::new(QoSProfile::LowCost))),
        "QoS_Critical" => Ok(Box::new(StaticDecider::new(QoSProfile::Critical))),
        "QoS_Failover" => Ok(Box::new(StaticDecider::new(QoSProfile::Failover))),
        "QoS_StreamLike" => Ok(Box::new(StaticDecider::new(QoSProfile::StreamLike))),
        "zadeh" => Ok(Box::new(ZadehDecider::new())),
        "fcm" => FcmDecider::new()
            .map(|d| Box::new(d) as Box<dyn QosDecider>)
            .map_err(|e| format!("falha ao iniciar FcmDecider: {e}")),
        "fcm-dhl" => FcmDhlDecider::new(0.1)
            .map(|d| Box::new(d) as Box<dyn QosDecider>)
            .map_err(|e| format!("falha ao iniciar FcmDhlDecider: {e}")),
        "nfcm" => Ok(Box::new(Nfcm::qos_default())),
        "fixed_rules" | "fixed-rules" => Ok(Box::new(FixedRulesDecider::new())),
        "mamdani" => Ok(Box::new(MamdaniDecider::new())),
        "ucb1" => Ok(Box::new(Ucb1Decider::new())),
        "sw_ucb" | "sw-ucb" => Ok(Box::new(SwUcbDecider::default())),
        other => Err(format!("braço de QoS desconhecido: '{other}'")),
    }
}

/// Formata a QoS solicitada para um perfil canônico (estrutural + knobs online).
pub fn format_requested_qos(profile_name: &str) -> Result<String, String> {
    let (structural, knobs) = dds_contract::qos::qos_profile(profile_name)
        .map_err(|e| format!("perfil QoS desconhecido '{profile_name}': {e}"))?;
    Ok(format!(
        "profile={profile_name};reliability={:?};durability={:?};history={:?}({});ownership={:?};liveliness={:?}({}s);deadline_s={};tprio={};latency_budget_ms={}",
        structural.reliability,
        structural.durability,
        structural.history_kind,
        structural.history_depth,
        structural.ownership,
        structural.liveliness,
        structural.liveliness_lease_s,
        structural.deadline_s,
        knobs.transport_priority,
        knobs.latency_budget_ms,
    ))
}
