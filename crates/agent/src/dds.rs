//! Runtime DDS do agente (T-202/T-203/T-204/T-206).
//!
//! - Claim loop: assina `Tasks`, filtra elegíveis, claim otimista (ASSIGNED),
//!   confirma ownership via readback após a janela de propagação.
//! - Processa tasks em tasks tokio (slots limitados por `AgentStatus`).
//! - Publica `TaskOutput` pelo pool MPMC do DataSpace.
//! - Heartbeat dedicado: `AgentState` a cada 5 s (Liveliness ManualByTopic, lease 10 s).

use crate::claim::{self, ClaimConfig};
use crate::engine::{Chunk, Engine, EngineError, InferRequest};
use crate::heartbeat::SlotGuard;
use crate::tool_loop::{
    classify_tool_call, ToolCallState, ToolExecutor, ToolLoopConfig, ToolSpec, TurnContext,
    TurnModel,
};
use crate::{Agent, AgentConfig};
use anyhow::Result;
use dashmap::DashMap;
use dds_contract::generated::dds_llm_orchestrator::{Task, TaskOutput, ToolCallRequest};
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::writer_pool::{WriteRequest, WriterPool};
use dds_dataspace::DataSpace;
use futures_util::StreamExt;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Semaphore;

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}

/// O que uma iteração da republicação do terminal deve fazer (T-914-12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Republish {
    /// Terminal de outro dono no mesh: encerrar.
    Stop,
    /// Terminal deste agente no mesh, e a chave já saiu do cache local sob
    /// pressão: não reescrever. A reescrita recriaria a chave no cache e
    /// evictaria outra terminal, sem mudar o que o mesh já mostra — era por
    /// isso que `tasks_evicted` passava do número de tarefas (achado da
    /// T-914-08b, `REPORT.md` §2.9). Se o writer morrer depois, a leitura
    /// seguinte não acha a task no mesh e a reescrita acontece.
    Skip,
    /// Reescrever o terminal.
    Rewrite,
}

/// Regra pura da republicação: `mesh` é a releitura da task, `own_agent` é o
/// dono da tentativa que este agente publicou, `cached` diz se a chave ainda
/// está no cache local.
fn republish_decision(mesh: Option<&Task>, own_agent: &str, cached: bool) -> Republish {
    let Some(current) = mesh else {
        return Republish::Rewrite;
    };
    let terminal = current.status == 3 || current.status == 4;
    if terminal && current.assigned_agent != own_agent {
        return Republish::Stop;
    }
    if terminal && !cached {
        return Republish::Skip;
    }
    Republish::Rewrite
}

/// Janela de propagação para a confirmação de ownership (readback).
/// O-2: parametrizável por env (AGENT_CONFIRM_DELAY_MS). Default 50 ms desde
/// O-2: a segurança contra dupla-execução vem da REVALIDAÇÃO pré-claim no
/// mesh (read_task_mesh), não da janela — a janela só arbitra claims
/// SIMULTÂNEOS (propagação ao RHC é escala de ms). Default histórico: 250 ms
/// (medido com revalidação no mesh: 50 ms → 0 duplas/300 e p50 −51% sob
/// rajada 100-concorrente; ver specs/905-otimizacao/o2/).
fn confirm_delay() -> Duration {
    static V: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        Duration::from_millis(
            std::env::var("AGENT_CONFIRM_DELAY_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(50),
        )
    })
}

/// Modo de claim (Fase 916): `hrw` (default, HRW descentralizado + fast-confirm)
/// ou `legacy` (janela fixa de 50 ms para reprodução/ablação da Fase 915).
fn claim_mode() -> claim::ClaimMode {
    static V: std::sync::OnceLock<claim::ClaimMode> = std::sync::OnceLock::new();
    *V.get_or_init(|| match std::env::var("AGENT_CLAIM_MODE").ok().as_deref() {
        Some("legacy") | Some("LEGACY") => claim::ClaimMode::Legacy,
        _ => claim::ClaimMode::HrwFast,
    })
}

/// Janela curta de confirmação do dono preferencial HRW Rank 0 em topologia
/// estável sem espera de slot (default 8 ms; 0 = readback imediato). Em mudança
/// de topologia recente (< 2 s), sob jitter adversário ou quando houve espera
/// por slot (`slot_wait >= 2 ms`), sobe automaticamente para `confirm_delay()`.
fn hrw_confirm_delay() -> Duration {
    static V: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        Duration::from_millis(
            std::env::var("AGENT_HRW_CONFIRM_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(8),
        )
    })
}

/// Passo de recuo dos backups HRW (Rank r >= 1 aguarda min(step * r, 75) ms).
fn hrw_backup_step_ms() -> u64 {
    static V: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        std::env::var("AGENT_HRW_BACKUP_STEP_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(25)
    })
}

/// Teto de auto-requeue rápido em falha lógica retentável antes de emitir
/// `FAILED` terminal (Fase 916 / EXT4; `0` desliga).
fn fast_requeue_max_retries() -> u32 {
    static V: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        std::env::var("AGENT_FAST_REQUEUE_MAX_RETRIES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1)
    })
}

/// Opt-in (T-914-17): emite um evento `claim_phases` por início de execução
/// confirmado com as 6 fases monotônicas separadas. Sem a variável não loga.
fn claim_phases_log_enabled() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("AGENT_CLAIM_PHASES_LOG").ok().as_deref() == Some("1"))
}

/// Opt-in (EXT1 / Bloco 0): grava decomposição monotônica por estágio em JSONL
/// quando `TESE_STAGE_TIMING_JSONL` está definida (default: `None`, custo zero).
fn stage_timing_trace() -> Option<&'static orch_common::TraceFile> {
    static V: std::sync::OnceLock<Option<orch_common::TraceFile>> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        let path = std::env::var("TESE_STAGE_TIMING_JSONL").ok()?;
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return None;
        }
        match orch_common::TraceFile::append(trimmed) {
            Ok(tf) => Some(tf),
            Err(e) => {
                tracing::warn!(path = trimmed, error = %e, "TESE_STAGE_TIMING_JSONL falhou ao abrir");
                None
            }
        }
    })
    .as_ref()
}

/// Opt-in (EXT4 Cenário 1 / Bloco 0): falha lógica determinística na 1ª tentativa
/// (`retry_count == 0`) quando `task_id` ou `messages_json` contém o marcador.
fn inject_logical_fail_stage() -> Option<&'static str> {
    static V: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        std::env::var("TESE_INJECT_LOGICAL_FAIL_STAGE")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    })
    .as_deref()
}

/// Cache de `AGENT_ENSURE_TERMINAL` (evita lock/alocação de `std::env::var` por task).
fn ensure_terminal_enabled() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("AGENT_ENSURE_TERMINAL").as_deref() != Ok("0"))
}

/// Sequências emitidas por uma task, em representação compacta (Fase 919 A2):
/// zero alocação de heap no caso comum (chunks contíguos `start..start+count`).
#[derive(Debug, Clone, PartialEq, Eq)]
enum EmittedSeqs {
    Empty,
    Contiguous { start: u32, count: u32 },
    Sparse(Vec<u32>),
}

impl EmittedSeqs {
    fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    fn push(&mut self, seq: u32) {
        match self {
            Self::Empty => {
                *self = Self::Contiguous {
                    start: seq,
                    count: 1,
                };
            }
            Self::Contiguous { start, count } => {
                if let Some(expected) = start.checked_add(*count) {
                    if seq == expected {
                        *count += 1;
                        return;
                    }
                }
                let mut v = Vec::with_capacity((*count as usize).saturating_add(1));
                for i in 0..*count {
                    v.push(*start + i);
                }
                v.push(seq);
                *self = Self::Sparse(v);
            }
            Self::Sparse(v) => v.push(seq),
        }
    }

    fn into_vec(self) -> Vec<u32> {
        match self {
            Self::Empty => Vec::new(),
            Self::Contiguous { start, count } => (start..start.saturating_add(count)).collect(),
            Self::Sparse(v) => v,
        }
    }
}

/// Métricas atômicas da roda única de manutenção pós-terminal (Fase 919 A2).
#[derive(Debug, Default)]
struct RepublishMetrics {
    active_entries: AtomicU64,
    enqueued_total: AtomicU64,
    decisions_stop: AtomicU64,
    decisions_skip: AtomicU64,
    decisions_rewrite: AtomicU64,
    dispose_submitted: AtomicU64,
    dispose_rejected: AtomicU64,
}

/// Snapshot imutável das métricas da roda de manutenção pós-terminal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RepublishMetricsSnapshot {
    pub active_entries: u64,
    pub enqueued_total: u64,
    pub decisions_stop: u64,
    pub decisions_skip: u64,
    pub decisions_rewrite: u64,
    pub dispose_submitted: u64,
    pub dispose_rejected: u64,
}

impl RepublishMetrics {
    fn snapshot(&self) -> RepublishMetricsSnapshot {
        RepublishMetricsSnapshot {
            active_entries: self.active_entries.load(Ordering::Relaxed),
            enqueued_total: self.enqueued_total.load(Ordering::Relaxed),
            decisions_stop: self.decisions_stop.load(Ordering::Relaxed),
            decisions_skip: self.decisions_skip.load(Ordering::Relaxed),
            decisions_rewrite: self.decisions_rewrite.load(Ordering::Relaxed),
            dispose_submitted: self.dispose_submitted.load(Ordering::Relaxed),
            dispose_rejected: self.dispose_rejected.load(Ordering::Relaxed),
        }
    }
}

struct TerminalJob {
    task: Task,
    emitted_seqs: EmittedSeqs,
    claimed_at: Instant,
    ensure_terminal: bool,
    dispose_after: Option<Duration>,
}

struct TerminalEntry {
    task: Task,
    emitted_seqs: EmittedSeqs,
    republish_deadline: Instant,
    dispose_deadline: Option<Instant>,
    attempts: u32,
    skipped: u32,
}

const WHEEL_EV_REPUBLISH: u8 = 0;
const WHEEL_EV_DISPOSE: u8 = 1;
/// Coalescência de 10 ms nos disparos da roda: limita acordadas a <= 100/s.
const WHEEL_COALESCE: Duration = Duration::from_millis(10);

struct WheelTxGuard<'a> {
    slot: &'a std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<TerminalJob>>>,
}

impl Drop for WheelTxGuard<'_> {
    fn drop(&mut self) {
        let mut g = self
            .slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *g = None;
    }
}

/// Atraso de limpeza WHC `TransientLocal` após terminalidade (Fase 914 / Bloco 0).
/// `0` desliga o dispose/unregister no agente; default 12 000 ms (após a janela
/// de republicação terminal).
fn task_dispose_after() -> Option<Duration> {
    static V: std::sync::OnceLock<Option<Duration>> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        let ms = std::env::var("TESE_TASK_DISPOSE_AFTER_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(12_000);
        if ms == 0 {
            None
        } else {
            Some(Duration::from_millis(ms))
        }
    })
}

