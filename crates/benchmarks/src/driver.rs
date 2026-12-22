//! Driver de benchmark (feature `dds`) — publica tasks via DDS e grava
//! `RequestRecord`s em JSONL por cenário/braço.
//!
//! Portes:
//! - `real_workload_driver.py` → open-loop Poisson ([`BenchmarkDriver::open_loop`]);
//! - `run_op1_reduced.py`/E2 → closed-loop com N workers ([`closed_loop`]);
//! - `E3_priority.py` → fundo NORMAL + injeções HIGH ([`priority_loop`]);
//! - `run_e5_ttft.py` → streaming com TTFC/ICL ([`one_stream_core`]) — renomeado no Gate A.
//!
//! A análise estatística (Friedman/mixed models, índice de Jain) NÃO está
//! aqui — permanece nos scripts Python (`benchmarks/qualificacao/analysis/`).
//!
//! Contrato de medição (REQ/T-820-13 + T-914-15/T-914-16):
//! - UM stream de status por corrida/loop (reader dedicado criado uma vez).
//! - `warmup` é avaliado no envio (`started_ns`), nunca pós-conclusão.
//! - Padrão Closed itera a grade `concurrency` do cenário (uma fase por nível).
//! - Defaults preservados: `--tasks-reader per-worker`, `--e2-observe status`,
//!   `--e4-arrival serialized`.
//! - Contadores de status separados sem dupla contagem: `read`, `routed`,
//!   `consumed`, `no_subscriber`, `box_full`, `box_closed` + contagem dos dois
//!   pumps internos de `DdsClientDds` (`Tasks` e `TaskOutput`).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use client::dds_impl::DdsClientDds;
use client::{ClientConfig, ClientError, DdsClient};
use dds_contract::generated::dds_llm_orchestrator::Task;
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::cache::CacheKind;
use dds_dataspace::DataSpace;
use futures::{Stream, StreamExt};
use qos_nfcm::decider::{QoSMetrics, QosDecider};
use tokio::sync::{Mutex, Semaphore};

use crate::instrument::{
    classify_client_error, format_requested_qos, profile_name_of, resolve_arm_decider, E2Observe,
    E4Arrival, StatusBusCounters, StreamTimingTracker, TaskEventBus,
};
use crate::metrics::{JsonlWriter, RequestRecord, RequestStatus, INSTRUMENT_VERSION};
use crate::regimes::WorkloadConfig;
use crate::rng::Rng;
use crate::scenarios::{Scenario, WorkloadPattern};

/// `TaskPriority` do `models.py` (IntEnum no IDL).
pub const PRIORITY_LOW: i32 = 1;
pub const PRIORITY_NORMAL: i32 = 5;
pub const PRIORITY_HIGH: i32 = 10;

/// Timeout default por request (30 s — paridade com `wait_for_output`).
const DEFAULT_TIMEOUT_MS: u64 = 30_000;
/// Concorrência máxima default em `--e4-arrival open`.
const DEFAULT_E4_MAX_INFLIGHT: u32 = 64;
/// `TaskStatus` no IDL.
const STATUS_DONE: i32 = 3;
const STATUS_FAILED: i32 = 4;

#[derive(Debug, thiserror::Error)]
pub enum BenchError {
    #[error("cliente DDS: {0}")]
    Client(#[from] ClientError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("cenário inválido: {0}")]
    InvalidScenario(String),
}

/// Configuração de uma corrida de benchmark.
#[derive(Debug, Clone)]
pub struct DriverConfig {
    pub domain: u32,
    /// Duração da janela MEDIDA (s, excluindo warmup); 0 ⇒ usa a do cenário.
    pub duration_s: f64,
    pub seed: u64,
    pub out_dir: PathBuf,
    pub model_name: String,
    /// Braço de QoS (ex.: "nfcm", "fixed_rules"); aplicado de fato ao writer em E4.
    pub qos_arm: String,
    /// Workers closed-loop. `0` (default) = usar a grade `concurrency`
    /// declarada no cenário (REQ/T-820-13); `N > 0` = sobrescreve com um
    /// único nível N (smoke/ad-hoc). Ignorado nos demais padrões.
    pub workers: u32,
    pub timeout_ms: u64,
    /// De onde vêm os eventos de status em closed-loop (P1-13).
    pub tasks_reader: TasksReader,
    /// O que o E2 observa por request (`status` = controle histórico; `stream` = saída completa).
    pub e2_observe: E2Observe,
    /// Modo de chegadas em open-loop (`serialized` = histórico; `open` = Poisson independente).
    pub e4_arrival: E4Arrival,
    /// Limite de requests simultâneas em `--e4-arrival open`.
    pub e4_max_inflight: u32,
}

impl Default for DriverConfig {
    fn default() -> Self {
        Self {
            domain: 0,
            duration_s: 0.0,
            seed: 42,
            out_dir: PathBuf::from("./bench_out"),
            model_name: "local".into(),
            qos_arm: "nfcm".into(),
            workers: 0,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            tasks_reader: TasksReader::PerWorker,
            e2_observe: E2Observe::Status,
            e4_arrival: E4Arrival::Serialized,
            e4_max_inflight: DEFAULT_E4_MAX_INFLIGHT,
        }
    }
}

/// Modo do stream de status das requests closed-loop (`--tasks-reader`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TasksReader {
    /// Um `stream_tasks()` por worker (comportamento histórico; default).
    #[default]
    PerWorker,
    /// Um `stream_tasks()` para a corrida, com demux por `task_id`.
    Shared,
}

impl TasksReader {
    /// Valor aceito na flag `--tasks-reader`.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "per-worker" => Some(Self::PerWorker),
            "shared" => Some(Self::Shared),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PerWorker => "per-worker",
            Self::Shared => "shared",
        }
    }
}

/// Origem do stream passado a [`submit_observed_shared`]: impede dupla contagem
/// entre a leitura do `stream_tasks()` na bomba do barramento e o consumo na caixa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamCountMode {
    DirectReader,
    RoutedBus,
}

/// Resumo de uma corrida.
#[derive(Debug, Clone)]
pub struct RunSummary {
    pub submitted: u64,
    pub ok: u64,
    pub errors: u64,
    pub timeouts: u64,
    pub stream_ended: u64,
    pub dds_errors: u64,
    pub rejected: u64,
    pub cancelled: u64,
    pub elapsed_s: f64,
    pub out_file: PathBuf,
    /// Níveis de concorrência efetivamente executados (padrão Closed; vazio
    /// nos demais). Um nível por fase, na ordem executada.
    pub concurrency_levels: Vec<u32>,
    /// Alias de `status_samples_read` (sem dupla contagem em `shared`).
    pub status_samples: u64,
    pub status_samples_read: u64,
    pub status_samples_routed: u64,
    pub status_samples_consumed: u64,
    pub status_no_subscriber: u64,
    pub status_box_full: u64,
    pub status_box_closed: u64,
    /// Amostras drenadas pelos dois pumps internos do `DdsClientDds`.
    pub client_internal_tasks_pumped: u64,
    pub client_internal_outputs_pumped: u64,
    /// Amostras perdidas por `Lagged` nos canais internos do `DdsClientDds`.
    pub client_tasks_lagged: u64,
    pub client_outputs_lagged: u64,
    /// Recusas no cache de admissão do `DataSpace` do driver.
    pub cache_tasks_rejected: u64,
    pub cache_outputs_rejected: u64,
    /// Falhas de `set_qos` ao aplicar o perfil de `--arm` em E4.
    pub qos_set_failures: u64,
    /// Chegadas recusadas em `--e4-arrival open` por atingir `--e4-max-inflight`.
    pub open_loop_dropped: u64,
}

impl RunSummary {
    /// Soma de todas as categorias mutuamente exclusivas gravadas no JSONL.
    pub const fn total_recorded(&self) -> u64 {
        self.ok
            + self.errors
            + self.timeouts
            + self.stream_ended
            + self.dds_errors
            + self.rejected
            + self.cancelled
    }
}

/// Contadores compartilhados entre workers.
#[derive(Default)]
struct Counters {
    submitted: AtomicU64,
    ok: AtomicU64,
    errors: AtomicU64,
    timeouts: AtomicU64,
    stream_ended: AtomicU64,
    dds_errors: AtomicU64,
    rejected: AtomicU64,
    cancelled: AtomicU64,
    qos_set_failures: AtomicU64,
    open_loop_dropped: AtomicU64,
    bus: Arc<StatusBusCounters>,
}

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}

/// Tripla (solicitada, aplicada, efetiva) de QoS por request em E4.
type QosAudit = (Option<String>, Option<String>, Option<String>);

/// Metadados de disparo/conclusão de uma request (evita listas longas de argumentos).
struct RecordMeta {
    started_ns: u64,
    finished_ns: u64,
    prompt_tokens: u32,
    qos_audit: QosAudit,
    arrival_lag_ms: Option<f64>,
    queue_depth: Option<u32>,
}

/// Parâmetros de entrada de uma request em streaming (`E5` e `E2 --e2-observe stream`).
struct StreamRequestInput<'a> {
    prompt: &'a str,
    prompt_tokens: u32,
    max_tokens: u32,
    priority: i32,
    qos_audit: QosAudit,
    arrival_lag_ms: Option<f64>,
    queue_depth: Option<u32>,
}

/// Contexto compartilhado por todos os loops do driver.
struct Shared {
    client: DdsClientDds,
    factory: DdsClient,
    writer: Mutex<JsonlWriter>,
    counters: Counters,
    cfg: DriverConfig,
    scenario: Scenario,
    started: Instant,
    run_id: String,
    /// Epoch (ns) do início da corrida — âncora da fronteira de warmup.
    run_started_ns: u64,
    /// Duração da janela MEDIDA (excluindo warmup).
    duration_s: f64,
    warmup_s: f64,
    /// Nível de concorrência da fase corrente (padrão Closed; 0 = fora dele).
    concurrency_level: AtomicU32,
    /// SIGINT: para de submeter e drena as requests in-flight (melhor esforço).
    cancelled: AtomicBool,
    /// Decisor real de `--arm` ativo apenas em E4 (preserva QoS default nos demais cenários).
    qos_decider: Option<Box<dyn QosDecider>>,
    /// Última latência observada (µs) para realimentar `QoSMetrics` em E4.
    last_latency_us: AtomicU64,
    /// Requests simultâneas em voo (para `queue_depth` e carga em E4).
    in_flight: AtomicU32,
}