/// Opt-in (T-914-17): atraso variável controlado na aplicação (0..=max_ms)
/// antes de escrever `ASSIGNED`, para testar disputa assíncrona entre agentes.
fn claim_jitter_max_ms() -> u64 {
    static V: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        std::env::var("AGENT_CLAIM_JITTER_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    })
}

/// Semente monotônica passada do confirm do claim ao `process_and_publish` (T-914-17).
struct ClaimPhaseSeed {
    slot_wait_ns: u64,
    write_assigned_ns: u64,
    confirm_delay_ns: u64,
    readback_ns: u64,
    readback_polls: u32,
    assigned_monotonic: Instant,
    confirmed_at: Instant,
    exec_seq: u64,
}
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(10);

/// Timeout do ack do write final de TaskOutput (RUST-PROTO-005): se o pool
/// não confirmar o `dds_write` do chunk final nesse prazo, a task vai para
/// FAILED com causa observável em vez de DONE sem saída final.
const FINAL_WRITE_ACK_TIMEOUT: Duration = Duration::from_secs(10);
/// T-914-10: depois do ack do final, quanto esperar os chunks NÃO finais
/// saírem do pool. Eles foram enfileirados antes do final e só ficam para trás
/// sob retry transiente (<= 1+2+4+8 ms) ou backpressure pesada na fila. Sem
/// dreno não há DONE: estourado o prazo, a task vai a FAILED.
const NON_FINAL_DRAIN_TIMEOUT: Duration = Duration::from_secs(10);

/// Prazo do ack do chunk final: 10 s, ou `AGENT_FINAL_WRITE_ACK_TIMEOUT_MS`
/// quando definido (experimento de backpressure do P1-10).
fn final_write_ack_timeout() -> Duration {
    std::env::var("AGENT_FINAL_WRITE_ACK_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|ms| *ms > 0)
        .map(Duration::from_millis)
        .unwrap_or(FINAL_WRITE_ACK_TIMEOUT)
}

/// Prazo do dreno dos chunks não finais: 10 s, ou
/// `AGENT_NON_FINAL_DRAIN_TIMEOUT_MS` quando definido (T-914-10).
fn non_final_drain_timeout() -> Duration {
    std::env::var("AGENT_NON_FINAL_DRAIN_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|ms| *ms > 0)
        .map(Duration::from_millis)
        .unwrap_or(NON_FINAL_DRAIN_TIMEOUT)
}

/// Período opt-in de um diagnóstico periódico (REQ-914-01, fase 914): os
/// milissegundos da variável dada. Sem a variável (ou com valor inválido) o
/// período é de um dia — o tique nunca chega numa corrida, e nada é logado.
fn stats_period_from_env(var: &str) -> Duration {
    std::env::var(var)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|ms| *ms > 0)
        .map(Duration::from_millis)
        .unwrap_or(Duration::from_secs(86_400))
}

/// Item enfileirado para claim (RUST-CLAIM-012): carrega o instante de
/// enfileiramento para medir tempo de fila e detectar task vencida enquanto
/// aguardava capacidade.
struct QueuedClaim {
    task: Arc<Task>,
    enqueued_at: Instant,
}

/// Runtime do agente sobre o DataSpace real.
pub struct AgentDds {
    agent: Agent,
    dataspace: Arc<DataSpace>,
    writer_pool: Arc<WriterPool>,
    claim_permits: Arc<Semaphore>,
    /// T-900-M3-02: barreira adaptativa OPT-IN (`--adaptive`); `None` = o
    /// caminho legado roda intocado (REQ-900-012: EXP1b/EXP4 preservados).
    adaptive: Option<Arc<crate::adaptive::AdaptiveBarrier>>,
    /// T-900 (V06): tasks laya1- que chegaram ANTES de Plan/State (barreira
    /// incompleta) — re-checadas pelo sweeper até completar ou vencer.
    deferred: std::sync::Mutex<Vec<dds_contract::generated::dds_llm_orchestrator::Task>>,
    /// M3: coalescência de deltas do streaming (`None` = um chunk por delta,
    /// comportamento histórico).
    coalescing: Option<crate::coalesce::CoalescingConfig>,
    /// Loop de ferramentas (function calling) OPT-IN; `None` = caminho
    /// histórico de streaming, intocado.
    tools: std::sync::OnceLock<ToolRuntime>,
    /// P2 (review de 2026-12-18): quanto [`run_until`](Self::run_until) espera
    /// as tentativas de claim em curso depois do sinal de desligamento.
    shutdown_grace: Duration,
    /// T-914-17: contagem bruta de inícios de execução confirmados (antes de
    /// qualquer deduplicação) e claims perdidos na arbitragem.
    exec_starts_total: std::sync::atomic::AtomicU64,
    claims_lost_total: std::sync::atomic::AtomicU64,
    /// Fase 916 (HRW): pares vivos observados em `AgentRegistry` (`agent_id` ->
    /// `(last_seen, slots_busy, slots_total)`) e instante da última mudança de
    /// topologia (guarda conservadora de 2 s em entrada/saída de agentes).
    live_peers: Arc<DashMap<String, (Instant, u32, u32)>>,
    last_topology_change: Arc<std::sync::Mutex<Instant>>,
    registry_echo_seen: std::sync::atomic::AtomicBool,
    /// Fase 919 A2 (Caminho C): canal para a roda única de manutenção terminal
    /// (substitui `tokio::spawn` por task em `spawn_terminal_republish_and_cleanup`).
    terminal_wheel_tx: std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<TerminalJob>>>,
    republish_metrics: Arc<RepublishMetrics>,
}

/// Resultado de um desligamento ([`AgentDds::run_until`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShutdownReport {
    /// Tentativas de claim que terminaram (antes do sinal ou na carência).
    pub finished: u32,
    /// Tentativas de claim que entraram em pânico. Antes o `JoinHandle` era
    /// descartado e o erro sumia sem deixar rastro.
    pub panicked: u32,
    /// Tentativas ainda em curso quando a carência acabou — abortadas. A task
    /// fica `ASSIGNED`/`RUNNING` e a recuperação é do reaper do orquestrador.
    pub aborted: u32,
    /// Quanto o desligamento esperou as tentativas em curso.
    pub waited: Duration,
}

/// Runtime de ferramentas do agente: modelo de turno, executor e specs.
pub struct ToolRuntime {
    pub model: Arc<dyn TurnModel>,
    pub executor: Arc<dyn ToolExecutor>,
    pub cfg: ToolLoopConfig,
    pub specs: Vec<ToolSpec>,
}

type ToolPendingMap = Arc<DashMap<String, tokio::sync::oneshot::Sender<ToolCallState>>>;

struct ToolPendingGuard {
    pending: ToolPendingMap,
    call_id: String,
}

impl Drop for ToolPendingGuard {
    fn drop(&mut self) {
        self.pending.remove(&self.call_id);
    }
}

/// Executor de ferramentas sobre o barramento: publica `ToolCall.Request`
/// (SEM ownership) e aguarda o estado terminal via stream orientado a eventos
/// (`SharedWaitSet`, sem polling fixo de 50 ms).
pub struct DdsToolExecutor {
    space: Arc<DataSpace>,
    requester_id: String,
    timeout: Duration,
    pending: ToolPendingMap,
    watcher: tokio::task::JoinHandle<()>,
    telemetry: Option<Arc<orch_common::TraceFile>>,
}

impl Drop for DdsToolExecutor {
    fn drop(&mut self) {
        self.watcher.abort();
    }
}

impl DdsToolExecutor {
    pub fn new(
        space: Arc<DataSpace>,
        requester_id: String,
        timeout: Duration,
        telemetry: Option<Arc<orch_common::TraceFile>>,
    ) -> Self {
        let pending: ToolPendingMap = Arc::new(DashMap::new());
        let watcher_pending = Arc::clone(&pending);
        let mut stream = space.subscribe_tool_calls();
        let watcher = tokio::spawn(async move {
            while let Some(call) = stream.next().await {
                let state = classify_tool_call(&call);
                if !matches!(state, ToolCallState::Pending | ToolCallState::Executing) {
                    if let Some((_, tx)) = watcher_pending.remove(&call.call_id) {
                        let _ = tx.send(state);
                    }
                }
            }
        });
        Self {
            space,
            requester_id,
            timeout,
            pending,
            watcher,
            telemetry,
        }
    }

    /// Uma linha JSONL por chamada (allowlist: sem argumentos e sem resultado).
    fn record(
        &self,
        call_id: &str,
        tool_name: &str,
        ok: bool,
        duration_ms: u64,
        error: Option<&str>,
    ) {
        let Some(trace) = &self.telemetry else { return };
        let line = serde_json::json!({
            "event": "tool_call",
            "source": "agent",
            "ts_unix_ns": now_ns(),
            "call_id": call_id,
            "tool_name": tool_name,
            "ok": ok,
            "duration_ms": duration_ms,
            "error": error,
        });
        // A escrita é da thread do `TraceFile`: nunca bloqueia este worker.
        trace.write_json(&line);
    }
}

impl ToolExecutor for DdsToolExecutor {
    fn call<'a>(
        &'a self,
        call_id: &'a str,
        tool_name: &'a str,
        arguments_json: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send + 'a>>
    {
        Box::pin(async move {
            let started = Instant::now();
            let call = ToolCallRequest {
                call_id: call_id.to_string(),
                request_id: call_id.to_string(),
                requester_id: self.requester_id.clone(),
                tool_name: tool_name.to_string(),
                arguments_json: arguments_json.to_string(),
                security_level: 0, // PUBLIC
                status: 0,         // PENDING
                ..ToolCallRequest::default()
            };
            let (tx, rx) = tokio::sync::oneshot::channel();
            self.pending.insert(call_id.to_string(), tx);
            let _guard = ToolPendingGuard {
                pending: Arc::clone(&self.pending),
                call_id: call_id.to_string(),
            };

            if let Err(e) = self.space.write_tool_call_without_ownership(call).await {
                let msg = format!("falha ao publicar ToolCall.Request: {e}");
                self.record(
                    call_id,
                    tool_name,
                    false,
                    started.elapsed().as_millis() as u64,
                    Some(&msg),
                );
                return Err(msg);
            }

            // Checagem rápida pós-write: cobre caso raro em que a instância já
            // estava terminal no RHC (reentrega/cache TransientLocal) antes do
            // stream disparar.
            let terminal = match self.space.read_tool_call_mesh(call_id) {
                Ok(Some(current)) => match classify_tool_call(&current) {
                    ToolCallState::Pending | ToolCallState::Executing => None,
                    done => Some(done),
                },
                Ok(None) => None,
                Err(e) => {
                    let msg = format!("falha ao ler ToolCall.Request: {e}");
                    self.record(
                        call_id,
                        tool_name,
                        false,
                        started.elapsed().as_millis() as u64,
                        Some(&msg),
                    );
                    return Err(msg);
                }
            };

            let state = match terminal {
                Some(done) => done,
                None => match tokio::time::timeout(self.timeout, rx).await {
                    Ok(Ok(done)) => done,
                    Ok(Err(_)) => {
                        let msg = format!("watcher de ToolCall.Request encerrado para {tool_name}");
                        self.record(
                            call_id,
                            tool_name,
                            false,
                            started.elapsed().as_millis() as u64,
                            Some(&msg),
                        );
                        return Err(msg);
                    }
                    Err(_) => {
                        let msg = format!(
                            "timeout de {} ms aguardando resultado de {tool_name}",
                            self.timeout.as_millis()
                        );
                        self.record(
                            call_id,
                            tool_name,
                            false,
                            started.elapsed().as_millis() as u64,
                            Some(&msg),
                        );
                        return Err(msg);
                    }
                },
            };

            match state {
                ToolCallState::Completed(result) => {
                    self.record(
                        call_id,
                        tool_name,
                        true,
                        started.elapsed().as_millis() as u64,
                        None,
                    );
                    Ok(result)
                }
                ToolCallState::Denied(msg) => {
                    let msg = format!("negado: {msg}");
                    self.record(
                        call_id,
                        tool_name,
                        false,
                        started.elapsed().as_millis() as u64,
                        Some(&msg),
                    );
                    Err(msg)
                }
                ToolCallState::Failed(msg) => {
                    self.record(
                        call_id,
                        tool_name,
                        false,
                        started.elapsed().as_millis() as u64,
                        Some(&msg),
                    );
                    Err(msg)
                }
                ToolCallState::Pending | ToolCallState::Executing => unreachable!(),
            }
        })
    }
}

impl AgentDds {
    /// Sobe o runtime: DataSpace com strength de agente + pool de writers.
    pub fn new(config: AgentConfig) -> Result<Self> {
        anyhow::ensure!(config.slots > 0, "agent precisa ter ao menos um slot");
        let dataspace = DataSpace::new(config.dds_domain, DataSpace::STRENGTH_AGENT)?;
        Self::build(config, dataspace)
    }

    #[cfg(feature = "security")]
    pub fn new_with_security(
        config: AgentConfig,
        security: Option<dds_dataspace::SecurityConfig>,
    ) -> Result<Self> {
        anyhow::ensure!(config.slots > 0, "agent precisa ter ao menos um slot");
        let dataspace = DataSpace::new_with_profile_and_security(
            config.dds_domain,
            DataSpace::STRENGTH_AGENT,
            None,
            security,
        )?;
        Self::build(config, dataspace)
    }

    fn build(config: AgentConfig, dataspace: DataSpace) -> Result<Self> {
        let writer_pool = dataspace.new_writer_pool(2, 4096)?;
        let live_peers = Arc::new(DashMap::new());
        live_peers.insert(config.agent_id.clone(), (Instant::now(), 0, config.slots));
        Ok(Self {
            claim_permits: Arc::new(Semaphore::new(config.slots as usize)),
            agent: Agent::new(config),
            dataspace: Arc::new(dataspace),
            writer_pool: Arc::new(writer_pool),
            adaptive: None,
            deferred: std::sync::Mutex::new(Vec::new()),
            coalescing: None,
            tools: std::sync::OnceLock::new(),
            shutdown_grace: Self::DEFAULT_SHUTDOWN_GRACE,
            exec_starts_total: std::sync::atomic::AtomicU64::new(0),
            claims_lost_total: std::sync::atomic::AtomicU64::new(0),
            live_peers,
            last_topology_change: Arc::new(std::sync::Mutex::new(Instant::now())),
            registry_echo_seen: std::sync::atomic::AtomicBool::new(false),
            terminal_wheel_tx: std::sync::Mutex::new(None),
            republish_metrics: Arc::new(RepublishMetrics::default()),
        })
    }

    fn record_topology_change(&self) {
        let mut guard = self
            .last_topology_change
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Instant::now();
    }

    fn topology_stable_for(&self, min_age: Duration) -> bool {
        let guard = self
            .last_topology_change
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.elapsed() >= min_age
    }

    /// Fast-path sem alocações nem escrita em DashMap quando só este agente
    /// está vivo; em topologia multi-agente delega para `live_peers_snapshot`
    /// + `claim::hrw_rank`.
    fn hrw_rank_self(&self, task_id: &str, retry_count: u32) -> (usize, usize) {
        if self.live_peers.len() <= 1 {
            return (0, 1);
        }
        let peers = self.live_peers_snapshot();
        claim::hrw_rank(&self.agent.config.agent_id, task_id, retry_count, &peers)
    }

    /// Snapshot das métricas da roda única de manutenção pós-terminal.
    pub fn republish_metrics(&self) -> RepublishMetricsSnapshot {
        self.republish_metrics.snapshot()
    }

    /// Snapshot fresco (≤ 12 s) dos agentes vivos observados em `AgentRegistry`
    /// para ranqueamento HRW descentralizado. Sempre inclui o próprio agente.
    fn live_peers_snapshot(&self) -> Vec<(String, u32, u32)> {
        const PEER_TTL: Duration = Duration::from_secs(12);
        let own_id = &self.agent.config.agent_id;
        let own_busy = self
            .agent
            .status()
            .slots_busy
            .load(std::sync::atomic::Ordering::Relaxed);
        let own_total = self.agent.config.slots;
        if let Some(mut entry) = self.live_peers.get_mut(own_id) {
            *entry.value_mut() = (Instant::now(), own_busy, own_total);
        } else {
            self.live_peers
                .insert(own_id.clone(), (Instant::now(), own_busy, own_total));
        }

        let mut stale_ids = Vec::new();
        let mut out = Vec::with_capacity(self.live_peers.len());
        for entry in self.live_peers.iter() {
            let (seen, busy, total) = *entry.value();
            if entry.key() != own_id && seen.elapsed() > PEER_TTL {
                stale_ids.push(entry.key().clone());
            } else {
                let free = total.saturating_sub(busy);
                out.push((entry.key().clone(), free, total.max(1)));
            }
        }
        if !stale_ids.is_empty() {
            for id in stale_ids {
                self.live_peers.remove(&id);
            }
            self.record_topology_change();
        }
        out
    }

    /// T-914-17: total bruto de inícios de execução confirmados neste processo
    /// (antes de qualquer deduplicação de saída).
    pub fn exec_starts_total(&self) -> u64 {
        self.exec_starts_total
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// T-914-17: total de claims perdidos na arbitragem de ownership.
    pub fn claims_lost_total(&self) -> u64 {
        self.claims_lost_total
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// T-900-M3-02: liga a barreira adaptativa (builder; sem isso o
    /// comportamento é 100% legado).
    pub fn with_adaptive(mut self, barrier: Arc<crate::adaptive::AdaptiveBarrier>) -> Self {
        self.adaptive = Some(barrier);
        self
    }

    pub fn adaptive(&self) -> Option<&Arc<crate::adaptive::AdaptiveBarrier>> {
        self.adaptive.as_ref()
    }

    /// M3: liga a coalescência de deltas (builder). Sem isso, um chunk por
    /// delta — comportamento histórico.
    pub fn with_coalescing(mut self, cfg: crate::coalesce::CoalescingConfig) -> Self {
        self.coalescing = Some(cfg);
        self
    }

    /// Carência padrão do desligamento ([`Self::with_shutdown_grace`]).
    pub const DEFAULT_SHUTDOWN_GRACE: Duration = Duration::from_secs(15);

    /// P2 (review de 2026-12-18): quanto [`run_until`](Self::run_until) espera
    /// as tentativas de claim em curso depois do sinal de desligamento
    /// (default [`Self::DEFAULT_SHUTDOWN_GRACE`]).
    pub fn with_shutdown_grace(mut self, grace: Duration) -> Self {
        self.shutdown_grace = grace;
        self
    }

    /// Liga o loop de ferramentas (opt-in, uma única vez por processo).
    pub fn set_tools(&self, rt: ToolRuntime) -> Result<()> {
        self.tools
            .set(rt)
            .map_err(|_| anyhow::anyhow!("tools ja configurado neste agente"))?;
        Ok(())
    }

    /// Conduz o laço de turnos com ferramentas de uma task e devolve o chunk
    /// final (a resposta consolidada) com os tokens somados de todos os turnos.
    async fn run_tool_turns(
        &self,
        rt: &ToolRuntime,
        task: &Task,
        request_id: &str,
    ) -> std::result::Result<Chunk, String> {
        let messages =
            crate::tool_loop::parse_conversation(&task.messages_json).map_err(|e| e.to_string())?;
        let defs: Vec<openrouter::ToolDefinition> =
            rt.specs.iter().map(|s| s.definition()).collect();
        let ctx = TurnContext {
            request_id: request_id.to_string(),
            model_name: task.model_name.clone(),
            temperature: task.temperature,
            max_tokens: task.max_tokens,
        };
        let outcome = crate::tool_loop::run_tool_loop(
            &*rt.model,
            &*rt.executor,
            &rt.cfg,
            &ctx,
            messages,
            &defs,
        )
        .await
        .map_err(|e| e.to_string())?;
        tracing::info!(
            task_id = %task.task_id,
            turns = outcome.turns,
            tool_calls = outcome.calls.len(),
            ok_calls = outcome.calls.iter().filter(|c| c.ok).count(),
            "loop de tools concluido"
        );
        Ok(Chunk {
            content: outcome.content,
            seq_num: 0,
            is_final: true,
            tokens_prompt: u32::try_from(outcome.prompt_tokens).unwrap_or(u32::MAX),
            tokens_completion: u32::try_from(outcome.completion_tokens).unwrap_or(u32::MAX),
        })
    }

    /// Filtro combinado: legado + barreira (se ativa). Usado ANTES do
    /// enfileiramento e REVALIDADO antes do write de ASSIGNED (RUST-CLAIM-012
    /// + janela de revogação M3-01).
    fn claim_eligible(
        this: &Self,
        task: &dds_contract::generated::dds_llm_orchestrator::Task,
        cfg: &ClaimConfig,
    ) -> bool {
        if !claim::is_eligible_with(task, cfg, |id| this.agent.is_claimed(id)) {
            return false;
        }
        match &this.adaptive {
            None => true,
            Some(barrier) => {
                // P1 (review PR#10): o `AgentState` autoritativo do PRÓPRIO
                // agente vem do cache do registry (tópico AgentRegistry,
                // alimentado pelos heartbeats) — antes `None` pulava as
                // checagens de saúde/slots/modelo da elegibilidade (M3-01).
                // Ausente no cache (janela de startup) mantém o comportamento
                // tolerante anterior (a barreira decide sem o registry).
                let own_state = this
                    .dataspace
                    .caches()
                    .read_agent(&cfg.agent_id)
                    .map(|a| (*a).clone());
                matches!(
                    barrier.check(task, own_state.as_ref(), &cfg.target_agent_prefix, now_ns(),),
                    crate::adaptive::AdaptiveDecision::Proceed
                        | crate::adaptive::AdaptiveDecision::Legacy
                )
            }
        }
    }

    pub fn agent(&self) -> &Agent {
        &self.agent
    }

    pub fn dataspace(&self) -> &Arc<DataSpace> {
        &self.dataspace
    }

    /// T-206: heartbeat dedicado — publica `AgentState` a cada 5 s.
    /// Não congela durante inferência longa (task tokio própria).
    ///
    /// T-820-09: `detect_vram`/`update_vram_usage` não tinham NENHUM chamador
    /// — VRAM publicada sempre 0. Detecção uma vez no boot e atualização de
    /// uso a cada ciclo, ambos via `spawn_blocking` (`Command::output` é
    /// bloqueante e não pode rodar direto no runtime async). Falha → log e
    /// mantém zeros/valor anterior (nunca derruba o heartbeat).
    pub fn spawn_heartbeat(self: &Arc<Self>, period: Duration) -> tokio::task::JoinHandle<()> {
        let ds = Arc::clone(&self.dataspace);
        let status = self.agent.status();
        tokio::spawn(async move {
            let boot = Arc::clone(&status);
            if let Err(e) = tokio::task::spawn_blocking(move || boot.detect_vram()).await {
                tracing::warn!(error = %e, "heartbeat: detecção de VRAM falhou (mantendo zeros)");
            }
            let mut interval = tokio::time::interval(period);
            loop {
                interval.tick().await;
                let cycle = Arc::clone(&status);
                if let Err(e) = tokio::task::spawn_blocking(move || cycle.update_vram_usage()).await
                {
                    tracing::debug!(
                        error = %e,
                        "heartbeat: atualização de VRAM falhou (mantendo valor anterior)"
                    );
                }
                if let Err(e) = ds.write_agent_state(status.to_dds()).await {
                    tracing::warn!(error = %e, "heartbeat: falha ao publicar AgentState");
                }
            }
        })
    }

    /// Guard da fila de tasks diferidas, recuperando o `Mutex` se estiver
    /// envenenado (P2 do review de 2026-12-18): com `expect("deferred")`, um
    /// pânico com o guard preso derrubava a ingestão E o sweeper de diferidas
    /// — o agente parava de reivindicar tasks para sempre. O `Vec` interno é
    /// sempre válido.
    fn deferred_guard(&self) -> std::sync::MutexGuard<'_, Vec<Task>> {
        self.deferred
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// T-202/T-203: claim loop principal.
    ///
    /// Duas camadas separadas por uma fila bounded (RUST-CLAIM-012):
    ///
    /// 1. **Ingestão** (task tokio dedicada): drena `stream_tasks()` sem
    ///    parar, aplica o pré-filtro barato de elegibilidade e enfileira em
    ///    um canal bounded (`4×slots`, mín. 16). O consumidor DDS nunca fica
    ///    preso atrás de um permit — no máximo atrás da fila cheia
    ///    (backpressure explícito, sem perda silenciosa).
    /// 2. **Dispatcher** (este loop): espera o permit do semáforo, REVALIDA
    ///    a task contra o cache (estado fresco — pode ter sido cancelada,
    ///    vencida pelo deadline ou claimed por outro agente enquanto
    ///    aguardava na fila) e só então dispara a tentativa de claim
    ///    (write ASSIGNED → `CONFIRM_DELAY` → readback → processa) como
    ///    task tokio independente. Várias janelas de confirmação correm em
    ///    paralelo (ver histórico no `docs/history/OPTIMIZATION_REPORT.md`).
    ///
    /// Nunca retorna por construção (o sinal nunca chega) — os chamadores e
    /// testes antigos continuam válidos. O binário usa
    /// [`run_until`](Self::run_until) com o sinal de desligamento.
    pub async fn run<E: Engine + 'static>(self: Arc<Self>, engine: Arc<E>) -> Result<()> {
        self.run_until(engine, std::future::pending())
            .await
            .map(|_| ())
    }

    /// Como [`run`](Self::run), encerrando de forma limpa quando `shutdown`
    /// resolve (Ctrl-C, SIGTERM).
    ///
    /// P2 (review de 2026-12-18): o `run` nunca retornava — o teardown no fim
    /// era código inalcançável — e não havia tratamento de sinal: o processo
    /// morria no primeiro Ctrl-C com as tasks em curso no meio, e um pânico
    /// numa tentativa de claim sumia com o `JoinHandle` descartado.
    ///
    /// Ao sinal: para de reivindicar na hora e espera as tentativas em curso
    /// até [`with_shutdown_grace`](Self::with_shutdown_grace) (default 15 s).
    /// As que não terminarem são abortadas — a task fica `ASSIGNED`/`RUNNING`
    /// e a recuperação é do reaper do orquestrador; um agente que está saindo
    /// NÃO publica `FAILED`.
    pub async fn run_until<E, S>(
        self: Arc<Self>,
        engine: Arc<E>,
        shutdown: S,
    ) -> Result<ShutdownReport>
    where
        E: Engine + 'static,
        S: std::future::Future<Output = ()> + Send + 'static,
    {
        let claim_cfg: ClaimConfig = self.agent.claim_config();
        let queue_cap = (self.agent.config.slots as usize * 4).max(16);
        let (tx, mut rx) = tokio::sync::mpsc::channel::<QueuedClaim>(queue_cap);

        tracing::info!(agent_id = %claim_cfg.agent_id, queue_cap, "claim loop iniciado");

        // REQ-914-01: diagnóstico periódico do laço de claim, opt-in por
        // `AGENT_STATS_EVERY_MS` (fila, tentativas em curso e pool de writers).
        let stats_period = stats_period_from_env("AGENT_STATS_EVERY_MS");
        let mut stats_tick =
            tokio::time::interval_at(tokio::time::Instant::now() + stats_period, stats_period);

        // Tarefas de fundo num `JoinSet`: o fim do `run_until`, em qualquer
        // caminho, aborta todas (incl. roda de manutenção pós-terminal).
        let mut background = tokio::task::JoinSet::new();

        // Fase 919 A2 (Caminho C): roda única agrupada para republicação O-4b e
        // limpeza WHC pós-terminal (1 task Tokio em vez de 1 task por Task concluída).
        let (wheel_tx, wheel_rx) = tokio::sync::mpsc::unbounded_channel::<TerminalJob>();
        {
            let mut g = self
                .terminal_wheel_tx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *g = Some(wheel_tx);
        }
        let _wheel_guard = WheelTxGuard {
            slot: &self.terminal_wheel_tx,
        };
        {
            let ds = Arc::clone(&self.dataspace);
            let wp = Arc::clone(&self.writer_pool);
            let metrics = Arc::clone(&self.republish_metrics);
            background.spawn(Self::run_terminal_maintenance_wheel(
                ds, wp, metrics, wheel_rx,
            ));
        }

        // RUST-CACHE-006: sweeper de eviction também no agente (antes só o
        // orquestrador tinha) — o cache local não cresce sem limite em
        // campanhas longas e o upsert sob pressão consegue aliviar terminais.
        {
            let ds = Arc::clone(&self.dataspace);
            background.spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(2));
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut ticks: u64 = 0;
                loop {
                    interval.tick().await;
                    let _ = ds.purge_not_alive_mesh_instances();
                    ticks = ticks.wrapping_add(1);
                    if ticks.is_multiple_of(7) {
                        ds.caches().evict_terminal_tasks(Duration::from_secs(30));
                        dds_dataspace::trim_allocator_memory();
                    }
                }
            });
        }

        // Fase 916 (HRW): observa `AgentRegistry` para conhecer os pares vivos
        // no domínio sem polling (atualiza `live_peers` e detecta mudanças de
        // topologia para elevar temporariamente a janela de confirmação) e
        // garante anúncio próprio mesmo quando `run_until` é chamado como
        // biblioteca sem `spawn_heartbeat`.
        if claim_mode() == claim::ClaimMode::HrwFast {
            let this = Arc::clone(&self);
            background.spawn(async move {
                let mut agents = Box::pin(this.dataspace.stream_agent_states());
                while let Some(st) = agents.next().await {
                    if st.agent_id == this.agent.config.agent_id {
                        this.registry_echo_seen
                            .store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    let is_new = !this.live_peers.contains_key(&st.agent_id);
                    this.live_peers.insert(
                        st.agent_id.clone(),
                        (Instant::now(), st.slots_busy, st.slots_total),
                    );
                    if is_new && st.agent_id != this.agent.config.agent_id {
                        this.record_topology_change();
                    }
                }
            });
            let ds_announce = Arc::clone(&self.dataspace);
            let status_announce = self.agent.status();
            background.spawn(async move {
                let _ = ds_announce
                    .write_agent_state(status_announce.to_dds())
                    .await;
                tokio::time::sleep(Duration::from_millis(250)).await;
                let _ = ds_announce
                    .write_agent_state(status_announce.to_dds())
                    .await;
                let mut interval = tokio::time::interval(Duration::from_secs(4));
                interval.tick().await;
                loop {
                    interval.tick().await;
                    let _ = ds_announce
                        .write_agent_state(status_announce.to_dds())
                        .await;
                }
            });
        }

        // T-900 (V06): tx do sweeper ANTES da ingestão (que move o original).
        let sweeper_tx = tx.clone();

        // Ingestão: drena o stream DDS para a fila bounded.
        {
            let this = Arc::clone(&self);
            let cfg = claim_cfg.clone();
            background.spawn(async move {
                let mut stream = Box::pin(this.dataspace.stream_tasks());
                while let Some(task) = stream.next().await {
                    // T-820-09: point-check de claimed (sem clonar o HashSet
                    // por amostra DDS — era `claimed_set().await` aqui, uma
                    // cópia O(n) no hot loop).
                    if !Self::claim_eligible(&this, &task, &cfg) {
                        // T-900 (V06): barreira INCOMPLETA (task antes de
                        // Plan/State no snapshot) NÃO descarta — o take()
                        // consumiu a amostra do RHC; diferir para re-checar
                        // quando a barreira completar.
                        if let Some(barrier) = this.adaptive.as_ref() {
                            if matches!(
                                barrier.check(&task, None, &cfg.target_agent_prefix, now_ns(),),
                                crate::adaptive::AdaptiveDecision::Block(
                                    crate::adaptive::Blocked::UnresolvedNode
                                )
                            ) {
                                let mut d = this.deferred_guard();
                                if d.len() < 64 {
                                    d.push((*task).clone());
                                }
                            }
                        }
                        continue;
                    }
                    let queued = QueuedClaim {
                        task,
                        enqueued_at: Instant::now(),
                    };
                    // Fila cheia → backpressure explícito (aguarda vaga); a
                    // task NÃO é descartada silenciosamente.
                    if tx.send(queued).await.is_err() {
                        break; // dispatcher encerrou
                    }
                }
            });
        }

        // T-900 (V06): sweeper de diferidas — re-checa a cada 1 s as tasks
        // que chegaram antes de a barreira adaptativa completar.
        {
            let this = Arc::clone(&self);
            let cfg = claim_cfg.clone();
            background.spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(1));
                loop {
                    interval.tick().await;
                    let retry: Vec<_> = {
                        let mut d = this.deferred_guard();
                        std::mem::take(&mut *d)
                    };
                    for task in retry {
                        let arc = std::sync::Arc::new(task);
                        if Self::claim_eligible(&this, &arc, &cfg) {
                            let _ = sweeper_tx
                                .send(QueuedClaim {
                                    task: arc,
                                    enqueued_at: Instant::now(),
                                })
                                .await;
                        } else {
                            let mut d = this.deferred_guard();
                            if d.len() < 64 {
                                d.push((*arc).clone());
                            }
                        }
                    }
                }
            });
        }

        // Conta uma tentativa de claim que saiu da `JoinSet`.
        fn tally_attempt(
            joined: Option<std::result::Result<(), tokio::task::JoinError>>,
            finished: &mut u32,
            panicked: &mut u32,
        ) {
            match joined {
                Some(Ok(())) => *finished += 1,
                Some(Err(e)) if e.is_panic() => {
                    *panicked += 1;
                    tracing::error!(error = %e, "tentativa de claim terminou em pânico");
                }
                Some(Err(e)) => tracing::warn!(error = %e, "tentativa de claim cancelada"),
                None => {}
            }
        }

        // Dispatcher: 1 permit por tentativa de claim, com revalidação
        // imediatamente antes do write de ASSIGNED. As tentativas vivem num
        // `JoinSet` (pânico observado, contado, e dreno no desligamento).
        let mut claims = tokio::task::JoinSet::new();
        let mut finished = 0u32;
        let mut panicked = 0u32;
        // O sinal também vira flag: o `select!` escolhe ao acaso entre os
        // ramos prontos — um ramo de fila/vaga pode vencer o do sinal quando
        // os dois acordam juntos, e a checagem logo depois do `select!` é o
        // que impede de disparar a tentativa nesse caso.
        let stopping = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_flag = std::sync::Arc::clone(&stopping);
        let shutdown = async move {
            shutdown.await;
            stop_flag.store(true, std::sync::atomic::Ordering::Relaxed);
        };
        tokio::pin!(shutdown);
        let requested = |stopping: &std::sync::Arc<std::sync::atomic::AtomicBool>| {
            stopping.load(std::sync::atomic::Ordering::Relaxed)
        };
        // Item retirado da fila sem vaga livre fica estacionado aqui: a fila
        // (bounded) segue segurando a pressão e o laço volta ao `select!`,
        // onde o sinal continua sendo sondado. Esperar o permit DENTRO do
        // ramo do `recv` pendurava o desligamento quando todas as vagas
        // estavam com tentativas que não terminam.
        let mut parked: Option<QueuedClaim> = None;
        while !requested(&stopping) {
            // Item com vaga em mãos, pronto para a revalidação — feita fora do
            // `select!`, depois do ramo escolhido.
            let mut ready: Option<(QueuedClaim, tokio::sync::OwnedSemaphorePermit)> = None;
            tokio::select! {
                () = &mut shutdown => {}
                // Tarefa de fundo saiu: só registra — se as duas produtoras
                // morrerem, o `rx` fecha e o laço termina logo abaixo.
                joined = background.join_next(), if !background.is_empty() => {
                    if let Some(Err(e)) = joined {
                        if e.is_panic() {
                            tracing::error!(error = %e, "tarefa de fundo do agente terminou em pânico");
                        }
                    }
                }
                joined = claims.join_next(), if !claims.is_empty() => {
                    tally_attempt(joined, &mut finished, &mut panicked);
                }
                // Só dispara com `AGENT_STATS_EVERY_MS` (ver `stats_period_from_env`).
                _ = stats_tick.tick() => {
                    let pool = self.writer_pool_stats();
                    let status = self.agent.status();
                    let rep = self.republish_metrics();
                    tracing::info!(
                        target: "agent_stats",
                        claim_queue_len = rx.len(),
                        in_flight = claims.len(),
                        slots_busy = status.slots_busy.load(std::sync::atomic::Ordering::Relaxed),
                        completed_total = status
                            .completed_total
                            .load(std::sync::atomic::Ordering::Relaxed),
                        failed_total = status
                            .failed_total
                            .load(std::sync::atomic::Ordering::Relaxed),
                        pool_submitted = pool.submitted,
                        pool_completed = pool.completed,
                        pool_failed = pool.failed,
                        output_write_retries = pool.output_write_retries,
                        output_chunks_failed = pool.output_chunks_failed,
                        output_ghost_final = pool.output_ghost_final,
                        output_ack_timeouts = pool.output_ack_timeouts,
                        output_final_unresolved = pool.output_final_unresolved,
                        output_drain_timeouts = pool.output_drain_timeouts,
                        exec_starts_total = self.exec_starts_total(),
                        claims_lost_total = self.claims_lost_total(),
                        wheel_active = rep.active_entries,
                        wheel_rewrite = rep.decisions_rewrite,
                        wheel_skip = rep.decisions_skip,
                        wheel_stop = rep.decisions_stop,
                        wheel_dispose_ok = rep.dispose_submitted,
                        wheel_dispose_rej = rep.dispose_rejected,
                        pool_dispose_sub = pool.dispose_submitted,
                        pool_dispose_acc = pool.dispose_accepted,
                        pool_dispose_rej = pool.dispose_rejected,
                        pool_dispose_proc = pool.dispose_processed,
                        pool_dispose_keys = pool.dispose_keys_total,
                        pool_dispose_fail = pool.dispose_failed,
                        "agent_stats"
                    );
                }
                // Há item estacionado: a vaga chega por este ramo — e o sinal
                // continua sendo sondado enquanto ela não vem.
                permit = Arc::clone(&self.claim_permits).acquire_owned(), if parked.is_some() => {
                    // Sem `expect`: o semáforo é nosso (nunca fechado), mas o
                    // dispatcher não deve panicar se a invariante um dia cair.
                    match permit {
                        Ok(permit) => ready = parked.take().map(|queued| (queued, permit)),
                        Err(_) => break, // semáforo fechado: encerra o dispatcher
                    }
                }
                queued = rx.recv(), if parked.is_none() => {
                    // Só acontece se a ingestão E o sweeper de diferidos
                    // saírem (pânico nas duas). Antes o `tx` original mantinha
                    // o `rx` vivo: o laço ficava pendurado para sempre —
                    // agente vivo, batendo heartbeat, sem reivindicar nada.
                    let Some(queued) = queued else {
                        break;
                    };
                    // Fase 916 (HRW sem bloqueio de slot): agentes de backup
                    // (Rank >= 1) NÃO devem ocupar `claim_permits` nem estacionar
                    // `rx` enquanto aguardam `backup_delay` — caso contrário, sob
                    // `k=8..16` agentes, 87–94% das tarefas recebidas ocupariam
                    // slots dormindo e represariam as próprias tarefas Rank 0.
                    let mut backup_delay_ms: Option<u64> = None;
                    if claim_mode() == claim::ClaimMode::HrwFast
                        && (queued.task.target_agent.is_empty()
                            || queued.task.target_agent != claim_cfg.agent_id)
                    {
                        let (rank, eligible_count) =
                            self.hrw_rank_self(&queued.task.task_id, queued.task.retry_count);
                        if eligible_count > 1 && rank > 0 {
                            let step = hrw_backup_step_ms();
                            let delay = (step.saturating_mul(rank as u64)).min(150)
                                + claim_jitter_max_ms();
                            backup_delay_ms = Some(delay);
                        }
                    }
                    if let Some(delay_ms) = backup_delay_ms {
                        let this = Arc::clone(&self);
                        let engine = Arc::clone(&engine);
                        let claim_cfg = claim_cfg.clone();
                        let stopping_watch = Arc::clone(&stopping);
                        claims.spawn(async move {
                            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                            // Até 3 checagens leves sem segurar permit: se Rank 0
                            // assumiu, sai em microssegundos; se continuou PENDING
                            // e temos vaga livre, assume como failover/work-stealing.
                            for attempt in 0..3u8 {
                                if requested(&stopping_watch) {
                                    return;
                                }
                                let fresh = match this.dataspace.read_task_mesh(&queued.task.task_id)
                                {
                                    Ok(Some(t)) if t.status == 0 => t,
                                    _ => return,
                                };
                                if !Self::claim_eligible(&this, &fresh, &claim_cfg) {
                                    return;
                                }
                                if fresh.deadline_ns > 0 && fresh.deadline_ns <= now_ns() {
                                    return;
                                }
                                if let Ok(permit) =
                                    Arc::clone(&this.claim_permits).try_acquire_owned()
                                {
                                    let fresh = match this
                                        .dataspace
                                        .read_task_mesh(&fresh.task_id)
                                    {
                                        Ok(Some(t)) if t.status == 0 => t,
                                        _ => return,
                                    };
                                    this.agent.mark_claimed(fresh.task_id.clone());
                                    this.attempt_claim_and_process(
                                        Arc::new(fresh),
                                        &claim_cfg,
                                        &*engine,
                                        permit,
                                        queued.enqueued_at.elapsed(),
                                        true,
                                    )
                                    .await;
                                    return;
                                }
                                if attempt < 2 {
                                    tokio::time::sleep(Duration::from_millis(50)).await;
                                }
                            }
                        });
                    } else {
                        match Arc::clone(&self.claim_permits).try_acquire_owned() {
                            Ok(permit) => ready = Some((queued, permit)),
                            Err(tokio::sync::TryAcquireError::NoPermits) => parked = Some(queued),
                            Err(tokio::sync::TryAcquireError::Closed) => break,
                        }
                    }
                }
            }
            let Some((queued, permit)) = ready else {
                continue;
            };
            let task_id = queued.task.task_id.clone();
            // O sinal pode ter chegado enquanto este item esperava a vaga: não
            // reivindica (o permit volta com o `break`).
            if requested(&stopping) {
                break;
            }

            // Revalidação com estado FRESCO DO MESH (O-2/RUST-CLAIM-012): o
            // CACHE da aplicação é alimentado pelo stream de ingestão, que
            // sofre backpressure sob rajada (fila 4×slots) — um loser com
            // backlog validava contra PENDING obsoleto, escrevia ASSIGNED
            // com writer mais forte e SOBRESCREVIA o estado terminal do
            // vencedor (Exclusive cuida de força, não de recência) →
            // dupla-execução (medido 2026-10-18: 7% @250 ms e 13,5% @600 ms
            // — janela maior = fila drena mais devagar = cache mais velho).
            // O RHC do reader (read_task_mesh) é independente da fila: lê o
            // estado ARBITRADO corrente da instância.
            let fresh = match self.dataspace.read_task_mesh(&task_id) {
                Ok(Some(t)) => t,
                Ok(None) => {
                    tracing::debug!(task_id, "claim descartado: task ausente do mesh");
                    continue;
                }
                Err(e) => {
                    tracing::warn!(task_id, error = %e, "claim descartado: falha ao ler mesh");
                    continue;
                }
            };
            if !Self::claim_eligible(&self, &fresh, &claim_cfg) {
                continue;
            }
            if fresh.deadline_ns > 0 && fresh.deadline_ns <= now_ns() {
                tracing::info!(
                    task_id,
                    queue_wait_ms = queued.enqueued_at.elapsed().as_millis() as u64,
                    "claim descartado: task venceu aguardando capacidade"
                );
                continue;
            }
            tracing::debug!(
                task_id,
                queue_wait_ms = queued.enqueued_at.elapsed().as_millis() as u64,
                queue_len = rx.len(),
                "claim dispatch"
            );

            // Reserva JÁ, antes do write: impede que uma reentrega da mesma
            // task (ainda PENDING na visão local antes do nosso write
            // propagar de volta) dispare uma segunda tentativa concorrente
            // enquanto a primeira está na janela de confirmação.
            let slot_wait = queued.enqueued_at.elapsed();
            self.agent.mark_claimed(task_id);

            let this = Arc::clone(&self);
            let engine = Arc::clone(&engine);
            let claim_cfg = claim_cfg.clone();
            claims.spawn(async move {
                this.attempt_claim_and_process(
                    Arc::new(fresh),
                    &claim_cfg,
                    &*engine,
                    permit,
                    slot_wait,
                    false,
                )
                .await;
            });
        }

        if requested(&stopping) {
            tracing::info!(
                in_flight = claims.len(),
                grace_secs = self.shutdown_grace.as_secs_f64(),
                "desligamento: não reivindica mais; aguardando as tentativas em curso"
            );
        }
        // Dreno: espera as tentativas em curso até a carência; as que não
        // terminarem são abortadas (o guard RAII do slot é liberado no Drop).
        let wait_started = Instant::now();
        let deadline = tokio::time::Instant::now() + self.shutdown_grace;
        let mut aborted = 0u32;
        while !claims.is_empty() {
            match tokio::time::timeout_at(deadline, claims.join_next()).await {
                Ok(joined) => tally_attempt(joined, &mut finished, &mut panicked),
                Err(_elapsed) => {
                    aborted = u32::try_from(claims.len()).unwrap_or(u32::MAX);
                    claims.abort_all();
                    while let Some(joined) = claims.join_next().await {
                        tally_attempt(Some(joined), &mut finished, &mut panicked);
                    }
                    break;
                }
            }
        }
        background.abort_all();
        while background.join_next().await.is_some() {}

        let report = ShutdownReport {
            finished,
            panicked,
            aborted,
            waited: wait_started.elapsed(),
        };
        if !requested(&stopping) {
            // As duas produtoras saíram sem sinal: sair do processo deixa o
            // supervisor reiniciar o agente (antes: zombie para sempre).
            anyhow::bail!(
                "ingestão do stream de tasks encerrou sem sinal de desligamento: {report:?}"
            );
        }
        tracing::info!(
            finished,
            panicked,
            aborted,
            exec_starts_total = self.exec_starts_total(),
            claims_lost_total = self.claims_lost_total(),
            waited_ms = report.waited.as_millis() as u64,
            "agente encerrado"
        );
        Ok(report)
    }

    /// Uma tentativa de claim completa: claim otimista → readback de
    /// confirmação (T-203) → processa (se confirmado). Roda como task tokio
    /// independente, disparada por [`AgentDds::run`] — ver o comentário lá
    /// sobre por que isso não pode rodar inline no loop principal.
    async fn attempt_claim_and_process<E: Engine>(
        self: Arc<Self>,
        task: Arc<Task>,
        claim_cfg: &ClaimConfig,
        engine: &E,
        permit: tokio::sync::OwnedSemaphorePermit,
        slot_wait: Duration,
        is_backup_takeover: bool,
    ) {
        let task_id = task.task_id.clone();

        let jitter_max = claim_jitter_max_ms();
        let jitter_ms = claim::controlled_claim_jitter_ms(
            &claim_cfg.agent_id,
            &task_id,
            task.retry_count,
            jitter_max,
        );
        if jitter_ms > 0 {
            tokio::time::sleep(Duration::from_millis(jitter_ms)).await;
        }

        // Fase 916 (HRW + Fast-Confirm): decide janela de confirmação adaptativa
        // preservando 0 duplicações e sem broker central.
        let effective_confirm_delay = if is_backup_takeover {
            // Backup HRW que assumiu após recuo sem bloquear slot: sempre usa
            // janela conservadora (50 ms) para evitar corrida entre backups.
            confirm_delay()
        } else {
            match claim_mode() {
                claim::ClaimMode::Legacy => confirm_delay(),
                claim::ClaimMode::HrwFast => {
                    let targeted_to_me =
                        !task.target_agent.is_empty() && task.target_agent == claim_cfg.agent_id;
                    if targeted_to_me {
                        Duration::ZERO
                    } else {
                        let (rank, eligible_count) = self.hrw_rank_self(&task_id, task.retry_count);
                        let stable = self.topology_stable_for(Duration::from_secs(2));
                        let echo_ok = self
                            .registry_echo_seen
                            .load(std::sync::atomic::Ordering::Relaxed);
                        if eligible_count <= 1
                            && stable
                            && echo_ok
                            && jitter_max == 0
                            && self.claims_lost_total() == 0
                        {
                            // Agente único estável com eco confirmado no AgentRegistry:
                            // readback imediato (sem sleep cego).
                            Duration::ZERO
                        } else if rank == 0 {
                            // Dono preferencial HRW: janela curta em topologia estável sem fila de
                            // slot, ou conservadora (50 ms) se houve espera de slot (`>= 2 ms`),
                            // eco ainda pendente, mudança de topologia recente ou jitter adversário.
                            if stable
                                && echo_ok
                                && jitter_max == 0
                                && slot_wait < Duration::from_millis(2)
                            {
                                hrw_confirm_delay()
                            } else {
                                confirm_delay()
                            }
                        } else {
                            // Caso raro: topologia mudou entre o despacho e aqui; checa mesh e usa
                            // janela conservadora.
                            match self.dataspace.read_task_mesh(&task_id) {
                                Ok(Some(cur)) if cur.status != 0 => {
                                    self.agent.unmark_claimed(&task_id);
                                    return;
                                }
                                Ok(None) => {
                                    self.agent.unmark_claimed(&task_id);
                                    return;
                                }
                                _ => {}
                            }
                            confirm_delay()
                        }
                    }
                }
            }
        };

        // Claim otimista: escreve ASSIGNED com o meu id
        let assigned_monotonic = Instant::now();
        let claimed_task = claim::claim_task(&task, &claim_cfg.agent_id);
        let write_start = Instant::now();
        if let Err(e) = self.dataspace.write_task(claimed_task.clone()).await {
            tracing::warn!(task_id, error = %e, "claim: falha ao escrever ASSIGNED");
            self.agent.unmark_claimed(&task_id);
            return;
        }
        let write_assigned_ns = write_start.elapsed().as_nanos() as u64;

        // T-203: confirma ownership no RHC por handle de instância. Essa leitura
        // independe do stream de ingestão, que pode estar sob backpressure com
        // a fila cheia, e não varre o limite global de 256 amostras.
        let confirmation_deadline = Instant::now() + CONFIRM_TIMEOUT;
        let mut confirm_delay_ns = 0u64;
        let mut readback_ns = 0u64;
        let mut readback_polls = 0u32;
        let mine = loop {
            let sleep_dur = if readback_polls == 0 {
                effective_confirm_delay
            } else if effective_confirm_delay.is_zero() {
                Duration::from_millis(1)
            } else {
                effective_confirm_delay
            };
            if !sleep_dur.is_zero() {
                let sleep_start = Instant::now();
                tokio::time::sleep(sleep_dur).await;
                confirm_delay_ns =
                    confirm_delay_ns.saturating_add(sleep_start.elapsed().as_nanos() as u64);
            }

            let rb_start = Instant::now();
            let mesh = self.dataspace.read_task_mesh(&task_id);
            readback_ns = readback_ns.saturating_add(rb_start.elapsed().as_nanos() as u64);
            readback_polls = readback_polls.saturating_add(1);

            match mesh {
                Err(e) => {
                    tracing::warn!(task_id, error = %e, "claim: falha ao confirmar ownership");
                    if Instant::now() >= confirmation_deadline {
                        break false;
                    }
                }
                Ok(Some(current)) if claim::confirm_ownership(&current, &claim_cfg.agent_id) => {
                    break true;
                }
                Ok(Some(current)) if current.status != 0 => break false,
                Ok(_) if Instant::now() >= confirmation_deadline => break false,
                Ok(_) => {}
            }
        };
        if !mine {
            self.claims_lost_total
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            tracing::info!(task_id, "claim perdido na arbitragem (outro agente venceu)");
            self.agent.unmark_claimed(&task_id);
            return;
        }

        let confirmed_at = Instant::now();
        let exec_seq = self
            .exec_starts_total
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;

        // A partir daqui a task é NOSSA (ASSIGNED, confirmada). O guard RAII
        // amarra o permit do semáforo e o `slots_busy` numa única posse
        // (RUST-SLOT-007): sucesso, erro `?`, panic contido, cancelamento e
        // shutdown liberam ambos via Drop. O `assert!` anterior panicava o
        // agente quando as duas contabilidades divergiam (após uma saída `?`
        // que pulava o decremento); agora a divergência é erro operacional
        // tipado e a task é abortada sem derrubar o processo.
        let _slot = match SlotGuard::acquire(Some(permit), self.agent.status()) {
            Ok(guard) => guard,
            Err(e) => {
                tracing::error!(
                    task_id,
                    error = %e,
                    "capacidade divergente; task abortada sem panic"
                );
                // T-820-09: pós-claim confirmado o agente É o dono da
                // instância — sem o FAILED best-effort a task ficava presa em
                // ASSIGNED sem terminalidade (cliente pendurado até o reaper
                // de progresso do orchestrator, T-820-03).
                self.publish_failed_best_effort(
                    &claimed_task,
                    format!("capacidade divergente no agente: {e}"),
                )
                .await;
                self.agent.unmark_claimed(&task_id);
                return;
            }
        };

        let seed = ClaimPhaseSeed {
            slot_wait_ns: slot_wait.as_nanos() as u64,
            write_assigned_ns,
            confirm_delay_ns,
            readback_ns,
            readback_polls,
            assigned_monotonic,
            confirmed_at,
            exec_seq,
        };
        match self.process_and_publish(&claimed_task, engine, seed).await {
            Ok(true) => {
                // Fast-requeue já liberou `claimed` antes de republicar PENDING.
                return;
            }
            Ok(false) => {}
            Err(e) => {
                tracing::error!(task_id, error = %e, "processamento falhou");
            }
        }
        self.agent.unmark_claimed(&task_id);
    }

    /// Processa uma task claimed: RUNNING → inferência (chunks via pool) → DONE/FAILED.
    /// Retorna `Ok(true)` quando a task foi devolvida via fast-requeue (já desmarcada).
    ///
    /// Pré-condição: o chamador ([`AgentDds::attempt_claim_and_process`])
    /// já reservou a capacidade via [`SlotGuard`] (permit + `slots_busy`);
    /// este método não toca na contabilidade de slots — o Drop do guard
    /// libera em qualquer saída, inclusive nos `?` abaixo.
    ///
    /// Terminalidade (RUST-PROTO-005): DONE só é publicado depois do ack do
    /// `dds_write` do chunk final (submit_with_ack + timeout). Falha ou
    /// timeout do write final vira FAILED com causa observável — enqueue
    /// sozinho nunca conta como entrega.
    async fn process_and_publish<E: Engine>(
        &self,
        task: &Task,
        engine: &E,
        phase_seed: ClaimPhaseSeed,
    ) -> Result<bool> {
        let task_id = task.task_id.clone();
        // P1-11: a janela de republicação do terminal conta daqui (o claim já
        // foi confirmado pelo chamador) — ver `spawn_terminal_republish`.
        let claimed_at = Instant::now();

        // RUNNING
        let mut running = task.clone();
        running.status = 2;
        running.started_at_ns = now_ns();
        // T-914-17: tempo de fila local medido com relógio monotônico
        // (`assigned_monotonic`), imune a saltos de NTP/wall clock.
        let t_agent_queue_ns = phase_seed.assigned_monotonic.elapsed().as_nanos() as u64;
        if let Err(e) = self.dataspace.write_task(running).await {
            // T-820-09: o `?` original deixava a task em ASSIGNED (confirmada,
            // dona: este agente) sem terminalidade quando o write de RUNNING
            // falhava. Publica FAILED best-effort antes de retornar.
            let cause = format!("falha ao publicar RUNNING: {e}");
            self.publish_failed_best_effort(task, cause).await;
            anyhow::bail!(e);
        }
        let exec_start_ns = phase_seed.confirmed_at.elapsed().as_nanos() as u64;

        let timeout_ms = task
            .deadline_ns
            .saturating_sub(now_ns())
            .saturating_div(1_000_000)
            .max(1_000);

        // T-820-09: request_id ÚNICO por tentativa (`{task_id}#{retry_count}`)
        // — o histórico TransientLocal(256) dos tópicos `LLM.*` é keyless
        // (correlação por request_id): com request_id repetido entre
        // tentativas, o retry re-playa os chunks da tentativa anterior antes
        // dos novos (conteúdo duplicado/fora de ordem no consumidor).
        let request_id = format!("{}#{}", task.task_id, task.retry_count);
        // FIX09: a numeração publicada é POR TENTATIVA — a chave do contrato
        // `(task_id, seq_num)` não carrega `retry_count`, então duas tentativas
        // do mesmo agente colidiam. A base vem do `retry_count` da Task lida no
        // mesh e é a mesma que o engine deriva para validar.
        let seq_base = dds_contract::attempt::seq_base(task.retry_count);
        let req = InferRequest {
            request_id: request_id.clone(),
            messages_json: task.messages_json.clone(),
            model_name: task.model_name.clone(),
            temperature: task.temperature,
            max_tokens: task.max_tokens,
            stream: task.stream,
            timeout_ms,
        };

        let start = Instant::now();
        let mut failed: Option<String> = None;
        let mut final_ack = None;
        let mut emitted_seqs = EmittedSeqs::Empty;
        // P1-10: estado de escrita dos chunks DESTA tentativa — um por task.
        let write_state = dds_dataspace::writer_pool::OutputWriteState::new();
        // P1-8: lido do config uma vez por task. O clone que segue é o do
        // campo `String` do `TaskOutput` (piso do IDL), não mais um do config.
        let agent_id = self.agent.config.agent_id.as_str();

        // EXT4 Cenário 1: injeção de falha lógica idêntica à do MAF (1ª tentativa).
        if task.retry_count == 0 {
            if let Some(marker) = inject_logical_fail_stage() {
                if task_id.contains(marker) || task.messages_json.contains(marker) {
                    failed = Some(format!("INJECTED_LOGICAL_FAILURE:{marker}"));
                }
            }
        }

        // Com ferramentas: o laço de turnos produz UM chunk final (a resposta
        // consolidada). Sem ferramentas: o streaming histórico, intocado.
        let mut stream: std::pin::Pin<
            Box<dyn futures_core::Stream<Item = std::result::Result<Chunk, EngineError>> + Send>,
        > = if failed.is_some() {
            Box::pin(futures_util::stream::iter(Vec::<
                std::result::Result<Chunk, EngineError>,
            >::new()))
        } else {
            match self.tools.get() {
                Some(rt) => match self.run_tool_turns(rt, task, &request_id).await {
                    Ok(chunk) => Box::pin(futures_util::stream::iter(vec![Ok(chunk)])),
                    Err(e) => {
                        failed = Some(e);
                        Box::pin(futures_util::stream::iter(Vec::<
                            std::result::Result<Chunk, EngineError>,
                        >::new()))
                    }
                },
                None => engine.infer_stream(req),
            }
        };

        // M3: com coalescência, a numeração publicada é própria e contígua a
        // partir de 0; o `is_final` sai só no encerramento.
        let mut coalescer = self
            .coalescing
            .map(|cfg| crate::coalesce::Coalescer::new(cfg, Instant::now()));

        while let Some(chunk_result) = stream.next().await {
            match chunk_result {
                Ok(chunk) => match coalescer.as_mut() {
                    Some(c) => {
                        for e in c.push(&chunk.content, chunk.tokens_completion, Instant::now()) {
                            let seq_abs = seq_base.saturating_add(e.seq_num);
                            if let Err(msg) = self.enqueue_output(
                                &write_state,
                                &task_id,
                                seq_base,
                                agent_id,
                                e,
                                &mut final_ack,
                            ) {
                                tracing::warn!(task_id, error = %msg, "backpressure no pool de outputs");
                                failed = Some(msg);
                                break;
                            }
                            emitted_seqs.push(seq_abs);
                        }
                    }
                    // P1-8: sem coalescência o chunk vira o `TaskOutput`
                    // direto. Antes era `vec![Emitted{..}]` — um Vec (e uma
                    // cópia do conteúdo) alocado por chunk só para caber no
                    // mesmo laço do coalescer.
                    None => {
                        let seq_abs = seq_base.saturating_add(chunk.seq_num);
                        let e = crate::coalesce::Emitted {
                            content: chunk.content,
                            seq_num: chunk.seq_num,
                            is_final: chunk.is_final,
                            token_count: chunk.tokens_completion,
                        };
                        if let Err(msg) = self.enqueue_output(
                            &write_state,
                            &task_id,
                            seq_base,
                            agent_id,
                            e,
                            &mut final_ack,
                        ) {
                            tracing::warn!(task_id, error = %msg, "backpressure no pool de outputs");
                            failed = Some(msg);
                        } else {
                            emitted_seqs.push(seq_abs);
                        }
                    }
                },
                Err(e) => {
                    failed = Some(e.to_string());
                    break;
                }
            }
            if failed.is_some() {
                break;
            }
        }

        // M3: encerramento da coalescência — publica o resto com `is_final`.
        if failed.is_none() {
            if let Some(c) = coalescer.as_mut() {
                if let Some(last) = c.finish() {
                    let seq_abs = seq_base.saturating_add(last.seq_num);
                    if let Err(msg) = self.enqueue_output(
                        &write_state,
                        &task_id,
                        seq_base,
                        agent_id,
                        last,
                        &mut final_ack,
                    ) {
                        failed = Some(msg);
                    } else {
                        emitted_seqs.push(seq_abs);
                    }
                }
            }
        }

        let inference_elapsed = start.elapsed();
        let output_publish_start = Instant::now();
        let latency_ms = inference_elapsed.as_millis() as u64;
        let mut final_task = task.clone();
        final_task.completed_at_ns = now_ns();
        // T-E1 (continuação): tempo de inferência, também local — a mesma
        // janela que já produzia `latency_ms`, só que em ns e persistida na
        // task em vez de só logada.
        final_task.t_agent_queue_ns = t_agent_queue_ns;
        final_task.t_inference_ns = inference_elapsed.as_nanos() as u64;

        // RUST-PROTO-005 + P1-10: o terminal sai do que os writes fizeram —
        // stream sem erro, final confirmado pelo worker (T-914-09: o prazo
        // estourado cancela o write ou espera o desfecho real, nunca decide
        // sozinho) e dreno dos chunks não finais sem falha (T-914-10). A
        // regra é pura (`output_terminal::decide_terminal`) e testada à parte.
        let ack_timeout = final_write_ack_timeout();
        let final_result = match (failed.is_none(), final_ack) {
            (true, Some(rx)) => Some(
                crate::output_terminal::await_final_ack(&self.writer_pool, rx, ack_timeout).await,
            ),
            _ => None,
        };
        // O dreno só decide o terminal de quem pode ir a DONE: com o final
        // cancelado ou falho a causa já está dada, e esperar aqui só seguraria
        // a vaga à toa (os chunks já enfileirados saem de qualquer forma).
        let chunk_error = if failed.is_none() && matches!(&final_result, Some(Ok(()))) {
            crate::output_terminal::non_final_error(
                &self.writer_pool,
                &write_state,
                non_final_drain_timeout(),
            )
            .await
        } else {
            None
        };
        let failed =
            match crate::output_terminal::decide_terminal(&crate::output_terminal::WriteOutcome {
                stream_error: failed,
                final_ack: final_result,
                chunk_error,
            }) {
                crate::output_terminal::TerminalDecision::Done => None,
                crate::output_terminal::TerminalDecision::Failed(msg) => Some(msg),
            };

        let result: Result<()> = match failed {
            None => {
                final_task.status = 3; // DONE
                                       // T-820-09: vocabulário canônico de `FinishReason` — o literal
                                       // "completion" (lowercase) violava o contrato e o `/sync` do
                                       // orchestrator recebia `FinishReason::parse → None`.
                final_task.finish_reason = orch_common::FinishReason::Completion.as_str().into();
                if let Err(e) = self.dataspace.write_task(final_task.clone()).await {
                    // T-820-09: DONE perdido deixaria a task em RUNNING sem
                    // terminalidade; não há segundo write seguro (o DONE já
                    // falhou) — registra e deixa o reaper de progresso do
                    // orchestrator (T-820-03) reciclar a task.
                    self.agent.status().record_failure();
                    Err(anyhow::anyhow!("falha ao publicar DONE: {e}"))
                } else {
                    // O-4b: verificação de chegada + republish idempotente +
                    // limpeza WHC pós-janela via roda única (Fase 919 A2).
                    self.enqueue_terminal_maintenance(final_task.clone(), emitted_seqs, claimed_at);
                    self.agent.status().record_completion(latency_ms);
                    tracing::info!(task_id, latency_ms, "task concluída");
                    Ok(())
                }
            }
            Some(err_msg)
                if emitted_seqs.is_empty()
                    && task.retry_count < fast_requeue_max_retries()
                    && claim::is_retryable_logical_error(&err_msg) =>
            {
                // Fase 916 (EXT4 Fast-Requeue): erro lógico/transitório sem nenhum
                // chunk publicado -> libera ownership deste writer e devolve a task
                // imediatamente para PENDING com `retry_count + 1` (rotação HRW),
                // recuperando em milissegundos sem encerrar o cliente com FAILED.
                let _ = self.dataspace.unregister_task_sync(&task_id);
                self.agent.unmark_claimed(&task_id);
                let mut requeued = task.clone();
                requeued.status = 0; // PENDING
                requeued.assigned_agent.clear();
                requeued.retry_count = task.retry_count.saturating_add(1);
                requeued.created_at_ns = now_ns();
                requeued.assigned_at_ns = 0;
                requeued.started_at_ns = 0;
                requeued.completed_at_ns = 0;
                requeued.finish_reason.clear();
                if let Err(e) = self.dataspace.write_task_without_ownership(requeued).await {
                    tracing::warn!(task_id, error = %e, "fast-requeue falhou; publicando FAILED");
                    final_task.status = 4;
                    final_task.finish_reason = err_msg.clone();
                    let _ = self.dataspace.write_task(final_task.clone()).await;
                    self.agent.status().record_failure();
                    Err(anyhow::anyhow!(err_msg))
                } else {
                    tracing::info!(
                        task_id,
                        retry_count = task.retry_count + 1,
                        cause = %err_msg,
                        "fast-requeue: task devolvida para PENDING com rotacao HRW"
                    );
                    self.agent.status().record_failure();
                    return Ok(true);
                }
            }
            Some(err_msg) => {
                final_task.status = 4; // FAILED
                final_task.finish_reason = err_msg.clone();
                if let Err(e) = self.dataspace.write_task(final_task.clone()).await {
                    // T-820-09: se até o FAILED falhar, só resta o log — o
                    // reaper de progresso (T-820-03) é a rede de segurança.
                    tracing::error!(
                        task_id,
                        error = %e,
                        "falha ao publicar FAILED — task pode ficar sem terminalidade"
                    );
                }
                // O-4b: mesma garantia para o FAILED (herança de writer morto)
                // + limpeza WHC pós-janela via roda única (Fase 919 A2).
                self.enqueue_terminal_maintenance(final_task.clone(), emitted_seqs, claimed_at);
                self.agent.status().record_failure();
                Err(anyhow::anyhow!(err_msg))
            }
        };

        let output_publish_ns = output_publish_start.elapsed().as_nanos() as u64;
        if claim_phases_log_enabled() || stage_timing_trace().is_some() {
            let phases = claim::ClaimPhaseTimings {
                slot_wait_ns: phase_seed.slot_wait_ns,
                write_assigned_ns: phase_seed.write_assigned_ns,
                confirm_delay_ns: phase_seed.confirm_delay_ns,
                readback_ns: phase_seed.readback_ns,
                readback_polls: phase_seed.readback_polls,
                exec_start_ns,
                inference_ns: final_task.t_inference_ns,
                output_publish_ns,
            };
            if claim_phases_log_enabled() {
                tracing::info!(
                    target: "claim_phases",
                    agent_id = %self.agent.config.agent_id,
                    task_id = %task_id,
                    retry_count = task.retry_count,
                    exec_seq = phase_seed.exec_seq,
                    slot_wait_ns = phases.slot_wait_ns,
                    write_assigned_ns = phases.write_assigned_ns,
                    confirm_delay_ns = phases.confirm_delay_ns,
                    readback_ns = phases.readback_ns,
                    readback_polls = phases.readback_polls,
                    exec_start_ns = phases.exec_start_ns,
                    inference_ns = phases.inference_ns,
                    output_publish_ns = phases.output_publish_ns,
                    t_agent_queue_ns,
                    non_delay_overhead_ns = phases.non_delay_overhead_ns(),
                    confirm_delay_cfg_ms = confirm_delay().as_millis() as u64,
                    "claim_phases"
                );
            }
            if let Some(tf) = stage_timing_trace() {
                tf.write_json(&serde_json::json!({
                    "event": "stage_timing",
                    "agent_id": self.agent.config.agent_id,
                    "task_id": task_id,
                    "retry_count": task.retry_count,
                    "status": final_task.status,
                    "created_at_ns": task.created_at_ns,
                    "completed_at_ns": final_task.completed_at_ns,
                    "slot_wait_ns": phases.slot_wait_ns,
                    "write_assigned_ns": phases.write_assigned_ns,
                    "confirm_delay_ns": phases.confirm_delay_ns,
                    "readback_ns": phases.readback_ns,
                    "readback_polls": phases.readback_polls,
                    "exec_start_ns": phases.exec_start_ns,
                    "inference_ns": phases.inference_ns,
                    "output_publish_ns": phases.output_publish_ns,
                    "t_agent_queue_ns": t_agent_queue_ns,
                    "non_delay_overhead_ns": phases.non_delay_overhead_ns(),
                }));
            }
        }

        result.map(|()| false)
    }

    /// Enfileira um chunk da task no pool de writers; nunca bloqueia. O chunk
    /// final vai com o tíquete de ack (RUST-PROTO-005, T-914-09) e todos levam
    /// o estado de escrita da tentativa (P1-10). `Err` é falha de enqueue — o
    /// chamador decide.
    fn enqueue_output(
        &self,
        state: &dds_dataspace::writer_pool::OutputWrite,
        task_id: &str,
        seq_base: u32,
        agent_id: &str,
        e: crate::coalesce::Emitted,
        final_ack: &mut Option<dds_dataspace::writer_pool::FinalAck>,
    ) -> Result<(), String> {
        let out = TaskOutput {
            task_id: task_id.to_string(),
            seq_num: seq_base.saturating_add(e.seq_num),
            content: e.content,
            is_final: e.is_final,
            // T-820-09: campo i32 unificado do IDL — valores do enum canônico
            // `orch_common::FinishReason` (FR_COMPLETION=1), não literais soltos.
            finish_reason: if e.is_final {
                i32::from(orch_common::FinishReason::Completion)
            } else {
                i32::from(orch_common::FinishReason::None)
            },
            agent_id: agent_id.to_string(),
            token_count: e.token_count,
            emitted_at_ns: now_ns(),
        };
        if out.is_final {
            self.writer_pool
                .submit_final_with_ack(state, out)
                .map(|rx| *final_ack = Some(rx))
                .map_err(|e| format!("falha ao enfileirar output final DDS: {e}"))
        } else {
            self.writer_pool
                .submit(WriteRequest::Output(Arc::clone(state), out))
                .map_err(|e| format!("falha ao enfileirar output DDS: {e}"))
        }
    }

    /// Contadores do pool de writers (P1-10: `output_ack_timeouts`,
    /// `output_ghost_final`, `output_chunks_failed`, `output_write_retries`;
    /// T-914-09: `output_final_unresolved`; T-914-10: `output_drain_timeouts`).
    pub fn writer_pool_stats(&self) -> dds_dataspace::writer_pool::WriterPoolStats {
        self.writer_pool.stats()
    }

    /// Janela de republicação do terminal: lease de liveliness do tópico
    /// `Tasks` (10 s — `qos::profiles::tasks`) + margem de 2 s, contada da
    /// CONFIRMAÇÃO DO CLAIM.
    const TERMINAL_REPUBLISH_WINDOW: Duration = Duration::from_secs(12);
    /// Intervalo de verificação da roda de republicação O-4b (Fase 919 A2 M7:
    /// 3 s + tick-guarda em `republish_deadline - 500 ms`, preservando múltiplas
    /// retentativas pós-expiração do lease enquanto evita reescritas `DONE`
    /// redundantes em regime sustentado de alta vazão).
    const TERMINAL_REPUBLISH_INTERVAL: Duration = Duration::from_secs(3);
    const TERMINAL_REPUBLISH_GUARD_MARGIN: Duration = Duration::from_millis(500);

    /// O-4b (ver `specs/905-otimizacao/o4b/`): numa task herdada de um agente
    /// morto, o terminal pode perder a arbitragem de Exclusive Ownership para
    /// o writer do agente morto — o ack do `dds_write` só cobre transporte,
    /// não arbitragem. Enquanto o lease desse writer não expira, o RHC dos
    /// readers rejeita o nosso terminal; republicar depois é o que o torna
    /// visível (regressão `republish_isolated` em `tests/o4b_observer.rs`).
    ///
    /// P1-11 (review de 2026-12-18): a janela era contada do TERMINAL (12 s
    /// depois dele, 5 reescritas completas da `Task` em toda task). Agora é
    /// contada da confirmação do claim: o agente morto deixou de ser dono
    /// antes desse instante, então o lease dele expira no máximo um lease
    /// depois — uma inferência mais longa que a janela não republica nada.
    ///
    /// Por que NÃO é condicional a `retry_count >= 1` (como o plano previa):
    /// medido em `tests/o4b_process.rs` (`reaper_asserted`), a task herdada
    /// termina com `retry=0` — o sobrevivente herda pelo replay de um PENDING
    /// antigo, não pelo requeue do reaper. O sinal exato seria o status de
    /// ownership perdido do writer (`dds_get_ownership_lost_status`), que
    /// nem a lib nem os bindings expõem hoje; fica como follow-up da lib.
    /// Para antes se OUTRO dono publicar terminal.
    /// `AGENT_ENSURE_TERMINAL=0` desliga.
    fn enqueue_terminal_maintenance(
        &self,
        task: Task,
        emitted_seqs: EmittedSeqs,
        claimed_at: Instant,
    ) {
        let ensure_terminal = ensure_terminal_enabled();
        let dispose_after = task_dispose_after();
        if !ensure_terminal && dispose_after.is_none() {
            return;
        }
        let job = TerminalJob {
            task,
            emitted_seqs,
            claimed_at,
            ensure_terminal,
            dispose_after,
        };
        let guard = self
            .terminal_wheel_tx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(tx) = guard.as_ref() {
            if tx.send(job).is_ok() {
                return;
            }
        }
        // Se `run_until` já encerrou (ou teste unitário sem roda), não há tasks
        // órfãs a criar.
        tracing::debug!("roda de manutenção pós-terminal inativa; job descartado no shutdown");
    }

    /// Roda única agrupada de manutenção pós-terminal (Fase 919 A2, Caminho C):
    /// substitui ~10.000 `tokio::spawn` concorrentes sob alta taxa por UMA única
    /// task orientada a heap temporal, com coalescência de 10 ms e desligamento
    /// limpo junto ao `background: JoinSet` de `run_until`.
    async fn run_terminal_maintenance_wheel(
        dataspace: Arc<DataSpace>,
        writer_pool: Arc<WriterPool>,
        metrics: Arc<RepublishMetrics>,
        mut rx: tokio::sync::mpsc::UnboundedReceiver<TerminalJob>,
    ) {
        let mut next_id: u64 = 1;
        let mut entries: HashMap<u64, TerminalEntry> = HashMap::new();
        let mut schedule: BinaryHeap<Reverse<(Instant, u64, u8)>> = BinaryHeap::new();

        let register_job = |job: TerminalJob,
                            next_id: &mut u64,
                            entries: &mut HashMap<u64, TerminalEntry>,
                            schedule: &mut BinaryHeap<Reverse<(Instant, u64, u8)>>,
                            metrics: &RepublishMetrics| {
            let now = Instant::now();
            let republish_deadline = job.claimed_at + Self::TERMINAL_REPUBLISH_WINDOW;
            let dispose_deadline = job.dispose_after.map(|d| now + d);
            let first_event = if job.ensure_terminal {
                let guard_tick = republish_deadline
                    .checked_sub(Self::TERMINAL_REPUBLISH_GUARD_MARGIN)
                    .unwrap_or(republish_deadline);
                let first_tick = (now + Self::TERMINAL_REPUBLISH_INTERVAL).min(guard_tick);
                if first_tick > now && first_tick < republish_deadline {
                    Some((first_tick, WHEEL_EV_REPUBLISH))
                } else {
                    dispose_deadline.map(|d| (d, WHEEL_EV_DISPOSE))
                }
            } else {
                dispose_deadline.map(|d| (d, WHEEL_EV_DISPOSE))
            };
            let Some((due, kind)) = first_event else {
                return;
            };
            let id = *next_id;
            *next_id = next_id.wrapping_add(1);
            entries.insert(
                id,
                TerminalEntry {
                    task: job.task,
                    emitted_seqs: job.emitted_seqs,
                    republish_deadline,
                    dispose_deadline,
                    attempts: 0,
                    skipped: 0,
                },
            );
            schedule.push(Reverse((due, id, kind)));
            metrics.enqueued_total.fetch_add(1, Ordering::Relaxed);
            metrics
                .active_entries
                .store(entries.len() as u64, Ordering::Relaxed);
        };

        let finish_republish_phase =
            |id: u64,
             entries: &mut HashMap<u64, TerminalEntry>,
             schedule: &mut BinaryHeap<Reverse<(Instant, u64, u8)>>,
             metrics: &RepublishMetrics| {
                if let Some(entry) = entries.get(&id) {
                    if entry.attempts > 0 || entry.skipped > 0 {
                        tracing::info!(
                            task_id = %entry.task.task_id,
                            attempts = entry.attempts,
                            skipped = entry.skipped,
                            "terminal republicado dentro da janela do lease"
                        );
                    }
                    if let Some(target) = entry.dispose_deadline {
                        schedule.push(Reverse((target, id, WHEEL_EV_DISPOSE)));
                        return;
                    }
                }
                entries.remove(&id);
                metrics
                    .active_entries
                    .store(entries.len() as u64, Ordering::Relaxed);
            };

        loop {
            let next_due = schedule.peek().map(|Reverse((due, _, _))| *due);
            match next_due {
                None => {
                    let Some(job) = rx.recv().await else {
                        break;
                    };
                    register_job(job, &mut next_id, &mut entries, &mut schedule, &metrics);
                    for _ in 0..64 {
                        match rx.try_recv() {
                            Ok(j) => {
                                register_job(j, &mut next_id, &mut entries, &mut schedule, &metrics)
                            }
                            Err(_) => break,
                        }
                    }
                }
                Some(due) => {
                    let sleep_fut = tokio::time::sleep_until(tokio::time::Instant::from_std(due));
                    tokio::pin!(sleep_fut);
                    tokio::select! {
                        maybe_job = rx.recv() => {
                            let Some(job) = maybe_job else {
                                break;
                            };
                            register_job(job, &mut next_id, &mut entries, &mut schedule, &metrics);
                            for _ in 0..64 {
                                match rx.try_recv() {
                                    Ok(j) => register_job(j, &mut next_id, &mut entries, &mut schedule, &metrics),
                                    Err(_) => break,
                                }
                            }
                        }
                        () = &mut sleep_fut => {
                            let cutoff = Instant::now() + WHEEL_COALESCE;
                            let mut processed = 0usize;
                            while processed < 256 {
                                let Some(&Reverse((ev_due, _, _))) = schedule.peek() else {
                                    break;
                                };
                                if ev_due > cutoff {
                                    break;
                                }
                                let Some(Reverse((_, id, kind))) = schedule.pop() else {
                                    break;
                                };
                                processed += 1;
                                if kind == WHEEL_EV_REPUBLISH {
                                    let now = Instant::now();
                                    let Some(entry) = entries.get_mut(&id) else {
                                        continue;
                                    };
                                    if now >= entry.republish_deadline {
                                        finish_republish_phase(id, &mut entries, &mut schedule, &metrics);
                                        continue;
                                    }
                                    let mesh = dataspace.read_task_mesh(&entry.task.task_id).ok().flatten();
                                    let cached = dataspace.caches().read_task(&entry.task.task_id).is_some();
                                    match republish_decision(mesh.as_ref(), &entry.task.assigned_agent, cached) {
                                        Republish::Stop => {
                                            metrics.decisions_stop.fetch_add(1, Ordering::Relaxed);
                                            tracing::info!(
                                                task_id = %entry.task.task_id,
                                                status = mesh.as_ref().map(|t| t.status),
                                                "terminal publicado por outro dono; republish encerrado"
                                            );
                                            finish_republish_phase(id, &mut entries, &mut schedule, &metrics);
                                        }
                                        Republish::Skip => {
                                            metrics.decisions_skip.fetch_add(1, Ordering::Relaxed);
                                            entry.skipped += 1;
                                            let guard_tick = entry
                                                .republish_deadline
                                                .checked_sub(Self::TERMINAL_REPUBLISH_GUARD_MARGIN)
                                                .unwrap_or(entry.republish_deadline);
                                            let next_tick = (now + Self::TERMINAL_REPUBLISH_INTERVAL).min(guard_tick);
                                            if next_tick > now + Duration::from_millis(50) && next_tick < entry.republish_deadline {
                                                schedule.push(Reverse((next_tick, id, WHEEL_EV_REPUBLISH)));
                                            } else {
                                                finish_republish_phase(id, &mut entries, &mut schedule, &metrics);
                                            }
                                        }
                                        Republish::Rewrite => {
                                            metrics.decisions_rewrite.fetch_add(1, Ordering::Relaxed);
                                            entry.attempts += 1;
                                            let task_clone = entry.task.clone();
                                            let task_id = entry.task.task_id.clone();
                                            let repub_deadline = entry.republish_deadline;
                                            if let Err(e) = dataspace.write_task(task_clone).await {
                                                tracing::warn!(task_id, error = %e, "republish do terminal falhou");
                                            }
                                            let now_after = Instant::now();
                                            let guard_tick = repub_deadline
                                                .checked_sub(Self::TERMINAL_REPUBLISH_GUARD_MARGIN)
                                                .unwrap_or(repub_deadline);
                                            let next_tick = (now_after + Self::TERMINAL_REPUBLISH_INTERVAL).min(guard_tick);
                                            if next_tick > now_after + Duration::from_millis(50) && next_tick < repub_deadline {
                                                schedule.push(Reverse((next_tick, id, WHEEL_EV_REPUBLISH)));
                                            } else {
                                                finish_republish_phase(id, &mut entries, &mut schedule, &metrics);
                                            }
                                        }
                                    }
                                } else {
                                    // WHEEL_EV_DISPOSE
                                    let Some(entry) = entries.remove(&id) else {
                                        continue;
                                    };
                                    metrics.active_entries.store(entries.len() as u64, Ordering::Relaxed);
                                    let task_id = entry.task.task_id;
                                    if let Err(e) = dataspace.dispose_task_sync(&task_id) {
                                        tracing::debug!(task_id, error = %e, "dispose_task_sync pós-terminal falhou");
                                    }
                                    if !entry.emitted_seqs.is_empty() {
                                        match writer_pool.submit(WriteRequest::DisposeOutputs(
                                            task_id.clone(),
                                            entry.emitted_seqs.into_vec(),
                                        )) {
                                            Ok(()) => {
                                                metrics.dispose_submitted.fetch_add(1, Ordering::Relaxed);
                                            }
                                            Err(e) => {
                                                metrics.dispose_rejected.fetch_add(1, Ordering::Relaxed);
                                                tracing::warn!(
                                                    task_id,
                                                    error = %e,
                                                    "DisposeOutputs rejeitado pelo writer_pool"
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        metrics.active_entries.store(0, Ordering::Relaxed);
    }

    /// T-820-09: publica FAILED best-effort em caminhos de erro pós-claim.
    /// Pré-condição: o claim foi CONFIRMADO — o agente é o dono da instância,
    /// então o write normal (`write_task`, strength de agente) é o correto e
    /// preserva o ownership (o `write_task_without_ownership` é papel do
    /// reaper do orchestrator, que não é dono). Nunca propaga erro: se o
    /// write terminal também falhar, registra no log (não há mais o que
    /// fazer aqui — o reaper de progresso do orchestrator é a rede de
    /// segurança).
    async fn publish_failed_best_effort(&self, task: &Task, cause: String) {
        let mut failed = task.clone();
        failed.status = 4; // FAILED
        failed.completed_at_ns = now_ns();
        failed.finish_reason = cause.clone();
        if let Err(e) = self.dataspace.write_task(failed).await {
            tracing::warn!(
                task_id = %task.task_id,
                error = %e,
                cause = %cause,
                "falha ao publicar FAILED best-effort — task pode ficar sem terminalidade"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claim::Specialization;

    #[test]
    fn rejects_zero_slots_before_opening_dds() {
        let result = AgentDds::new(AgentConfig {
            agent_id: "agent".into(),
            hostname: "host".into(),
            model: "model".into(),
            specialization: Specialization::Text,
            slots: 0,
            dds_domain: 0,
            target_agent_prefix: String::new(),
        });

        assert!(result.is_err());
    }

    /// T-914-12: a republicação não recria chave de terminal que já saiu do
    /// cache local sob pressão; e continua reescrevendo nos outros casos.
    #[test]
    fn republish_pula_quando_o_terminal_ja_saiu_do_cache_local() {
        let terminal = Task {
            status: 3,
            assigned_agent: "agente".into(),
            ..Task::default()
        };
        assert_eq!(
            republish_decision(Some(&terminal), "agente", false),
            Republish::Skip,
            "terminal no mesh e fora do cache local: reescrever só recriaria a chave"
        );
        assert_eq!(
            republish_decision(Some(&terminal), "agente", true),
            Republish::Rewrite
        );
        assert_eq!(
            republish_decision(Some(&terminal), "outro", true),
            Republish::Stop
        );
        assert_eq!(
            republish_decision(None, "agente", false),
            Republish::Rewrite
        );
        let pending = Task {
            status: 0,
            assigned_agent: "agente".into(),
            ..Task::default()
        };
        assert_eq!(
            republish_decision(Some(&pending), "agente", false),
            Republish::Rewrite
        );
    }

    #[test]
    fn emitted_seqs_stays_contiguous_without_heap_and_falls_back_on_gaps() {
        let mut s = EmittedSeqs::Empty;
        assert!(s.is_empty());
        s.push(10);
        s.push(11);
        s.push(12);
        assert_eq!(
            s,
            EmittedSeqs::Contiguous {
                start: 10,
                count: 3
            }
        );
        assert_eq!(s.clone().into_vec(), vec![10, 11, 12]);

        // Lacuna promove para Sparse sem perder itens anteriores
        s.push(15);
        assert_eq!(s, EmittedSeqs::Sparse(vec![10, 11, 12, 15]));
        assert_eq!(s.into_vec(), vec![10, 11, 12, 15]);
    }
}