impl Shared {
    fn elapsed_s(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    fn deadline_reached(&self) -> bool {
        self.elapsed_s() >= self.warmup_s + self.duration_s
    }

    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Cria a task (payload idêntico ao Python:
    /// `[{"role": "user", "content": prompt}]`).
    fn make_task(&self, prompt: &str, priority: i32, stream: bool, max_tokens: u32) -> Task {
        let messages_json = serde_json::json!([{"role": "user", "content": prompt}]).to_string();
        let mut task =
            self.factory
                .create_task(&self.cfg.model_name, &messages_json, priority, stream);
        task.max_tokens = max_tokens;
        task
    }

    /// Em E4, executa o decisor do `--arm`, aplica os knobs mutáveis no writer
    /// de `Tasks` (preservando `STRENGTH_CLIENT`), relê a QoS efetiva via
    /// `get_qos` e devolve `(qos_requested, qos_applied, qos_effective)`.
    /// Fora de E4 devolve `(None, None, None)` para não alterar o controle dos
    /// demais cenários.
    fn apply_e4_qos(&self, stream: bool) -> QosAudit {
        let Some(decider) = self.qos_decider.as_deref() else {
            return (None, None, None);
        };
        let ok = self.counters.ok.load(Ordering::Relaxed);
        let non_ok = self.counters.errors.load(Ordering::Relaxed)
            + self.counters.timeouts.load(Ordering::Relaxed)
            + self.counters.stream_ended.load(Ordering::Relaxed)
            + self.counters.dds_errors.load(Ordering::Relaxed)
            + self.counters.rejected.load(Ordering::Relaxed);
        let total = ok + non_ok;
        let error_rate = if total > 0 {
            (non_ok as f64 / total as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let last_us = self.last_latency_us.load(Ordering::Relaxed);
        let recent_latency = if last_us > 0 {
            (last_us as f64 / 1_000_000.0).clamp(0.0, 1.0)
        } else {
            0.15
        };
        let deadline_pressure = if last_us > 0 && self.cfg.timeout_ms > 0 {
            ((last_us as f64 / 1_000.0) / self.cfg.timeout_ms as f64).clamp(0.0, 1.0)
        } else {
            0.1
        };
        let max_inf = self.cfg.e4_max_inflight.max(1) as f64;
        let agent_load =
            (f64::from(self.in_flight.load(Ordering::Relaxed)) / max_inf).clamp(0.0, 1.0);
        let metrics = QoSMetrics {
            urgency: if stream { 0.8 } else { 0.5 },
            deadline_pressure,
            recent_latency,
            agent_load,
            error_rate,
            historical_confidence: 0.7,
            estimated_complexity: 0.5,
            streaming_need: if stream { 0.9 } else { 0.1 },
        };
        let decision = decider.decide(&metrics);
        let profile_name = profile_name_of(&decision.profile);
        let requested =
            format_requested_qos(profile_name).unwrap_or_else(|e| format!("profile_error:{e}"));

        let applied = match dds_contract::qos::qos_profile(profile_name) {
            Ok((_structural, knobs)) => match self.client.dataspace().apply_tasks_knobs(&knobs) {
                Ok(()) => format!(
                    "profile={profile_name};online_tprio={};strength_preserved={};limitations=latency_budget_oom_and_structural_immutable_rxo",
                    knobs.transport_priority,
                    DataSpace::STRENGTH_CLIENT
                ),
                Err(e) => {
                    self.counters
                        .qos_set_failures
                        .fetch_add(1, Ordering::Relaxed);
                    tracing::warn!(
                        arm = %self.cfg.qos_arm,
                        profile = profile_name,
                        error = %e,
                        "E4: falha em set_qos ao aplicar knobs"
                    );
                    format!("set_qos_failed:{e}")
                }
            },
            Err(e) => {
                self.counters
                    .qos_set_failures
                    .fetch_add(1, Ordering::Relaxed);
                format!("unknown_profile:{e}")
            }
        };

        let effective = match self.client.dataspace().tasks_writer_effective_qos() {
            Ok(snap) => snap.to_string(),
            Err(e) => format!("get_qos_failed:{e}"),
        };

        (Some(requested), Some(applied), Some(effective))
    }

    async fn record(&self, rec: RequestRecord) {
        if rec.latency_ms.is_finite() && rec.latency_ms > 0.0 {
            self.last_latency_us
                .store((rec.latency_ms * 1000.0) as u64, Ordering::Relaxed);
        }
        match rec.status {
            RequestStatus::Ok => {
                self.counters.ok.fetch_add(1, Ordering::Relaxed);
            }
            RequestStatus::Timeout => {
                self.counters.timeouts.fetch_add(1, Ordering::Relaxed);
            }
            RequestStatus::StreamEnded => {
                self.counters.stream_ended.fetch_add(1, Ordering::Relaxed);
            }
            RequestStatus::DdsError => {
                self.counters.dds_errors.fetch_add(1, Ordering::Relaxed);
            }
            RequestStatus::Rejected => {
                self.counters.rejected.fetch_add(1, Ordering::Relaxed);
            }
            RequestStatus::Cancelled => {
                self.counters.cancelled.fetch_add(1, Ordering::Relaxed);
            }
            RequestStatus::Error | RequestStatus::NotRun => {
                self.counters.errors.fetch_add(1, Ordering::Relaxed);
            }
        }
        let mut w = self.writer.lock().await;
        if let Err(e) = w.append(&rec) {
            tracing::warn!(error = %e, "falha ao gravar JSONL");
        }
    }

    fn base_record(
        &self,
        submitted: &Task,
        terminal: Option<&Task>,
        meta: RecordMeta,
    ) -> RequestRecord {
        let submitted_elapsed_s =
            meta.started_ns.saturating_sub(self.run_started_ns) as f64 / 1_000_000_000.0;
        let (load_level, target_rps) = match &self.scenario.pattern {
            WorkloadPattern::Open { regime } | WorkloadPattern::Streaming { regime } => {
                (regime.name.to_string(), regime.lambda_rps)
            }
            WorkloadPattern::Priority { background_rps, .. } => {
                ("background".to_string(), *background_rps)
            }
            WorkloadPattern::Closed { .. } => ("closed".to_string(), 0.0),
        };
        let t = terminal.unwrap_or(submitted);
        let level = self.concurrency_level.load(Ordering::Relaxed);
        let (qos_requested, qos_applied, qos_effective) = meta.qos_audit;
        RequestRecord {
            instrument_version: INSTRUMENT_VERSION,
            trace_id: submitted.task_id.clone(),
            experiment_id: format!("{}_rust", self.scenario.id.to_lowercase()),
            run_id: self.run_id.clone(),
            test_id: self.scenario.id.to_lowercase(),
            protocol: "dds".into(),
            agent_id: t.assigned_agent.clone(),
            model_name: submitted.model_name.clone(),
            qos_arm: self.cfg.qos_arm.clone(),
            qos_requested,
            qos_applied,
            qos_effective,
            prompt_input_tokens_estimated: meta.prompt_tokens,
            max_output_tokens: submitted.max_tokens,
            started_at_ns: meta.started_ns,
            finished_at_ns: meta.finished_ns,
            status: RequestStatus::Ok,
            error_message: None,
            load_level,
            target_rps,
            replication_idx: 0,
            warmup: submitted_elapsed_s < self.warmup_s,
            concurrency: (level > 0).then_some(level),
            arrival_lag_ms: meta.arrival_lag_ms,
            queue_depth: meta.queue_depth,
            latency_ms: 0.0,
            t_serialization_ns: none_if_zero(t.t_serialization_ns),
            t_transport_send_ns: none_if_zero(t.t_transport_send_ns),
            t_agent_queue_ns: none_if_zero(t.t_agent_queue_ns),
            t_inference_ns: none_if_zero(t.t_inference_ns),
            t_transport_return_ns: none_if_zero(t.t_transport_return_ns),
            t_deserialization_ns: none_if_zero(t.t_deserialization_ns),
            ttfc_ms: None,
            icl_mean_ms: None,
            n_chunks: None,
            terminal_retry_count: terminal.map(|term| term.retry_count),
        }
    }
}

fn none_if_zero(v: u64) -> Option<u64> {
    if v == 0 {
        None
    } else {
        Some(v)
    }
}

/// Diagnóstico periódico do driver (REQ-914-01 + T-914-15): uma linha
/// `bench_stats` a cada `BENCH_STATS_EVERY_MS`. `None` sem a variável.
fn spawn_stats_logger(shared: Arc<Shared>) -> Option<tokio::task::JoinHandle<()>> {
    let ms: u64 = std::env::var("BENCH_STATS_EVERY_MS").ok()?.parse().ok()?;
    let every = Duration::from_millis((ms > 0).then_some(ms)?);
    Some(tokio::spawn(async move {
        let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let c = &shared.counters;
            let bus = c.bus.snapshot();
            let (pumped_tasks, pumped_outputs) = shared.client.internal_pump_counts();
            let (lag_tasks, lag_outputs) = shared.client.events_lagged();
            let caches = shared.client.dataspace().caches();
            let cache_tasks_rej = caches.rejections_of(CacheKind::Tasks);
            let cache_outputs_rej = caches.rejections_of(CacheKind::Outputs);
            tracing::info!(
                target: "bench_stats",
                elapsed_s = shared.elapsed_s(),
                submitted = c.submitted.load(Ordering::Relaxed),
                ok = c.ok.load(Ordering::Relaxed),
                errors = c.errors.load(Ordering::Relaxed),
                timeouts = c.timeouts.load(Ordering::Relaxed),
                stream_ended = c.stream_ended.load(Ordering::Relaxed),
                dds_errors = c.dds_errors.load(Ordering::Relaxed),
                rejected = c.rejected.load(Ordering::Relaxed),
                cancelled = c.cancelled.load(Ordering::Relaxed),
                status_samples = bus.read,
                status_read = bus.read,
                status_routed = bus.routed,
                status_consumed = bus.consumed,
                status_no_subscriber = bus.no_subscriber,
                status_box_full = bus.box_full,
                status_box_closed = bus.box_closed,
                client_tasks_pumped = pumped_tasks,
                client_outputs_pumped = pumped_outputs,
                client_tasks_lagged = lag_tasks,
                client_outputs_lagged = lag_outputs,
                cache_tasks_rejected = cache_tasks_rej,
                cache_outputs_rejected = cache_outputs_rej,
                qos_set_failures = c.qos_set_failures.load(Ordering::Relaxed),
                open_loop_dropped = c.open_loop_dropped.load(Ordering::Relaxed),
                "bench_stats"
            );
        }
    }))
}

/// P2 (review de 2026-12-18): política do SIGINT em dois estágios.
async fn sigint_policy<S, Fut, F, Ff, X, Fx>(mut signal: S, mut first: F, mut second: X)
where
    S: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
    F: FnMut() -> Ff,
    Ff: std::future::Future<Output = ()>,
    X: FnMut() -> Fx,
    Fx: std::future::Future<Output = ()>,
{
    let mut hits = 0u32;
    while signal().await {
        hits += 1;
        if hits > 1 {
            second().await;
            return;
        }
        first().await;
    }
}

/// Driver de benchmark.
pub struct BenchmarkDriver {
    shared: Arc<Shared>,
}

impl BenchmarkDriver {
    /// Cria o driver: UM participante DDS (strength cliente=10, via `client`).
    pub fn new(cfg: DriverConfig, scenario: Scenario) -> Result<Self, BenchError> {
        scenario.validate().map_err(BenchError::InvalidScenario)?;
        let qos_decider = if scenario.id.eq_ignore_ascii_case("E4") {
            Some(resolve_arm_decider(&cfg.qos_arm).map_err(BenchError::InvalidScenario)?)
        } else {
            None
        };
        let client_cfg = ClientConfig {
            client_id: format!("bench-{}", uuid::Uuid::new_v4()),
            dds_domain: cfg.domain,
            timeout_ms: cfg.timeout_ms,
            event_channel_capacity: client::DEFAULT_EVENT_CHANNEL_CAPACITY,
        };
        let client = DdsClientDds::new(client_cfg.clone())?;
        let factory = DdsClient::new(client_cfg);

        let duration_s = if cfg.duration_s > 0.0 {
            cfg.duration_s
        } else {
            scenario.duration_s
        };
        let warmup_s = scenario.warmup_s.min(duration_s * 0.2);

        let run_id = uuid::Uuid::new_v4().to_string();
        let out_file = cfg.out_dir.join(format!(
            "{}_{}_s{}_{}.jsonl",
            scenario.id.to_lowercase(),
            cfg.qos_arm,
            cfg.seed,
            &run_id[..8]
        ));
        let writer = JsonlWriter::create(&out_file)?;
        let run_started_ns = now_ns();

        Ok(Self {
            shared: Arc::new(Shared {
                client,
                factory,
                writer: Mutex::new(writer),
                counters: Counters::default(),
                cfg,
                scenario,
                started: Instant::now(),
                run_id,
                run_started_ns,
                duration_s,
                warmup_s,
                concurrency_level: AtomicU32::new(0),
                cancelled: AtomicBool::new(false),
                qos_decider,
                last_latency_us: AtomicU64::new(0),
                in_flight: AtomicU32::new(0),
            }),
        })
    }

    /// Executa a corrida conforme o padrão do cenário.
    pub async fn run(self) -> Result<RunSummary, BenchError> {
        let cancel_task = {
            let shared = Arc::clone(&self.shared);
            tokio::spawn(async move {
                sigint_policy(
                    || async { tokio::signal::ctrl_c().await.is_ok() },
                    || {
                        let shared = Arc::clone(&shared);
                        async move {
                            tracing::warn!(
                                "SIGINT recebido — parando submissões; drenando requests in-flight (Ctrl-C de novo encerra na hora)"
                            );
                            shared.cancelled.store(true, Ordering::Relaxed);
                        }
                    },
                    || {
                        let shared = Arc::clone(&shared);
                        async move {
                            tracing::warn!(
                                "segundo SIGINT — encerrando agora; in-flight sao descartadas e o que ja foi gravado fica"
                            );
                            let mut w = shared.writer.lock().await;
                            if let Err(e) = w.flush() {
                                tracing::warn!(error = %e, "flush ao sair falhou");
                            }
                            std::process::exit(130);
                        }
                    },
                )
                .await
            })
        };

        let stats_task = spawn_stats_logger(Arc::clone(&self.shared));

        let mut concurrency_levels = Vec::new();
        match self.shared.scenario.pattern.clone() {
            WorkloadPattern::Open { regime } => self.open_loop(false, regime).await,
            WorkloadPattern::Streaming { regime } => self.open_loop(true, regime).await,
            WorkloadPattern::Closed { concurrency } => {
                let levels: Vec<u32> = if self.shared.cfg.workers > 0 {
                    vec![self.shared.cfg.workers]
                } else {
                    concurrency.to_vec()
                };
                concurrency_levels = levels.clone();
                self.closed_loop(&levels).await;
            }
            WorkloadPattern::Priority {
                background_rps,
                n_injections,
            } => self.priority_loop(background_rps, n_injections).await,
        }

        cancel_task.abort();
        if let Some(task) = stats_task {
            task.abort();
        }

        let mut w = self.shared.writer.lock().await;
        w.flush()?;
        let out_file = w.path().to_path_buf();
        drop(w);

        let bus = self.shared.counters.bus.snapshot();
        let (pumped_tasks, pumped_outputs) = self.shared.client.internal_pump_counts();
        let (lag_tasks, lag_outputs) = self.shared.client.events_lagged();
        let caches = self.shared.client.dataspace().caches();

        Ok(RunSummary {
            submitted: self.shared.counters.submitted.load(Ordering::Relaxed),
            ok: self.shared.counters.ok.load(Ordering::Relaxed),
            errors: self.shared.counters.errors.load(Ordering::Relaxed),
            timeouts: self.shared.counters.timeouts.load(Ordering::Relaxed),
            stream_ended: self.shared.counters.stream_ended.load(Ordering::Relaxed),
            dds_errors: self.shared.counters.dds_errors.load(Ordering::Relaxed),
            rejected: self.shared.counters.rejected.load(Ordering::Relaxed),
            cancelled: self.shared.counters.cancelled.load(Ordering::Relaxed),
            elapsed_s: self.shared.elapsed_s(),
            out_file,
            concurrency_levels,
            status_samples: bus.read,
            status_samples_read: bus.read,
            status_samples_routed: bus.routed,
            status_samples_consumed: bus.consumed,
            status_no_subscriber: bus.no_subscriber,
            status_box_full: bus.box_full,
            status_box_closed: bus.box_closed,
            client_internal_tasks_pumped: pumped_tasks,
            client_internal_outputs_pumped: pumped_outputs,
            client_tasks_lagged: lag_tasks,
            client_outputs_lagged: lag_outputs,
            cache_tasks_rejected: caches.rejections_of(CacheKind::Tasks),
            cache_outputs_rejected: caches.rejections_of(CacheKind::Outputs),
            qos_set_failures: self
                .shared
                .counters
                .qos_set_failures
                .load(Ordering::Relaxed),
            open_loop_dropped: self
                .shared
                .counters
                .open_loop_dropped
                .load(Ordering::Relaxed),
        })
    }

    async fn submit_observed<S>(
        &self,
        task: Task,
        status_stream: &mut S,
        count_mode: StreamCountMode,
    ) -> (Result<(), ClientError>, Option<Task>)
    where
        S: Stream<Item = Arc<Task>> + Unpin,
    {
        submit_observed_shared(&self.shared, task, status_stream, count_mode).await
    }

    /// Preenche status/latência/erro do registro a partir do outcome (mutuamente exclusivo).
    fn finish_record(rec: &mut RequestRecord, outcome: &Result<(), ClientError>, t0: Instant) {
        rec.latency_ms = t0.elapsed().as_secs_f64() * 1000.0;
        match outcome {
            Ok(()) => rec.status = RequestStatus::Ok,
            Err(e) => {
                rec.status = classify_client_error(e);
                if rec.status != RequestStatus::Timeout {
                    rec.error_message = Some(e.to_string());
                }
            }
        }
    }

    /// Executa UMA request não-streaming e grava o registro.
    async fn one_request<S>(
        &self,
        gen: &mut crate::generator::WorkloadGenerator,
        priority: i32,
        status_stream: &mut S,
    ) where
        S: Stream<Item = Arc<Task>> + Unpin,
    {
        let prompt = gen.generate_prompt();
        let prompt_tokens = prompt.split_whitespace().count() as u32;
        let max_tokens = gen.config().max_tokens_response;
        let qos_audit = self.shared.apply_e4_qos(false);
        let task = self.shared.make_task(&prompt, priority, false, max_tokens);
        let started_ns = now_ns();
        let t0 = Instant::now();
        let (outcome, terminal) = self
            .submit_observed(task.clone(), status_stream, StreamCountMode::DirectReader)
            .await;
        let finished_ns = now_ns();
        let mut rec = self.shared.base_record(
            &task,
            terminal.as_ref(),
            RecordMeta {
                started_ns,
                finished_ns,
                prompt_tokens,
                qos_audit,
                arrival_lag_ms: None,
                queue_depth: None,
            },
        );
        Self::finish_record(&mut rec, &outcome, t0);
        self.shared.record(rec).await;
    }

    /// Open-loop Poisson (E1, E4, E5, OP2): modo `serialized` (default histórico)
    /// ou `open` (chegadas Poisson independentes com `--e4-max-inflight`).
    async fn open_loop(&self, stream: bool, regime: WorkloadConfig) {
        match self.shared.cfg.e4_arrival {
            E4Arrival::Serialized => self.open_loop_serialized(stream, regime).await,
            E4Arrival::Open => self.open_loop_independent(stream, regime).await,
        }
    }

    async fn open_loop_serialized(&self, stream: bool, regime: WorkloadConfig) {
        let mut gen = crate::generator::WorkloadGenerator::new(regime, self.shared.cfg.seed);
        let mut status_stream = Box::pin(self.shared.client.dataspace().stream_tasks());

        while !self.shared.deadline_reached() && !self.shared.cancelled() {
            let ia = gen.next_inter_arrival(self.shared.elapsed_s());
            tokio::time::sleep(Duration::from_secs_f64(ia)).await;
            if self.shared.deadline_reached() || self.shared.cancelled() {
                break;
            }
            self.shared
                .counters
                .submitted
                .fetch_add(1, Ordering::Relaxed);
            if stream {
                let prompt = gen.generate_prompt();
                let prompt_tokens = prompt.split_whitespace().count() as u32;
                let max_tokens = gen.config().max_tokens_response;
                let qos_audit = self.shared.apply_e4_qos(true);
                one_stream_core(
                    &self.shared,
                    StreamRequestInput {
                        prompt: &prompt,
                        prompt_tokens,
                        max_tokens,
                        priority: PRIORITY_NORMAL,
                        qos_audit,
                        arrival_lag_ms: None,
                        queue_depth: None,
                    },
                )
                .await;
            } else {
                self.one_request(&mut gen, PRIORITY_NORMAL, &mut status_stream)
                    .await;
            }
        }
    }

    /// Chegadas Poisson independentes (`--e4-arrival open`) com semáforo
    /// limitado por `--e4-max-inflight`, medição de `arrival_lag_ms`/`queue_depth`
    /// e rejeição explícita (`RequestStatus::Rejected`) quando saturado.
    async fn open_loop_independent(&self, stream: bool, regime: WorkloadConfig) {
        let mut gen = crate::generator::WorkloadGenerator::new(regime, self.shared.cfg.seed);
        let max_inflight = self.shared.cfg.e4_max_inflight.max(1);
        let sem = Arc::new(Semaphore::new(max_inflight as usize));

        let (bus, pump) = if stream {
            (None, None)
        } else {
            let bus = Arc::new(TaskEventBus::with_counters(Arc::clone(
                &self.shared.counters.bus,
            )));
            let shared = Arc::clone(&self.shared);
            let bus_pump = Arc::clone(&bus);
            let handle = tokio::spawn(async move {
                let mut status_stream = Box::pin(shared.client.dataspace().stream_tasks());
                while let Some(t) = status_stream.next().await {
                    bus_pump.deliver(&t);
                }
            });
            (Some(bus), Some(handle))
        };

        let mut handles = Vec::new();
        let mut scheduled = Instant::now();

        while !self.shared.deadline_reached() && !self.shared.cancelled() {
            let ia = gen.next_inter_arrival(self.shared.elapsed_s());
            scheduled += Duration::from_secs_f64(ia);
            let now = Instant::now();
            if scheduled > now {
                tokio::time::sleep_until(tokio::time::Instant::from_std(scheduled)).await;
            }
            if self.shared.deadline_reached() || self.shared.cancelled() {
                break;
            }

            let dispatch_at = Instant::now();
            let arrival_lag_ms = dispatch_at
                .saturating_duration_since(scheduled)
                .as_secs_f64()
                * 1000.0;
            let prompt = gen.generate_prompt();
            let prompt_tokens = prompt.split_whitespace().count() as u32;
            let max_tokens = gen.config().max_tokens_response;

            self.shared
                .counters
                .submitted
                .fetch_add(1, Ordering::Relaxed);

            match sem.clone().try_acquire_owned() {
                Ok(permit) => {
                    let depth = self.shared.in_flight.fetch_add(1, Ordering::Relaxed) + 1;
                    let shared = Arc::clone(&self.shared);
                    let bus = bus.clone();
                    handles.push(tokio::spawn(async move {
                        let _permit = permit;
                        let qos_audit = shared.apply_e4_qos(stream);
                        if stream {
                            one_stream_core(
                                &shared,
                                StreamRequestInput {
                                    prompt: &prompt,
                                    prompt_tokens,
                                    max_tokens,
                                    priority: PRIORITY_NORMAL,
                                    qos_audit,
                                    arrival_lag_ms: Some(arrival_lag_ms),
                                    queue_depth: Some(depth),
                                },
                            )
                            .await;
                        } else if let Some(bus) = bus {
                            let task =
                                shared.make_task(&prompt, PRIORITY_NORMAL, false, max_tokens);
                            let started_ns = now_ns();
                            let t0 = Instant::now();
                            let mut events = bus.subscribe(&task.task_id);
                            let (outcome, terminal) = submit_observed_shared(
                                &shared,
                                task.clone(),
                                &mut events,
                                StreamCountMode::RoutedBus,
                            )
                            .await;
                            let finished_ns = now_ns();
                            bus.unsubscribe(&task.task_id);
                            let mut rec = shared.base_record(
                                &task,
                                terminal.as_ref(),
                                RecordMeta {
                                    started_ns,
                                    finished_ns,
                                    prompt_tokens,
                                    qos_audit,
                                    arrival_lag_ms: Some(arrival_lag_ms),
                                    queue_depth: Some(depth),
                                },
                            );
                            BenchmarkDriver::finish_record(&mut rec, &outcome, t0);
                            shared.record(rec).await;
                        }
                        shared.in_flight.fetch_sub(1, Ordering::Relaxed);
                    }));
                }
                Err(_) => {
                    self.shared
                        .counters
                        .open_loop_dropped
                        .fetch_add(1, Ordering::Relaxed);
                    let task = self
                        .shared
                        .make_task(&prompt, PRIORITY_NORMAL, stream, max_tokens);
                    let ts = now_ns();
                    let mut rec = self.shared.base_record(
                        &task,
                        None,
                        RecordMeta {
                            started_ns: ts,
                            finished_ns: ts,
                            prompt_tokens,
                            qos_audit: (None, None, None),
                            arrival_lag_ms: Some(arrival_lag_ms),
                            queue_depth: Some(max_inflight),
                        },
                    );
                    rec.status = RequestStatus::Rejected;
                    rec.error_message = Some("open_loop_max_inflight_reached".into());
                    self.shared.record(rec).await;
                }
            }
        }

        for h in handles {
            let _ = h.await;
        }
        if let Some(p) = pump {
            p.abort();
        }
    }

    async fn closed_loop(&self, levels: &[u32]) {
        let n_levels = levels.len().max(1) as u32;
        let measured_phase_s = self.shared.duration_s / f64::from(n_levels);
        let mut phase_end =
            self.shared.started + Duration::from_secs_f64(self.shared.warmup_s + measured_phase_s);
        for (idx, &level) in levels.iter().enumerate() {
            if self.shared.deadline_reached() || self.shared.cancelled() {
                break;
            }
            self.shared
                .concurrency_level
                .store(level, Ordering::Relaxed);
            tracing::info!(
                level,
                phase = idx + 1,
                of = levels.len(),
                phase_s = measured_phase_s,
                observe = self.shared.cfg.e2_observe.as_str(),
                "closed-loop: iniciando fase de concorrência"
            );
            self.run_workers(level, phase_end).await;
            phase_end += Duration::from_secs_f64(measured_phase_s);
        }
        self.shared.concurrency_level.store(0, Ordering::Relaxed);
    }

    async fn run_workers(&self, workers: u32, phase_end: Instant) {
        let workers = workers.max(1);
        match self.shared.cfg.e2_observe {
            E2Observe::Stream => self.run_workers_full_stream(workers, phase_end).await,
            E2Observe::Status => match self.shared.cfg.tasks_reader {
                TasksReader::PerWorker => {
                    self.run_workers_per_worker_stream(workers, phase_end).await
                }
                TasksReader::Shared => self.run_workers_shared_stream(workers, phase_end).await,
            },
        }
    }

    /// Modo `--e2-observe stream`: cada worker aguarda a saída completa via
    /// `submit_stream` (`TaskOutput` até `is_final` + `DONE` + contiguidade).
    async fn run_workers_full_stream(&self, workers: u32, phase_end: Instant) {
        let mut handles = Vec::with_capacity(workers as usize);
        for w in 0..workers {
            let shared = Arc::clone(&self.shared);
            let seed = shared.cfg.seed.wrapping_add(u64::from(w) + 1);
            handles.push(tokio::spawn(async move {
                let mut gen = crate::generator::WorkloadGenerator::new(crate::regimes::LEVE, seed);
                while Instant::now() < phase_end
                    && !shared.deadline_reached()
                    && !shared.cancelled()
                {
                    shared.counters.submitted.fetch_add(1, Ordering::Relaxed);
                    let prompt = gen.generate_prompt();
                    let prompt_tokens = prompt.split_whitespace().count() as u32;
                    one_stream_core(
                        &shared,
                        StreamRequestInput {
                            prompt: &prompt,
                            prompt_tokens,
                            max_tokens: 50,
                            priority: PRIORITY_NORMAL,
                            qos_audit: (None, None, None),
                            arrival_lag_ms: None,
                            queue_depth: None,
                        },
                    )
                    .await;
                }
            }));
        }
        for h in handles {
            let _ = h.await;
        }
    }

    /// Modo `per-worker` (default histórico): um `stream_tasks()` por worker.
    async fn run_workers_per_worker_stream(&self, workers: u32, phase_end: Instant) {
        let mut handles = Vec::with_capacity(workers as usize);
        for w in 0..workers {
            let shared = Arc::clone(&self.shared);
            let seed = shared.cfg.seed.wrapping_add(u64::from(w) + 1);
            handles.push(tokio::spawn(async move {
                let mut gen = crate::generator::WorkloadGenerator::new(crate::regimes::LEVE, seed);
                let mut status_stream = Box::pin(shared.client.dataspace().stream_tasks());
                while Instant::now() < phase_end
                    && !shared.deadline_reached()
                    && !shared.cancelled()
                {
                    shared.counters.submitted.fetch_add(1, Ordering::Relaxed);
                    let prompt = gen.generate_prompt();
                    let prompt_tokens = prompt.split_whitespace().count() as u32;
                    let task = shared.make_task(&prompt, PRIORITY_NORMAL, false, 50);
                    let started_ns = now_ns();
                    let t0 = Instant::now();
                    let (outcome, terminal) = submit_observed_shared(
                        &shared,
                        task.clone(),
                        &mut status_stream,
                        StreamCountMode::DirectReader,
                    )
                    .await;
                    let finished_ns = now_ns();
                    let mut rec = shared.base_record(
                        &task,
                        terminal.as_ref(),
                        RecordMeta {
                            started_ns,
                            finished_ns,
                            prompt_tokens,
                            qos_audit: (None, None, None),
                            arrival_lag_ms: None,
                            queue_depth: None,
                        },
                    );
                    BenchmarkDriver::finish_record(&mut rec, &outcome, t0);
                    shared.record(rec).await;
                }
            }));
        }
        for h in handles {
            let _ = h.await;
        }
    }

    /// Modo `shared`: UM `stream_tasks()` para a corrida; a bomba entrega cada
    /// amostra pelo [`TaskEventBus`] sem dupla contagem em `read`.
    async fn run_workers_shared_stream(&self, workers: u32, phase_end: Instant) {
        let bus = Arc::new(TaskEventBus::with_counters(Arc::clone(
            &self.shared.counters.bus,
        )));
        let pump = {
            let shared = Arc::clone(&self.shared);
            let bus = Arc::clone(&bus);
            tokio::spawn(async move {
                let mut status_stream = Box::pin(shared.client.dataspace().stream_tasks());
                while let Some(t) = status_stream.next().await {
                    bus.deliver(&t);
                }
            })
        };

        let mut handles = Vec::with_capacity(workers as usize);
        for w in 0..workers {
            let shared = Arc::clone(&self.shared);
            let bus = Arc::clone(&bus);
            let seed = shared.cfg.seed.wrapping_add(u64::from(w) + 1);
            handles.push(tokio::spawn(async move {
                let mut gen = crate::generator::WorkloadGenerator::new(crate::regimes::LEVE, seed);
                while Instant::now() < phase_end
                    && !shared.deadline_reached()
                    && !shared.cancelled()
                {
                    shared.counters.submitted.fetch_add(1, Ordering::Relaxed);
                    let prompt = gen.generate_prompt();
                    let prompt_tokens = prompt.split_whitespace().count() as u32;
                    let task = shared.make_task(&prompt, PRIORITY_NORMAL, false, 50);
                    let started_ns = now_ns();
                    let t0 = Instant::now();
                    let mut events = bus.subscribe(&task.task_id);
                    let (outcome, terminal) = submit_observed_shared(
                        &shared,
                        task.clone(),
                        &mut events,
                        StreamCountMode::RoutedBus,
                    )
                    .await;
                    let finished_ns = now_ns();
                    bus.unsubscribe(&task.task_id);
                    let mut rec = shared.base_record(
                        &task,
                        terminal.as_ref(),
                        RecordMeta {
                            started_ns,
                            finished_ns,
                            prompt_tokens,
                            qos_audit: (None, None, None),
                            arrival_lag_ms: None,
                            queue_depth: None,
                        },
                    );
                    BenchmarkDriver::finish_record(&mut rec, &outcome, t0);
                    shared.record(rec).await;
                }
            }));
        }
        for h in handles {
            let _ = h.await;
        }
        pump.abort();
        let snap = bus.snapshot();
        if snap.box_full > 0 || snap.box_closed > 0 {
            tracing::warn!(
                box_full = snap.box_full,
                box_closed = snap.box_closed,
                no_subscriber = snap.no_subscriber,
                "tasks-reader shared: amostras de status nao roteadas"
            );
        }
    }

    async fn priority_loop(&self, background_rps: f64, n_injections: u32) {
        let shared = Arc::clone(&self.shared);
        let bg = tokio::spawn(async move {
            let mut gen =
                crate::generator::WorkloadGenerator::new(crate::regimes::LEVE, shared.cfg.seed);
            let mut rng = Rng::new(shared.cfg.seed ^ 0x0B6C_41A0);
            let mut status_stream = Box::pin(shared.client.dataspace().stream_tasks());
            while !shared.deadline_reached() && !shared.cancelled() {
                let ia = rng.exponential(background_rps);
                tokio::time::sleep(Duration::from_secs_f64(ia)).await;
                if shared.deadline_reached() || shared.cancelled() {
                    break;
                }
                shared.counters.submitted.fetch_add(1, Ordering::Relaxed);
                let prompt = gen.generate_prompt();
                let prompt_tokens = prompt.split_whitespace().count() as u32;
                let task = shared.make_task(&prompt, PRIORITY_NORMAL, false, 1);
                let started_ns = now_ns();
                let t0 = Instant::now();
                let (outcome, terminal) = submit_observed_shared(
                    &shared,
                    task.clone(),
                    &mut status_stream,
                    StreamCountMode::DirectReader,
                )
                .await;
                let finished_ns = now_ns();
                let mut rec = shared.base_record(
                    &task,
                    terminal.as_ref(),
                    RecordMeta {
                        started_ns,
                        finished_ns,
                        prompt_tokens,
                        qos_audit: (None, None, None),
                        arrival_lag_ms: None,
                        queue_depth: None,
                    },
                );
                rec.load_level = "background_normal".into();
                BenchmarkDriver::finish_record(&mut rec, &outcome, t0);
                shared.record(rec).await;
            }
        });

        let inject_interval = (self.shared.duration_s / f64::from(n_injections)).max(0.1);
        let mut gen = crate::generator::WorkloadGenerator::new(
            crate::regimes::LEVE,
            self.shared.cfg.seed.wrapping_add(1),
        );
        let mut status_stream = Box::pin(self.shared.client.dataspace().stream_tasks());
        for _ in 0..n_injections {
            tokio::time::sleep(Duration::from_secs_f64(inject_interval)).await;
            if self.shared.deadline_reached() || self.shared.cancelled() {
                break;
            }
            self.shared
                .counters
                .submitted
                .fetch_add(1, Ordering::Relaxed);
            let prompt = gen.generate_prompt();
            let prompt_tokens = prompt.split_whitespace().count() as u32;
            let task = self.shared.make_task(&prompt, PRIORITY_HIGH, false, 1);
            let started_ns = now_ns();
            let t0 = Instant::now();
            let (outcome, terminal) = self
                .submit_observed(
                    task.clone(),
                    &mut status_stream,
                    StreamCountMode::DirectReader,
                )
                .await;
            let finished_ns = now_ns();
            let mut rec = self.shared.base_record(
                &task,
                terminal.as_ref(),
                RecordMeta {
                    started_ns,
                    finished_ns,
                    prompt_tokens,
                    qos_audit: (None, None, None),
                    arrival_lag_ms: None,
                    queue_depth: None,
                },
            );
            rec.load_level = "injection_high".into();
            Self::finish_record(&mut rec, &outcome, t0);
            self.shared.record(rec).await;
        }

        bg.abort();
    }
}

/// Uma request em streaming (E5 e E2 `--e2-observe stream`): usa
/// [`StreamTimingTracker`] para isolar a tentativa vencedora e atribuir
/// `finished_at_ns` ao evento terminal real (nunca ao instante pré-submissão).
async fn one_stream_core(shared: &Shared, input: StreamRequestInput<'_>) {
    let task = shared.make_task(input.prompt, input.priority, true, input.max_tokens);
    let started_ns = now_ns();
    let t0 = Instant::now();
    let mut tracker = StreamTimingTracker::new(t0);
    let mut stream = shared.client.submit_stream(task.clone());
    let mut failed: Option<(RequestStatus, Option<String>)> = None;

    while let Some(item) = stream.next().await {
        match item {
            Ok(chunk) => {
                tracker.observe_chunk(chunk.seq_num, chunk.is_final, Instant::now(), now_ns());
            }
            Err(e) => {
                let st = classify_client_error(&e);
                let msg = (st != RequestStatus::Timeout).then(|| e.to_string());
                failed = Some((st, msg));
                break;
            }
        }
    }

    let terminal_at = Instant::now();
    let terminal_at_ns = now_ns();
    let timing = tracker.finish(failed.is_some(), terminal_at, terminal_at_ns);
    let mut rec = shared.base_record(
        &task,
        None,
        RecordMeta {
            started_ns,
            finished_ns: timing.finished_at_ns,
            prompt_tokens: input.prompt_tokens,
            qos_audit: input.qos_audit,
            arrival_lag_ms: input.arrival_lag_ms,
            queue_depth: input.queue_depth,
        },
    );
    rec.latency_ms = timing.latency_ms;
    rec.ttfc_ms = timing.ttfc_ms;
    rec.icl_mean_ms = timing.icl_mean_ms;
    rec.n_chunks = Some(timing.n_chunks);
    rec.terminal_retry_count = timing.terminal_retry_count;

    match failed {
        Some((status, msg)) => {
            rec.status = status;
            rec.error_message = msg;
        }
        None if timing.ended_final => {
            rec.status = RequestStatus::Ok;
        }
        None => {
            rec.status = RequestStatus::StreamEnded;
            rec.error_message = Some("stream_end_sem_final".into());
        }
    }
    shared.record(rec).await;
}

/// Núcleo de `submit_observed`: recebe stream já criado pelo chamador.
/// `count_mode` impede dupla contagem entre bomba e consumidor no modo `shared`.
async fn submit_observed_shared<S>(
    shared: &Shared,
    task: Task,
    status_stream: &mut S,
    count_mode: StreamCountMode,
) -> (Result<(), ClientError>, Option<Task>)
where
    S: Stream<Item = Arc<Task>> + Unpin,
{
    let task_id = task.task_id.clone();
    let dataspace = shared.client.dataspace();
    if let Err(e) = dataspace.write_task(task).await {
        return (Err(ClientError::DdsError(e.to_string())), None);
    }
    let deadline = tokio::time::Instant::from_std(
        Instant::now() + Duration::from_millis(shared.cfg.timeout_ms),
    );
    let timeout = tokio::time::sleep_until(deadline);
    tokio::pin!(timeout);
    loop {
        tokio::select! {
            st = status_stream.next() => {
                let Some(t) = st else {
                    return (Err(ClientError::EventChannelClosed("Tasks")), None);
                };
                match count_mode {
                    StreamCountMode::DirectReader => shared.counters.bus.record_direct_sample(),
                    StreamCountMode::RoutedBus => shared.counters.bus.record_bus_consumed(),
                }
                if t.task_id != task_id { continue; }
                match t.status {
                    STATUS_DONE => return (Ok(()), Some((*t).clone())),
                    STATUS_FAILED => {
                        return (Err(ClientError::TaskFailed(t.finish_reason.clone())), Some((*t).clone()));
                    }
                    _ => continue,
                }
            }
            _ = &mut timeout => {
                return (Err(ClientError::Timeout(task_id)), None);
            }
        }
    }
}

/// Braços de QoS disponíveis para varrer em E4 (baselines incluídos).
pub fn available_arms() -> [&'static str; 9] {
    [
        "static",
        "zadeh",
        "fcm",
        "fcm-dhl",
        "nfcm",
        "fixed_rules",
        "mamdani",
        "ucb1",
        "sw_ucb",
    ]
}

#[cfg(test)]
mod sigint_policy_tests {
    use super::sigint_policy;
    use std::cell::Cell;

    fn signals(n: u32) -> impl FnMut() -> std::future::Ready<bool> {
        let seen = Cell::new(0u32);
        move || {
            seen.set(seen.get() + 1);
            std::future::ready(seen.get() <= n)
        }
    }

    fn bump(cell: &Cell<u32>) {
        cell.set(cell.get() + 1);
    }

    #[tokio::test]
    async fn primeiro_sinal_cancela_e_o_segundo_sai() {
        let (first, second) = (Cell::new(0u32), Cell::new(0u32));
        sigint_policy(
            signals(3),
            || {
                bump(&first);
                async {}
            },
            || {
                bump(&second);
                async {}
            },
        )
        .await;
        assert_eq!((first.get(), second.get()), (1, 1));
    }

    #[tokio::test]
    async fn um_sinal_so_cancela_e_o_fim_do_handler_encerra_a_politica() {
        let (first, second) = (Cell::new(0u32), Cell::new(0u32));
        sigint_policy(
            signals(1),
            || {
                bump(&first);
                async {}
            },
            || {
                bump(&second);
                async {}
            },
        )
        .await;
        assert_eq!((first.get(), second.get()), (1, 0));
    }

    #[tokio::test]
    async fn handler_que_falha_nao_faz_nada() {
        let (first, second) = (Cell::new(0u32), Cell::new(0u32));
        sigint_policy(
            signals(0),
            || {
                bump(&first);
                async {}
            },
            || {
                bump(&second);
                async {}
            },
        )
        .await;
        assert_eq!((first.get(), second.get()), (0, 0));
    }
}
