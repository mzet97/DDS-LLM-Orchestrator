//! Caches concorrentes por tópico (T-303, REQ-304/REQ-306).
//!
//! - `Arc<T>` imutável: leitores recebem snapshot consistente, sem lock de leitura.
//! - `DashMap` sharded: escrita de task não serializa com leitura de agente.
//! - **Regressão bloqueada por construção, sem monotonia de timestamp**: os
//!   upserts rejeitam *regressão de estado* (ver [`supersedes`]) e, FORA de
//!   regressão, aplicam **last-write-wins por chegada** — deliberado, porque é
//!   assim que a arbitragem de Exclusive Ownership do mesh se reflete nos
//!   caches dos dois lados (o vencedor chega por último e sobrescreve; usar
//!   "maior timestamp" faria cada lado manter o próprio claim → execução
//!   dupla). Ver o doc de [`supersedes`] e a revisão T-820-06/P3 (o header
//!   antigo dizia "empate pelo maior timestamp", o que contradizia o corpo).
//! - **Admissão explícita (T-820-06, generalização do RUST-CACHE-006)**: todo
//!   upsert devolve `(Arc<T>, bool)` — o `bool` diz se a amostra está DE FATO
//!   no cache (recuperável via `read_*`). Streams só entregam amostras
//!   aceitas; entregar rejeitadas reproduz o sintoma que motivou o fix de
//!   tasks (consumidor recebe algo que `read_*` nunca devolve), replicado
//!   antes nos outros 17 tópicos.

use dashmap::mapref::entry::Entry;
use dashmap::DashMap;
use dds_contract::generated::dds_llm_orchestrator::{
    AgentState, ContextSnapshot, ContextUpdate, DiscoveryEvent, ExecutionTraceEvent, QoSMetric,
    QoSRoutingProfile, QoSViolation, SecurityPolicySnapshot, SecurityPolicyUpdate,
    StudioNodePresence, SystemMetric, Task, TaskOutput, ToolCallRequest,
};
use dds_contract::generated::orchestrator::{
    LLMInferenceError, LLMInferenceRequest, LLMInferenceResult, ServerStatus,
};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};
use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Máximo de chunks por task em caches Vec (outputs, llm_results, etc.).
/// Evita crescimento indefinido sob carga sustentada.
/// `pub(crate)`: fonte única para o cap espelhado no mock (`in_memory.rs`,
/// T-820-07) — os dois lados devem evoluir juntos.
/// Elevado de 256 para 8192 em 2026-12-09: respostas reais em streaming
/// chegam a centenas de chunks (121-474 medidos no piloto cloud) e a
/// política anterior descartava o chunk MAIS ANTIGO, producing um buraco de
/// `seq_num` que a montagem de artefato trata como stream incompleto (falha
/// tipada do no). Com o cap antigo, todo workflow cuja resposta passasse de
/// 256 chunks falhava no caminho ativo.
pub(crate) const MAX_CHUNKS_PER_KEY: usize = 8192;

/// Máximo de tasks no cache principal. Evita OOM sob carga sustentada.
/// Tasks além deste limite são rejeitadas (melhor que crashar).
/// Cap "soft": a checagem ocorre antes do `entry()` para não segurar o
/// guard de shard chamando `len()` (deadlock) — sob corrida de primeiras
/// inserções o mapa pode exceder o limite por poucas entradas, o que é
/// aceitável para um limite de proteção de memória.
/// `pub(crate)`: fonte única para o cap espelhado no mock (T-820-07).
pub(crate) const MAX_TASKS_IN_CACHE: usize = 2048;

/// Variável que troca a capacidade em tempo de execução (fase 914,
/// REQ-914-02): inteiro maior que zero. Ausente ou inválida, vale
/// [`MAX_TASKS_IN_CACHE`]. A capacidade NÃO é a correção da barreira de 2.048 —
/// a correção é a evicção sob pressão em [`TopicCaches::upsert_task`]; a
/// variável só deixa o teto de memória ajustável ao processo.
pub const MAX_TASKS_IN_CACHE_ENV: &str = "DDS_MAX_TASKS_IN_CACHE";

/// Capacidade lida do conteúdo de [`MAX_TASKS_IN_CACHE_ENV`].
pub(crate) fn parse_max_tasks(valor: Option<&str>) -> usize {
    let Some(valor) = valor.map(str::trim).filter(|v| !v.is_empty()) else {
        return MAX_TASKS_IN_CACHE;
    };
    match valor.parse::<usize>() {
        Ok(n) if n > 0 => n,
        _ => {
            tracing::warn!(
                valor,
                default = MAX_TASKS_IN_CACHE,
                "capacidade do cache de tasks inválida; usando o default"
            );
            MAX_TASKS_IN_CACHE
        }
    }
}

/// Teto EXPLÍCITO de bytes por task no cache de `TaskOutput` (FIX12):
/// 32 MiB — ~8× o stream de 1M tokens (≈4 MB de texto) medido com
/// coalescência. Antes só havia tetos por CONTAGEM (chunks e chaves).
pub(crate) const MAX_OUTPUT_BYTES_PER_KEY: usize = 32 * 1024 * 1024;

/// Teto EXPLÍCITO global de bytes do cache de `TaskOutput` (FIX12): 256 MiB
/// por processo. Estourar rejeita a admissão de forma tipada — nunca
/// descarta em silêncio nem cresce sem limite.
pub(crate) const MAX_OUTPUT_BYTES_TOTAL: usize = 256 * 1024 * 1024;

/// Máximo de instalações de Studio no cache de presença (T-890, 19º tópico
/// `Studio.NodePresence`). Presença é um mapa pequeno por natureza (uma
/// entrada por instalação, heartbeat sobrescreve a instância @key) — cap
/// dedicado bem abaixo do cap de tasks protege contra `node_id` forjado
/// inundando o cache sem sacrificar o inventário real de um laboratório.
/// Mesma semântica "soft" de [`MAX_TASKS_IN_CACHE`]: checagem antes do
/// `entry()`, corrida de primeiras inserções pode exceder por poucas.
pub(crate) const MAX_STUDIO_PRESENCES: usize = 256;

/// TTL de tasks terminais quando o cache está sob pressão (cap atingido):
/// antes de rejeitar uma task nova, o upsert tenta aliviar terminais com
/// mais de 30 s (mesmo valor usado pelo sweeper do orquestrador).
/// `pub(crate)`: o mock `InMemoryDataSpace` reusa a mesma semântica para
/// espelhar o comportamento do cache real (T-820-07).
pub(crate) const TERMINAL_TTL_UNDER_PRESSURE: std::time::Duration =
    std::time::Duration::from_secs(30);

/// `DashMap` com `ahash` (Fase 2 do `docs/history/OPTIMIZATION_PLAN.md`) em vez do hasher
/// default (`RandomState`/SipHash) — os caches de tópico são lookup/insert de
/// alta frequência no hot path (claim loop, writer pool, control loop).
pub type FastMap<K, V> = DashMap<K, V, ahash::RandomState>;

pub type ArcTask = Arc<Task>;
pub type ArcAgentState = Arc<AgentState>;
pub type ArcTaskOutput = Arc<TaskOutput>;
pub type ArcLLMRequest = Arc<LLMInferenceRequest>;
pub type ArcLLMResult = Arc<LLMInferenceResult>;
pub type ArcLLMError = Arc<LLMInferenceError>;
pub type ArcContextSnapshot = Arc<ContextSnapshot>;
pub type ArcContextUpdate = Arc<ContextUpdate>;
pub type ArcToolCallRequest = Arc<ToolCallRequest>;
pub type ArcExecutionTraceEvent = Arc<ExecutionTraceEvent>;
pub type ArcSecurityPolicySnapshot = Arc<SecurityPolicySnapshot>;
pub type ArcSecurityPolicyUpdate = Arc<SecurityPolicyUpdate>;
pub type ArcQoSRoutingProfile = Arc<QoSRoutingProfile>;
pub type ArcQoSMetric = Arc<QoSMetric>;
pub type ArcQoSViolation = Arc<QoSViolation>;
pub type ArcDiscoveryEvent = Arc<DiscoveryEvent>;
pub type ArcSystemMetric = Arc<SystemMetric>;
pub type ArcServerStatus = Arc<ServerStatus>;
/// T-890: presença de instalação do Studio (19º tópico).
pub type ArcStudioNodePresence = Arc<StudioNodePresence>;

/// Bytes contabilizados de um chunk de `TaskOutput` (FIX12): conteúdo +
/// chaves + overhead fixo estimado dos campos escalares.
pub(crate) fn output_chunk_bytes(o: &TaskOutput) -> usize {
    o.content.len() + o.task_id.len() + o.agent_id.len() + 32
}

/// Dedup por `seq_num` e contabilidade no orçamento, sobre a entrada que já
/// existe na task. `false` = o orçamento recusou e nada foi alterado.
///
/// É o mesmo passo no cache real ([`TopicCaches::push_output`]) e no mock
/// `InMemoryDataSpace` (T-914-07), para os dois negarem a mesma amostra.
pub(crate) fn push_chunk(
    entry: &mut BTreeMap<u32, ArcTaskOutput>,
    arc: &ArcTaskOutput,
    chunk_bytes: usize,
    budget: &OutputBudget,
) -> bool {
    let antigo = entry
        .get(&arc.seq_num)
        .map(|o| (output_chunk_bytes(o), o.emitted_at_ns));
    match antigo {
        // Reentrega atrasada: fica a amostra que já está; nada muda no cache nem
        // no orçamento. Vale como aceita só se a troca coubesse (como antes).
        Some((old, emitido)) if arc.emitted_at_ns < emitido => {
            budget.fits_replacing(&arc.task_id, old, chunk_bytes)
        }
        // Troca do mesmo `seq_num`: conta líquido — o dedup não pode ser barrado
        // pelo próprio chunk que substitui. Estourar rejeita a admissão de forma
        // tipada: a amostra nova NÃO fica legível e a antiga continua lá.
        Some((old, _)) => {
            if !budget.replace(&arc.task_id, old, chunk_bytes) {
                return false;
            }
            entry.insert(arc.seq_num, Arc::clone(arc));
            true
        }
        // Chunk novo: a reserva decide antes de entrar; no cap de chunks por
        // chave sai o mais antigo e seus bytes voltam ao orçamento.
        None => {
            if !budget.reserve(&arc.task_id, chunk_bytes) {
                return false;
            }
            if entry.len() >= MAX_CHUNKS_PER_KEY {
                if let Some((_, removed)) = entry.pop_first() {
                    budget.replace(&arc.task_id, output_chunk_bytes(&removed), 0);
                }
            }
            entry.insert(arc.seq_num, Arc::clone(arc));
            true
        }
    }
}

/// Contabilidade de bytes do cache de `TaskOutput` (FIX12).
///
/// Tetos EXPLÍCITOS por task e global. Estourar **rejeita a admissão** de
/// forma tipada (o chamador recebe `accepted == false` e a montagem do
/// artefato vira `SeqGap`) — nunca descarta em silêncio. A decisão e a
/// atualização são uma operação só ([`OutputBudget::reserve`] e
/// [`OutputBudget::replace`]): a chave fica sob o guard do shard e o total só
/// muda por `compare_exchange`, então nenhum conjunto de reservas concorrentes
/// passa do teto (T-914-07). Antes a checagem e a soma eram duas chamadas e o
/// teto era "soft" por algumas amostras.
pub struct OutputBudget {
    per_key: FastMap<String, usize>,
    total: AtomicU64,
    peak: AtomicU64,
    per_key_cap: usize,
    total_cap: usize,
}

impl Default for OutputBudget {
    fn default() -> Self {
        Self::with_caps(MAX_OUTPUT_BYTES_PER_KEY, MAX_OUTPUT_BYTES_TOTAL)
    }
}

impl OutputBudget {
    /// Tetos explícitos (testes usam tetos pequenos; produção usa o default).
    pub fn with_caps(per_key_cap: usize, total_cap: usize) -> Self {
        Self {
            per_key: FastMap::default(),
            total: AtomicU64::new(0),
            peak: AtomicU64::new(0),
            per_key_cap,
            total_cap,
        }
    }

    /// Reserva `bytes` para `task_id` se couber nos dois tetos. `false` = não
    /// coube e nada mudou (a chave nem chega a nascer).
    pub fn reserve(&self, task_id: &str, bytes: usize) -> bool {
        if bytes > self.per_key_cap {
            return false;
        }
        if let Some(mut cur) = self.per_key.get_mut(task_id) {
            return self.grow(&mut cur, bytes);
        }
        match self.per_key.entry(task_id.to_string()) {
            // Outra thread criou a chave entre o `get_mut` e o `entry`.
            Entry::Occupied(mut occupied) => self.grow(occupied.get_mut(), bytes),
            Entry::Vacant(vacant) => {
                if !self.take_total(bytes as u64) {
                    return false;
                }
                vacant.insert(bytes);
                true
            }
        }
    }

    /// Troca líquida sob os dois tetos: saem `removed` bytes e entram `added`.
    /// `false` = a troca não coube e nada mudou. É a operação do dedup por
    /// `seq_num` — o chunk novo não pode ser barrado pelo próprio chunk que
    /// substitui — e da saída de bytes (`added == 0`: chunk que saiu do cap).
    pub fn replace(&self, task_id: &str, removed: usize, added: usize) -> bool {
        if added > self.per_key_cap {
            return false;
        }
        if let Some(mut cur) = self.per_key.get_mut(task_id) {
            return self.swap(&mut cur, removed, added);
        }
        match self.per_key.entry(task_id.to_string()) {
            Entry::Occupied(mut occupied) => self.swap(occupied.get_mut(), removed, added),
            Entry::Vacant(vacant) => {
                if !self.take_total(added as u64) {
                    return false;
                }
                vacant.insert(added);
                true
            }
        }
    }

    /// Só a decisão de [`Self::replace`], sem aplicar. Existe para o único caso
    /// em que nada há a aplicar — a reentrega atrasada do mesmo `seq_num`, que
    /// fica com a amostra que já está. Não serve para decidir e aplicar em
    /// passos: para isso são `reserve` e `replace`.
    fn fits_replacing(&self, task_id: &str, removed: usize, added: usize) -> bool {
        if added > self.per_key_cap {
            return false;
        }
        let cur = self.per_key.get(task_id).map(|v| *v).unwrap_or(0);
        let liquido_chave = cur.saturating_sub(removed).saturating_add(added);
        if liquido_chave > self.per_key_cap {
            return false;
        }
        match added.cmp(&removed) {
            std::cmp::Ordering::Greater => {
                let cresce = (added - removed) as u64;
                self.total.load(Ordering::Relaxed).saturating_add(cresce) <= self.total_cap as u64
            }
            _ => true,
        }
    }

    /// Chave existente: soma `bytes` se couberem nos dois tetos.
    fn grow(&self, cur: &mut usize, bytes: usize) -> bool {
        if cur.saturating_add(bytes) > self.per_key_cap || !self.take_total(bytes as u64) {
            return false;
        }
        *cur += bytes;
        true
    }

    /// Chave existente: aplica a troca líquida se couber nos dois tetos.
    fn swap(&self, cur: &mut usize, removed: usize, added: usize) -> bool {
        let liquido = cur.saturating_sub(removed).saturating_add(added);
        if liquido > self.per_key_cap {
            return false;
        }
        match added.cmp(&removed) {
            std::cmp::Ordering::Greater => {
                if !self.take_total((added - removed) as u64) {
                    return false;
                }
            }
            std::cmp::Ordering::Less => self.drop_total((removed - added) as u64),
            std::cmp::Ordering::Equal => {}
        }
        *cur = liquido;
        true
    }

    /// Soma `bytes` ao total só se ele continuar no teto. `compare_exchange`
    /// em laço: o total pode mudar entre a leitura e a troca, e a decisão é
    /// refeita sobre o valor visto.
    fn take_total(&self, bytes: u64) -> bool {
        let mut visto = self.total.load(Ordering::Relaxed);
        loop {
            let Some(proximo) = visto.checked_add(bytes) else {
                return false;
            };
            if proximo > self.total_cap as u64 {
                return false;
            }
            match self.total.compare_exchange_weak(
                visto,
                proximo,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => {
                    self.peak.fetch_max(proximo, Ordering::Relaxed);
                    return true;
                }
                Err(atual) => visto = atual,
            }
        }
    }

    // `fetch_update` foi renomeado para `try_update` no nightly; o stable do
    // projeto ainda nao expoe o novo nome. O allow mantem os jobs de Miri e
    // ASan (nightly, `-D warnings`) compilando sem mudar o comportamento.
    #[allow(deprecated)]
    fn drop_total(&self, bytes: u64) {
        let _ = self
            .total
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
                Some(cur.saturating_sub(bytes))
            });
    }

    #[allow(deprecated)]
    pub fn remove_key(&self, task_id: &str) {
        if let Some((_, bytes)) = self.per_key.remove(task_id) {
            let _ = self
                .total
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
                    Some(cur.saturating_sub(bytes as u64))
                });
        }
    }

    pub fn clear(&self) {
        self.per_key.clear();
        self.total.store(0, Ordering::Relaxed);
    }

    /// Bytes contabilizados no momento.
    pub fn total(&self) -> u64 {
        self.total.load(Ordering::Relaxed)
    }

    /// Pico histórico de bytes (métrica de memória — nunca zera).
    pub fn peak(&self) -> u64 {
        self.peak.load(Ordering::Relaxed)
    }

    /// Bytes contabilizados de uma task.
    pub fn of(&self, task_id: &str) -> usize {
        self.per_key.get(task_id).map(|v| *v).unwrap_or(0)
    }
}

/// Por que uma amostra de task não entrou no cache (fase 914, REQ-914-02).
///
/// A recusa deixa de ser um `bool`: quem lê o resultado (o `stream_tasks`, o
/// diagnóstico) sabe distinguir "cheio só de ativas" de qualquer outro motivo
/// que venha a existir, e cada motivo tem contador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    /// O cache de tasks está no teto e não há tarefa terminal a remover: tudo
    /// o que está lá está ativo (PENDING, ASSIGNED ou RUNNING). Tarefa ativa
    /// nunca sai para dar lugar a outra.
    CacheFullActive,
}

impl RejectReason {
    pub fn as_str(self) -> &'static str {
        match self {
            RejectReason::CacheFullActive => "CacheFullActive",
        }
    }
}

/// Qual cache recusou a admissão (fase 914, REQ-914-02): um contador por tópico,
/// para a perda sob saturação ser atribuída ao cache certo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CacheKind {
    Tasks,
    Outputs,
    Agents,
    LlmRequests,
    LlmResults,
    LlmErrors,
    ContextSnapshots,
    ContextUpdates,
    ToolCalls,
    ExecutionTraces,
    SecuritySnapshots,
    SecurityUpdates,
    QosRouting,
    QosMetrics,
    QosViolations,
    DiscoveryEvents,
    SystemMetrics,
    ServerStatus,
    StudioPresences,
}

impl CacheKind {
    /// Todos os caches, na ordem dos contadores.
    pub const ALL: [CacheKind; 19] = [
        CacheKind::Tasks,
        CacheKind::Outputs,
        CacheKind::Agents,
        CacheKind::LlmRequests,
        CacheKind::LlmResults,
        CacheKind::LlmErrors,
        CacheKind::ContextSnapshots,
        CacheKind::ContextUpdates,
        CacheKind::ToolCalls,
        CacheKind::ExecutionTraces,
        CacheKind::SecuritySnapshots,
        CacheKind::SecurityUpdates,
        CacheKind::QosRouting,
        CacheKind::QosMetrics,
        CacheKind::QosViolations,
        CacheKind::DiscoveryEvents,
        CacheKind::SystemMetrics,
        CacheKind::ServerStatus,
        CacheKind::StudioPresences,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            CacheKind::Tasks => "Tasks",
            CacheKind::Outputs => "Outputs",
            CacheKind::Agents => "Agents",
            CacheKind::LlmRequests => "LlmRequests",
            CacheKind::LlmResults => "LlmResults",
            CacheKind::LlmErrors => "LlmErrors",
            CacheKind::ContextSnapshots => "ContextSnapshots",
            CacheKind::ContextUpdates => "ContextUpdates",
            CacheKind::ToolCalls => "ToolCalls",
            CacheKind::ExecutionTraces => "ExecutionTraces",
            CacheKind::SecuritySnapshots => "SecuritySnapshots",
            CacheKind::SecurityUpdates => "SecurityUpdates",
            CacheKind::QosRouting => "QosRouting",
            CacheKind::QosMetrics => "QosMetrics",
            CacheKind::QosViolations => "QosViolations",
            CacheKind::DiscoveryEvents => "DiscoveryEvents",
            CacheKind::SystemMetrics => "SystemMetrics",
            CacheKind::ServerStatus => "ServerStatus",
            CacheKind::StudioPresences => "StudioPresences",
        }
    }
}

/// Resultado explícito do upsert de task (RUST-CACHE-006).
///
/// Antes desta revisão, `upsert_task` retornava `Arc<Task>` mesmo quando o
/// cache estava cheio e a amostra NÃO tinha sido inserida — o `stream_tasks`
/// entregava uma task que `read_task`/`confirm_ownership` jamais encontrariam,
/// fazendo claims válidos falharem permanentemente após a saturação.
pub enum TaskUpsert {
    /// A amostra está no cache (inserida, substituída ou mantida): o Arc
    /// retornado é o conteúdo vencedor e é imediatamente legível via
    /// `read_task`.
    Accepted(ArcTask),
    /// Cache no teto mesmo depois das duas passadas de evicção (terminais
    /// além da retenção e terminal mais antiga): a amostra NÃO está no cache.
    /// Só acontece com o cache todo ativo. O chamador não deve entregá-la ao
    /// consumidor.
    Rejected { task: ArcTask, reason: RejectReason },
}

impl TaskUpsert {
    /// `true` quando a amostra entregue é recuperável do cache.
    pub fn is_accepted(&self) -> bool {
        matches!(self, TaskUpsert::Accepted(_))
    }

    /// Motivo de a amostra não ter entrado (`None` quando entrou).
    pub fn rejection_reason(&self) -> Option<RejectReason> {
        match self {
            TaskUpsert::Accepted(_) => None,
            TaskUpsert::Rejected { reason, .. } => Some(*reason),
        }
    }

    /// Consome o resultado e devolve o Arc (vencedor ou rejeitado).
    pub fn into_arc(self) -> ArcTask {
        match self {
            TaskUpsert::Accepted(t) | TaskUpsert::Rejected { task: t, .. } => t,
        }
    }
}

impl Deref for TaskUpsert {
    type Target = ArcTask;
    fn deref(&self) -> &ArcTask {
        match self {
            TaskUpsert::Accepted(t) | TaskUpsert::Rejected { task: t, .. } => t,
        }
    }
}

/// Variante com cap explícito (T-890): mapas pequenos por design (ex. presença
/// de Studio) usam cap dedicado em vez do cap geral de tasks. Mesma semântica
/// "soft" de [`TopicCaches::accepts_key`].
fn cache_accepts_key_with_cap<V>(cache: &FastMap<String, V>, key: &str, cap: usize) -> bool {
    cache.contains_key(key) || cache.len() < cap
}

/// Limites de capacidade dos caches (fase 914, REQ-914-02).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheLimits {
    /// Teto de chaves de tasks. Os demais caches de uma chave por task herdam
    /// o mesmo valor.
    pub max_tasks: usize,
}

impl Default for CacheLimits {
    fn default() -> Self {
        Self {
            max_tasks: parse_max_tasks(std::env::var(MAX_TASKS_IN_CACHE_ENV).ok().as_deref()),
        }
    }
}

/// Relógio de sistema em ns desde a epoch (o usado quando nenhum foi injetado).
fn system_now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}

/// Caches do DataSpace (um por processo).
#[derive(Default)]
pub struct TopicCaches {
    // Tópicos originais (3)
    pub tasks: FastMap<String, ArcTask>,
    pub agents: FastMap<String, ArcAgentState>,
    pub outputs: FastMap<String, BTreeMap<u32, ArcTaskOutput>>,

    // Runtime telemetry (2)
    pub system_metrics: FastMap<String, ArcSystemMetric>,
    pub server_status: FastMap<String, ArcServerStatus>,

    // Tópicos LLM (3)
    pub llm_requests: FastMap<String, ArcLLMRequest>,
    pub llm_results: FastMap<String, BTreeMap<u32, ArcLLMResult>>,
    pub llm_errors: FastMap<String, ArcLLMError>,

    // Tópicos Context (2)
    pub context_snapshots: FastMap<String, ArcContextSnapshot>,
    /// `VecDeque` (P2 do review de 2026-12-18): com o cap de
    /// [`MAX_CHUNKS_PER_KEY`] atingido, cada inserção fazia `Vec::remove(0)` —
    /// um memmove de 8.191 ponteiros por amostra. O mesmo vale para
    /// `execution_traces` e `security_updates`.
    pub context_updates: FastMap<String, VecDeque<ArcContextUpdate>>,

    // Tópicos ToolCall (1)
    pub tool_calls: FastMap<String, ArcToolCallRequest>,

    // Tópicos ExecutionTrace (1)
    pub execution_traces: FastMap<String, VecDeque<ArcExecutionTraceEvent>>,

    // Tópicos Security (2)
    pub security_snapshots: FastMap<String, ArcSecurityPolicySnapshot>,
    pub security_updates: FastMap<String, VecDeque<ArcSecurityPolicyUpdate>>,

    // Tópicos QoS (3)
    pub qos_routing: FastMap<String, ArcQoSRoutingProfile>,
    pub qos_metrics: FastMap<String, ArcQoSMetric>,
    pub qos_violations: FastMap<String, ArcQoSViolation>,
    pub discovery_events: FastMap<String, ArcDiscoveryEvent>,

    // Tópico Studio.NodePresence (1 — T-890)
    pub studio_node_presences: FastMap<String, ArcStudioNodePresence>,

    /// Contabilidade de bytes dos outputs (FIX12).
    output_budget: OutputBudget,

    /// Limites de capacidade (fase 914, REQ-914-02): o default é
    /// [`MAX_TASKS_IN_CACHE`] ou o que [`MAX_TASKS_IN_CACHE_ENV`] disser.
    limits: CacheLimits,

    /// Relógio injetável (fase 914): `None` = relógio de sistema. Os testes
    /// fixam o tempo para exercitar a retenção sem esperar.
    now_ns: Option<fn() -> u64>,

    /// Serializa quem abre vaga sob pressão (fase 914) e mantém o índice
    /// ordenado de terminais O(log N) + fila de chaves de outputs (Fase 919 A2),
    /// evitando duas varreduras O(N) em `tasks` e o clone de todas as chaves em
    /// `outputs` a cada inserção sob teto.
    ///
    /// Ordem de travas (invariante): nenhum guard de shard de `tasks`/`outputs`
    /// é mantido ao adquirir `evict_state` (sempre `evict_state` -> shard).
    evict_state: parking_lot::Mutex<EvictIndex>,

    // Contadores diagnósticos de evicção (Fase 919 A2).
    make_room_calls: AtomicU64,
    make_room_index_hits: AtomicU64,
    make_room_fallback_scans: AtomicU64,
    make_room_outputs_calls: AtomicU64,
    make_room_outputs_fast_hits: AtomicU64,
    make_room_outputs_fallback_scans: AtomicU64,

    // Contadores de pressão do cache de tasks (RUST-CACHE-006).
    tasks_rejected: AtomicU64,
    tasks_evicted: AtomicU64,
    /// Rejeições de admissão nos DEMAIS caches (T-820-06) — qualquer upsert
    /// que devolve `(_, false)` incrementa aqui, para que a perda não seja
    /// silenciosa como era antes da generalização do RUST-CACHE-006.
    rejections: AtomicU64,
    /// Amostras de `TaskOutput` rejeitadas pelo teto de bytes (FIX12) —
    /// o `warn!` detalhado é limitado por este contador (P2 do review de
    /// 2026-12-18).
    output_bytes_rejected: AtomicU64,
    /// Rejeições de admissão por cache (fase 914, REQ-914-02), na ordem de
    /// [`CacheKind::ALL`]. Tasks repete `tasks_rejected`; os demais somam
    /// `rejections`.
    rejections_by_kind: [AtomicU64; CacheKind::ALL.len()],
    /// Blocos de tarefa NOVA recusados pelo teto de chaves do cache de outputs,
    /// por estado da tarefa no cache de tasks (T-914-08b), na ordem de
    /// [`OutputKeyTaskState::ALL`]. O total já está em `rejections`.
    output_key_rejections: [AtomicU64; 3],
    /// Chaves que saíram do cache de outputs para abrir vaga (T-914-08b), pelo
    /// estado da tarefa no instante em que saiu. De tarefa ativa é sempre 0.
    output_keys_evicted: [AtomicU64; 3],
}

/// A rejeição N é logada na primeira vez e depois a cada tantas: um `warn!`
/// por amostra rejeitada amplificava o log justamente sob saturação. Os
/// contadores (`task_cache_stats`, [`TopicCaches::cache_rejections`],
/// [`TopicCaches::output_bytes_rejected`]) continuam exatos.
const REJECTION_LOG_EVERY: u64 = 256;

/// Quantas vezes a evicção sob pressão volta a escolher a candidata que saiu
/// ou mudou entre a escolha e a remoção antes de desistir (e recusar). Com os
/// evictores serializados, a candidata só muda por causa de outra via (a
/// limpeza por idade, ou uma tentativa nova naquela task); cada tentativa
/// perdida significa progresso de outro lado, então o teto é folgado e só
/// existe para nenhum caminho do cache poder girar sem fim.
pub(crate) const EVICT_RETRIES: usize = 64;

fn log_rejection(rejected_total: u64) -> bool {
    // Os contadores começam em 1; o `> 0` só fecha a porta para um eventual
    // chamador passando 0 (0 é múltiplo de tudo).
    rejected_total == 1
        || (rejected_total > 0 && rejected_total.is_multiple_of(REJECTION_LOG_EVERY))
}

/// Índice auxiliar protegido por `evict_state` para evicção O(log N) de
/// terminais e O(1) amortizado de outputs órfãos/terminais (Fase 919 A2).
#[derive(Default)]
struct EvictIndex {
    /// Min-heap ordenado por `(completed_at_ns, retry_count, task_id)`.
    /// Pode conter entradas obsoletas; cada pop é revalidado atomicamente
    /// via `remove_terminal_if_unchanged` sob o guard do shard.
    terminals: BinaryHeap<Reverse<(u64, u32, String)>>,
    /// Fila FIFO de chaves recém-inseridas em `outputs`.
    output_keys: VecDeque<String>,
}

impl EvictIndex {
    fn clear(&mut self) {
        self.terminals.clear();
        self.output_keys.clear();
    }
}

/// Métricas diagnósticas do caminho de evicção sob pressão (Fase 919 A2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EvictionPerfStats {
    pub make_room_calls: u64,
    pub make_room_index_hits: u64,
    pub make_room_fallback_scans: u64,
    pub make_room_outputs_calls: u64,
    pub make_room_outputs_fast_hits: u64,
    pub make_room_outputs_fallback_scans: u64,
}

/// Terminal candidata a sair do cache de tasks: é o que a remoção reconfere
/// sob o guard do shard (fase 914, REQ-914-02).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TerminalKey {
    pub task_id: String,
    pub completed_at_ns: u64,
    pub retry_count: u32,
}

impl TerminalKey {
    fn of(task: &Task) -> Self {
        Self {
            task_id: task.task_id.clone(),
            completed_at_ns: task.completed_at_ns,
            retry_count: task.retry_count,
        }
    }
}

impl TopicCaches {
    pub fn new() -> Self {
        Self::default()
    }

    /// Limites de capacidade explícitos (testes usam capacidade pequena).
    pub fn set_limits(&mut self, limits: CacheLimits) {
        self.limits = limits;
    }

    /// Fixa o relógio do cache (testes): `now_ns` devolve nanossegundos desde
    /// a epoch, como o relógio de sistema.
    pub fn set_clock(&mut self, now_ns: fn() -> u64) {
        self.now_ns = Some(now_ns);
    }

    /// Teto de chaves de tasks em vigor.
    pub fn max_tasks(&self) -> usize {
        self.limits.max_tasks
    }

    fn now_ns(&self) -> u64 {
        match self.now_ns {
            Some(clock) => clock(),
            None => system_now_ns(),
        }
    }

    /// Chave nova cabe no cache (ou a chave já existe)? Mesma semântica "soft"
    /// do cap de tasks: a checagem é antes do `entry()`.
    fn accepts_key<V>(&self, cache: &FastMap<String, V>, key: &str) -> bool {
        cache_accepts_key_with_cap(cache, key, self.limits.max_tasks)
    }

    /// Contabiliza uma rejeição de admissão nos caches fora o de tasks e
    /// devolve o Arc rejeitado (o chamador decide descartar; streams NÃO
    /// entregam — T-820-06).
    fn reject<T>(&self, kind: CacheKind, arc: Arc<T>) -> Arc<T> {
        self.rejections_by_kind[kind as usize].fetch_add(1, Ordering::Relaxed);
        let total = self.rejections.fetch_add(1, Ordering::Relaxed) + 1;
        self.reject_counted(arc, total)
    }

    /// Fecha uma rejeição cujo contador genérico JÁ foi incrementado (o
    /// chamador quer logar a causa específica antes).
    fn reject_counted<T>(&self, arc: Arc<T>, rejected_total: u64) -> Arc<T> {
        if log_rejection(rejected_total) {
            tracing::warn!(rejected_total, "cache admission: amostra rejeitada (cap)");
        }
        arc
    }

    /// Total de rejeições de admissão fora o cache de tasks (que tem seus
    /// próprios contadores em [`Self::task_cache_stats`]).
    pub fn cache_rejections(&self) -> u64 {
        self.rejections.load(Ordering::Relaxed)
    }

    /// Amostras de `TaskOutput` rejeitadas pelo teto de bytes (FIX12).
    pub fn output_bytes_rejected(&self) -> u64 {
        self.output_bytes_rejected.load(Ordering::Relaxed)
    }

    /// Rejeições de admissão de UM cache (fase 914, REQ-914-02). Tasks é o
    /// mesmo valor de [`Self::task_cache_stats`] (`tasks_rejected`); as demais
    /// também entram no total de [`Self::cache_rejections`].
    pub fn rejections_of(&self, kind: CacheKind) -> u64 {
        self.rejections_by_kind[kind as usize].load(Ordering::Relaxed)
    }

    /// Rejeições por cache, só as não nulas, na ordem de [`CacheKind::ALL`].
    pub fn rejections_by_kind(&self) -> Vec<(CacheKind, u64)> {
        CacheKind::ALL
            .into_iter()
            .map(|kind| (kind, self.rejections_of(kind)))
            .filter(|(_, n)| *n > 0)
            .collect()
    }

    /// Rejeição pelo teto de bytes dos outputs: loga a causa na primeira vez
    /// e depois a cada [`REJECTION_LOG_EVERY`] e fecha a rejeição genérica.
    fn reject_output_bytes(&self, arc: ArcTaskOutput, chunk_bytes: usize) -> ArcTaskOutput {
        let by_bytes = self.output_bytes_rejected.fetch_add(1, Ordering::Relaxed) + 1;
        self.rejections_by_kind[CacheKind::Outputs as usize].fetch_add(1, Ordering::Relaxed);
        let total = self.rejections.fetch_add(1, Ordering::Relaxed) + 1;
        if log_rejection(by_bytes) {
            tracing::warn!(
                task_id = %arc.task_id,
                chunk_bytes,
                total_bytes = self.output_budget.total(),
                rejected_by_bytes = by_bytes,
                "cache de outputs: teto de bytes atingido; amostra rejeitada (NAO entregue)"
            );
        }
        self.reject_counted(arc, total)
    }

    /// Estado da tarefa de uma chave de outputs no cache de tasks, agora.
    fn output_key_task_state(&self, task_id: &str) -> OutputKeyTaskState {
        match self.tasks.get(task_id) {
            None => OutputKeyTaskState::Absent,
            Some(t) if orch_common::TaskStatus::is_terminal_i32(t.status) => {
                OutputKeyTaskState::Terminal
            }
            Some(_) => OutputKeyTaskState::Active,
        }
    }

    /// Recusa pelo teto de CHAVES do cache de outputs (T-914-08b): conta por
    /// tópico e pelo estado da tarefa no cache de tasks — é o que diz se o
    /// bloco perdido era de tarefa ativa (em streaming), de tarefa terminal ou
    /// de tarefa que já saiu do cache.
    fn reject_output_key(&self, arc: ArcTaskOutput, chunk_bytes: usize) -> ArcTaskOutput {
        let state = self.output_key_task_state(&arc.task_id);
        self.output_key_rejections[state as usize].fetch_add(1, Ordering::Relaxed);
        self.rejections_by_kind[CacheKind::Outputs as usize].fetch_add(1, Ordering::Relaxed);
        let total = self.rejections.fetch_add(1, Ordering::Relaxed) + 1;
        if log_rejection(total) {
            tracing::warn!(
                task_id = %arc.task_id,
                task_state = state.as_str(),
                outputs_len = self.outputs.len(),
                chunk_bytes,
                "cache de outputs: teto de chaves atingido; amostra rejeitada (NAO entregue)"
            );
        }
        self.reject_counted(arc, total)
    }

    /// Contadores de pressão do cache de outputs (T-914-08b).
    pub fn output_cache_stats(&self) -> OutputCacheStats {
        OutputCacheStats {
            outputs_len: self.outputs.len(),
            keys_rejected: std::array::from_fn(|i| {
                self.output_key_rejections[i].load(Ordering::Relaxed)
            }),
            keys_evicted: std::array::from_fn(|i| {
                self.output_keys_evicted[i].load(Ordering::Relaxed)
            }),
        }
    }

    /// Registra uma task terminal no índice ordenado (chamado APÓS soltar o
    /// guard de shard de `self.tasks` para manter a ordem de travas estrita).
    fn index_terminal(&self, t: &Task) {
        let mut idx = self.evict_state.lock();
        let max_entries = self.limits.max_tasks.saturating_mul(4).max(256);
        if idx.terminals.len() >= max_entries {
            // Compacta entradas obsoletas mantendo só terminais atuais do mapa.
            let old = std::mem::take(&mut idx.terminals);
            for item in old {
                let (ts, retry, ref id) = item.0;
                if let Some(cur) = self.tasks.get(id) {
                    if orch_common::TaskStatus::is_terminal_i32(cur.status)
                        && cur.completed_at_ns == ts
                        && cur.retry_count == retry
                    {
                        idx.terminals.push(item);
                    }
                }
            }
        }
        idx.terminals.push(Reverse((
            t.completed_at_ns,
            t.retry_count,
            t.task_id.clone(),
        )));
    }

    /// Registra uma chave recém-criada em `outputs` (chamado APÓS soltar o
    /// guard de shard de `self.outputs`).
    fn index_output_key(&self, task_id: &str) {
        let mut idx = self.evict_state.lock();
        let max_entries = self.limits.max_tasks.saturating_mul(4).max(256);
        while idx.output_keys.len() >= max_entries {
            idx.output_keys.pop_front();
        }
        idx.output_keys.push_back(task_id.to_owned());
    }

    /// Snapshot das métricas de desempenho de evicção (Fase 919 A2).
    pub fn eviction_perf_stats(&self) -> EvictionPerfStats {
        EvictionPerfStats {
            make_room_calls: self.make_room_calls.load(Ordering::Relaxed),
            make_room_index_hits: self.make_room_index_hits.load(Ordering::Relaxed),
            make_room_fallback_scans: self.make_room_fallback_scans.load(Ordering::Relaxed),
            make_room_outputs_calls: self.make_room_outputs_calls.load(Ordering::Relaxed),
            make_room_outputs_fast_hits: self.make_room_outputs_fast_hits.load(Ordering::Relaxed),
            make_room_outputs_fallback_scans: self
                .make_room_outputs_fallback_scans
                .load(Ordering::Relaxed),
        }
    }

    /// Abre uma vaga no cache de outputs para uma chave nova, com ele no teto
    /// de chaves (T-914-08b). `false` só quando não há chave tirável: todas as do
    /// cache são de tarefa ativa. Os evictores ficam na mesma fila dos de tasks
    /// e reaproveitam a vaga que outro abriu.
    fn make_room_outputs(&self) -> bool {
        self.make_room_outputs_calls.fetch_add(1, Ordering::Relaxed);
        let mut idx = self.evict_state.lock();
        if self.outputs.len() < self.limits.max_tasks {
            return true;
        }
        // Caminho rápido O(1) amortizado: procura chave `Absent` na frente da
        // fila FIFO sem clonar as 2.048 chaves do mapa.
        let probe_limit = idx.output_keys.len().min(64);
        for _ in 0..probe_limit {
            let Some(id) = idx.output_keys.pop_front() else {
                break;
            };
            if !self.outputs.contains_key(&id) {
                continue; // já removida junto com a task
            }
            if !self.tasks.contains_key(&id) {
                let victim = OutputVictim::Absent(id);
                if remove_output_victim_in(&self.outputs, &self.tasks, &victim) {
                    if let OutputVictim::Absent(ref removed_id) = victim {
                        self.output_budget.remove_key(removed_id);
                    }
                    self.output_keys_evicted[OutputKeyTaskState::Absent as usize]
                        .fetch_add(1, Ordering::Relaxed);
                    self.make_room_outputs_fast_hits
                        .fetch_add(1, Ordering::Relaxed);
                    return true;
                }
            } else {
                // Ainda presente em `tasks` (ativa ou terminal): recoloca no fim.
                idx.output_keys.push_back(id);
            }
        }
        // Sem chave `Absent` na frente: tenta terminal mais antiga já indexada
        // que tenha saída em `outputs`, preservando ordem sem clonar o mapa.
        let mut requeue = Vec::new();
        let mut evicted_fast = false;
        for _ in 0..64 {
            let Some(item) = idx.terminals.pop() else {
                break;
            };
            let (completed_at_ns, retry_count, task_id) = item.0;
            if !self.outputs.contains_key(&task_id) {
                // Mantém no índice de terminais para `make_room` de tasks.
                requeue.push(Reverse((completed_at_ns, retry_count, task_id)));
                continue;
            }
            let key = TerminalKey {
                task_id: task_id.clone(),
                completed_at_ns,
                retry_count,
            };
            let victim = OutputVictim::Terminal(key);
            if remove_output_victim_in(&self.outputs, &self.tasks, &victim) {
                self.output_budget.remove_key(&task_id);
                self.output_keys_evicted[OutputKeyTaskState::Terminal as usize]
                    .fetch_add(1, Ordering::Relaxed);
                self.make_room_outputs_fast_hits
                    .fetch_add(1, Ordering::Relaxed);
                requeue.push(Reverse((completed_at_ns, retry_count, task_id)));
                evicted_fast = true;
                break;
            }
        }
        for item in requeue {
            idx.terminals.push(item);
        }
        if evicted_fast {
            return true;
        }
        // Fallback exato preservando 100% da política em casos de borda.
        self.make_room_outputs_fallback_scans
            .fetch_add(1, Ordering::Relaxed);
        self.evict_one_output_key_locked()
    }

    /// Tira UMA chave do cache de outputs, já com os evictores em fila (ver
    /// [`next_output_victim_in`]). `false` quando a candidata mudou de estado em
    /// todas as tentativas — ou não havia candidata.
    fn evict_one_output_key_locked(&self) -> bool {
        for _ in 0..EVICT_RETRIES {
            let Some(victim) = next_output_victim_in(&self.outputs, &self.tasks) else {
                return false;
            };
            if !remove_output_victim_in(&self.outputs, &self.tasks, &victim) {
                continue;
            }
            let (id, state) = match &victim {
                OutputVictim::Absent(id) => (id, OutputKeyTaskState::Absent),
                OutputVictim::Terminal(key) => (&key.task_id, OutputKeyTaskState::Terminal),
            };
            self.output_budget.remove_key(id);
            self.output_keys_evicted[state as usize].fetch_add(1, Ordering::Relaxed);
            return true;
        }
        false
    }

    /// Upsert monotônico de task: só substitui se `task` supera a versão atual.
    /// Retorna o resultado explícito ([`TaskUpsert`]) — `Accepted` garante que o
    /// Arc retornado é o conteúdo do cache (legível via `read_task`).
    ///
    /// Atômico por `task_id` (RUST-CACHE-006B): a decisão `supersedes` roda
    /// dentro da única operação `entry()` (Occupied/Vacant), sob o guard do
    /// shard — na versão anterior (`get_mut` seguido de `or_insert`), duas
    /// primeiras-inserções concorrentes podiam deixar a versão mais fraca
    /// vencer sem passar por `supersedes`.
    ///
    /// Sob pressão (cap), tenta evicção de terminais antes de rejeitar
    /// (RUST-CACHE-006): o cache volta a aceitar tasks novas depois que
    /// terminais saem. Em duas passadas (fase 914, REQ-914-02): primeiro as
    /// terminais além da retenção de [`TERMINAL_TTL_UNDER_PRESSURE`]; se ainda
    /// estiver cheio, a terminal MAIS ANTIGA, seja de que idade for. Antes só
    /// existia a primeira: com terminais recentes — o caso de qualquer corrida
    /// curta — toda chave nova era recusada nos dois processos, e a barra só
    /// caía 30 s depois (medido na T01, `evidence/t01/`). Tarefa ativa nunca
    /// sai; com tudo ativo a recusa é tipada ([`RejectReason::CacheFullActive`]).
    ///
    /// Aquisições do shard (review de 2026-12-18 — conferido no código):
    /// chave já presente, que é o caso de todo tick, custa UM `get_mut` (um
    /// hash e um lock de escrita do shard) e nenhuma alocação; a checagem do
    /// cap e o `entry()` só acontecem para chave nova, uma vez por task. Até a
    /// fase 914 havia um `contains_key` antes do `get_mut`: mais um hash e um
    /// lock de leitura por amostra que, quando o inliner deixou de embuti-lo,
    /// virou chamada fora de linha com guarda — 85 instruções por amostra,
    /// medidas com `perf stat` (`evidence/t02/bench/`). A varredura do hot
    /// path é [`Self::all_tasks`]: 40 µs com o cache cheio (2 048 tasks),
    /// medido em release.
    pub fn upsert_task(&self, task: Task) -> TaskUpsert {
        if let Some(mut e) = self.tasks.get_mut(&task.task_id) {
            let mut updated_terminal: Option<ArcTask> = None;
            let arc = if supersedes(&task, e.value()) {
                let is_term = orch_common::TaskStatus::is_terminal_i32(task.status);
                let changed = !is_term
                    || !orch_common::TaskStatus::is_terminal_i32(e.value().status)
                    || e.value().completed_at_ns != task.completed_at_ns
                    || e.value().retry_count != task.retry_count;
                let arc = Arc::new(task);
                *e.value_mut() = Arc::clone(&arc);
                if is_term && changed {
                    updated_terminal = Some(Arc::clone(&arc));
                }
                arc
            } else {
                Arc::clone(e.value())
            };
            drop(e);
            if let Some(term) = updated_terminal {
                self.index_terminal(&term);
            }
            return TaskUpsert::Accepted(arc);
        }
        self.upsert_task_new(task)
    }

    /// Caminho frio de [`Self::upsert_task`]: chave nova (uma vez por task) e
    /// evicção sob pressão. Separado com `#[cold] #[inline(never)]` (T-914-20)
    /// para manter o caminho quente (`get_mut`) compacto e estável sob LTO.
    #[cold]
    #[inline(never)]
    fn upsert_task_new(&self, task: Task) -> TaskUpsert {
        // Só daqui em diante a chave é nova. Cap soft verificado ANTES do
        // entry(): `len()` trava todos os shards e não pode ser chamado
        // segurando o guard de um shard (deadlock) — o `get_mut` acima já
        // devolveu o dele. Quem inserir a chave nesse intervalo cai no braço
        // Occupied do `entry()`.
        let cap = self.limits.max_tasks;
        if self.tasks.len() >= cap && !self.make_room() {
            let rejected_total = self.tasks_rejected.fetch_add(1, Ordering::Relaxed) + 1;
            self.rejections_by_kind[CacheKind::Tasks as usize].fetch_add(1, Ordering::Relaxed);
            // P2 (review de 2026-12-18): era um `warn!` por task
            // rejeitada — sob saturação o log virava o gargalo.
            if log_rejection(rejected_total) {
                tracing::warn!(
                    cache_size = self.tasks.len(),
                    rejected_total,
                    reason = RejectReason::CacheFullActive.as_str(),
                    "task cache full of active tasks, rejecting new task (NOT delivered downstream)"
                );
            }
            return TaskUpsert::Rejected {
                task: Arc::new(task),
                reason: RejectReason::CacheFullActive,
            };
        }
        let mut terminal_to_index: Option<ArcTask> = None;
        let accepted = match self.tasks.entry(task.task_id.clone()) {
            Entry::Occupied(mut e) => {
                if supersedes(&task, e.get()) {
                    let is_term = orch_common::TaskStatus::is_terminal_i32(task.status);
                    let arc = Arc::new(task);
                    *e.get_mut() = Arc::clone(&arc);
                    if is_term {
                        terminal_to_index = Some(Arc::clone(&arc));
                    }
                    arc
                } else {
                    Arc::clone(e.get())
                }
            }
            Entry::Vacant(e) => {
                let is_term = orch_common::TaskStatus::is_terminal_i32(task.status);
                let arc = Arc::new(task);
                e.insert(Arc::clone(&arc));
                if is_term {
                    terminal_to_index = Some(Arc::clone(&arc));
                }
                arc
            }
        };
        if let Some(term) = terminal_to_index {
            self.index_terminal(&term);
        }
        TaskUpsert::Accepted(accepted)
    }

    /// Upsert de agente: vence o maior `last_update_ns` (heartbeat mais recente).
    ///
    /// Retorna `(Arc vencedor, accepted)` — `accepted == false` significa
    /// cache saturado e a amostra NÃO está legível via `read_agent`
    /// (T-820-06: o chamador/stream não deve entregá-la).
    pub fn upsert_agent(&self, state: AgentState) -> (ArcAgentState, bool) {
        if let Some(mut e) = self.agents.get_mut(&state.agent_id) {
            if state.last_update_ns >= e.value().last_update_ns {
                *e.value_mut() = Arc::new(state);
            }
            return (Arc::clone(e.value()), true);
        }
        if !self.accepts_key(&self.agents, &state.agent_id) {
            return (self.reject(CacheKind::Agents, Arc::new(state)), false);
        }
        match self.agents.entry(state.agent_id.clone()) {
            Entry::Occupied(mut occupied) => {
                if state.last_update_ns >= occupied.get().last_update_ns {
                    occupied.insert(Arc::new(state));
                }
                (Arc::clone(occupied.get()), true)
            }
            Entry::Vacant(vacant) => {
                let inserted = vacant.insert(Arc::new(state));
                (Arc::clone(&inserted), true)
            }
        }
    }

    /// Append de output com dedup por `(task_id, seq_num)` (reentrega DDS não duplica).
    /// Limita a `MAX_CHUNKS_PER_KEY` entradas por task para evitar OOM.
    ///
    /// Retorna `(Arc, accepted)` — `accepted == false` quando o cache rejeitou
    /// a amostra (não legível via `outputs_of`; T-820-06). O motivo tipado está
    /// em [`Self::push_output_typed`].
    pub fn push_output(&self, output: TaskOutput) -> (ArcTaskOutput, bool) {
        match self.push_output_typed(output) {
            OutputPush::Accepted(arc) => (arc, true),
            OutputPush::Rejected { output, .. } => (output, false),
        }
    }

    /// Como [`Self::push_output`], devolvendo o motivo de uma recusa
    /// ([`OutputRejectReason`]).
    ///
    /// Chave nova com o cache de outputs no teto de chaves (T-914-08b): sai
    /// primeiro uma chave de tarefa que já não está no cache de tasks, depois a
    /// da tarefa terminal mais antiga. Bloco de tarefa ativa nunca sai para dar
    /// lugar a outro; só com chaves de tarefas ativas o bloco novo é recusado
    /// (`KeysFullActive`), contado por estado da tarefa.
    pub fn push_output_typed(&self, output: TaskOutput) -> OutputPush {
        let arc = Arc::new(output);
        let chunk_bytes = output_chunk_bytes(&arc);
        // P1-9 (review 2026-12-18), em duas partes.
        //
        // (1) Chave já conhecida — todo chunk depois do primeiro de cada task:
        // uma única aquisição de shard, com a chave EMPRESTADA. O cap de chaves
        // não precisa ser consultado (a chave já conta nele), e o `entry()` do
        // DashMap exige a chave por valor: usá-lo em todo chunk alocava e
        // liberava um `String` por chunk (16 B por chunk no perfil DHAT).
        //
        // (2) Chave NOVA (uma vez por task): o cap (`accepts_key` chama
        // `len()`, que trava todos os shards — não pode rodar com guard vivo) e
        // o orçamento decidem ANTES de a chave nascer; o `or_default()` antigo
        // inseria a chave VAZIA e um primeiro chunk rejeitado ficava ocupando
        // vaga no cap.
        let mut new_output_key = false;
        let accepted = if let Some(mut entry) = self.outputs.get_mut(&arc.task_id) {
            push_chunk(&mut entry, &arc, chunk_bytes, &self.output_budget)
        } else {
            new_output_key = true;
            // No teto de chaves, abre vaga antes de recusar (T-914-08b). O cap
            // continua "soft" como o de tasks: checado antes do `entry()`.
            if !self.accepts_key(&self.outputs, &arc.task_id) && !self.make_room_outputs() {
                return OutputPush::Rejected {
                    output: self.reject_output_key(arc, chunk_bytes),
                    reason: OutputRejectReason::KeysFullActive,
                };
            }
            match self.outputs.entry(arc.task_id.clone()) {
                // Outra thread inseriu a chave entre o `get_mut` e o `entry`.
                Entry::Occupied(mut occupied) => {
                    push_chunk(occupied.get_mut(), &arc, chunk_bytes, &self.output_budget)
                }
                Entry::Vacant(vacant) => {
                    // A reserva é uma operação só (decisão + soma); a chave só
                    // nasce se o primeiro chunk couber.
                    if !self.output_budget.reserve(&arc.task_id, chunk_bytes) {
                        false
                    } else {
                        let mut chunks: BTreeMap<u32, ArcTaskOutput> = BTreeMap::new();
                        chunks.insert(arc.seq_num, Arc::clone(&arc));
                        vacant.insert(chunks);
                        true
                    }
                }
            }
        };
        if !accepted {
            // Os guards de shard já foram soltos (fim do braço): a rejeição mexe
            // em outros mapas.
            return OutputPush::Rejected {
                output: self.reject_output_bytes(arc, chunk_bytes),
                reason: OutputRejectReason::BytesBudget,
            };
        }
        if new_output_key {
            self.index_output_key(&arc.task_id);
        }
        OutputPush::Accepted(arc)
    }

    /// Substitui o orçamento de bytes dos outputs (testes com tetos pequenos).
    pub fn set_output_budget(&mut self, budget: OutputBudget) {
        self.output_budget = budget;
    }

    /// Bytes contabilizados no cache de `TaskOutput` (FIX12).
    pub fn output_bytes(&self) -> u64 {
        self.output_budget.total()
    }

    /// Pico histórico de bytes do cache de `TaskOutput` (métrica de memória).
    pub fn output_bytes_peak(&self) -> u64 {
        self.output_budget.peak()
    }

    /// Bytes contabilizados de uma task.
    pub fn output_bytes_of(&self, task_id: &str) -> usize {
        self.output_budget.of(task_id)
    }

    pub fn read_task(&self, task_id: &str) -> Option<ArcTask> {
        self.tasks.get(task_id).map(|t| t.clone())
    }

    pub fn all_tasks(&self) -> Vec<ArcTask> {
        self.tasks.iter().map(|t| t.clone()).collect()
    }

    pub fn read_agent(&self, agent_id: &str) -> Option<ArcAgentState> {
        self.agents.get(agent_id).map(|a| a.clone())
    }

    pub fn all_agents(&self) -> Vec<ArcAgentState> {
        self.agents.iter().map(|a| a.clone()).collect()
    }

    pub fn outputs_of(&self, task_id: &str) -> Vec<ArcTaskOutput> {
        self.outputs
            .get(task_id)
            .map(|o| o.values().cloned().collect())
            .unwrap_or_default()
    }

    pub fn read_tool_call(&self, call_id: &str) -> Option<ArcToolCallRequest> {
        self.tool_calls.get(call_id).map(|c| c.clone())
    }

    // ── LLM caches ──────────────────────────────────────────────────────

    /// Upsert first-write-wins de request LLM (dedup por `request_id`).
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn upsert_llm_request(&self, req: LLMInferenceRequest) -> (ArcLLMRequest, bool) {
        if let Some(existing) = self.llm_requests.get(&req.request_id) {
            return (existing.clone(), true);
        }
        if self.llm_requests.len() >= self.limits.max_tasks {
            return (self.reject(CacheKind::LlmRequests, Arc::new(req)), false);
        }
        (
            self.llm_requests
                .entry(req.request_id.clone())
                .or_insert_with(|| Arc::new(req))
                .clone(),
            true,
        )
    }

    /// Append de chunk de resultado LLM com dedup por `(request_id, seq_num)`.
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn push_llm_result(&self, result: LLMInferenceResult) -> (ArcLLMResult, bool) {
        let arc = Arc::new(result);
        if !self.accepts_key(&self.llm_results, &arc.request_id) {
            return (self.reject(CacheKind::LlmResults, arc), false);
        }
        let seq = arc.seq_num;
        let mut entry = match self.llm_results.get_mut(&arc.request_id) {
            Some(existing) => existing,
            None => self.llm_results.entry(arc.request_id.clone()).or_default(),
        };
        if let Some(existing) = entry.get_mut(&seq) {
            if arc.emitted_at_ns >= existing.emitted_at_ns {
                *existing = arc.clone();
            }
        } else {
            if entry.len() >= MAX_CHUNKS_PER_KEY {
                let _ = entry.pop_first();
            }
            entry.insert(seq, arc.clone());
        }
        (arc, true)
    }

    /// Upsert de erro LLM (primeiro vence por `request_id`).
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn upsert_llm_error(&self, error: LLMInferenceError) -> (ArcLLMError, bool) {
        if !self.accepts_key(&self.llm_errors, &error.request_id) {
            return (self.reject(CacheKind::LlmErrors, Arc::new(error)), false);
        }
        (
            self.llm_errors
                .entry(error.request_id.clone())
                .or_insert_with(|| Arc::new(error))
                .clone(),
            true,
        )
    }

    pub fn llm_results_of(&self, request_id: &str) -> Vec<ArcLLMResult> {
        self.llm_results
            .get(request_id)
            .map(|r| r.values().cloned().collect())
            .unwrap_or_default()
    }

    // ── Context caches ──────────────────────────────────────────────────

    /// Upsert de snapshot de contexto (vence o maior `updated_at_ns`).
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn upsert_context_snapshot(&self, snap: ContextSnapshot) -> (ArcContextSnapshot, bool) {
        if !self.accepts_key(&self.context_snapshots, &snap.context_id) {
            return (
                self.reject(CacheKind::ContextSnapshots, Arc::new(snap)),
                false,
            );
        }
        (
            self.context_snapshots
                .entry(snap.context_id.clone())
                .and_modify(|cur| {
                    if snap.updated_at_ns >= cur.updated_at_ns {
                        *cur = Arc::new(snap.clone());
                    }
                })
                .or_insert_with(|| Arc::new(snap))
                .clone(),
            true,
        )
    }

    /// Append de update de contexto (sem dedup — tópico Volatile de deltas).
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn push_context_update(&self, update: ContextUpdate) -> (ArcContextUpdate, bool) {
        let arc = Arc::new(update);
        if !self.accepts_key(&self.context_updates, &arc.context_id) {
            return (self.reject(CacheKind::ContextUpdates, arc), false);
        }
        let mut entry = self
            .context_updates
            .entry(arc.context_id.clone())
            .or_default();
        if entry.len() >= MAX_CHUNKS_PER_KEY {
            let _ = entry.pop_front();
        }
        entry.push_back(arc.clone());
        (arc, true)
    }

    // ── ToolCall cache ──────────────────────────────────────────────────

    /// Upsert de tool call com guard de regressão de status
    /// ([`call_supersedes_tool_call`]).
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn upsert_tool_call(&self, call: ToolCallRequest) -> (ArcToolCallRequest, bool) {
        if !self.accepts_key(&self.tool_calls, &call.call_id) {
            return (self.reject(CacheKind::ToolCalls, Arc::new(call)), false);
        }
        (
            self.tool_calls
                .entry(call.call_id.clone())
                .and_modify(|cur| {
                    if call_supersedes_tool_call(&call, cur) {
                        *cur = Arc::new(call.clone());
                    }
                })
                .or_insert_with(|| Arc::new(call))
                .clone(),
            true,
        )
    }

    // ── ExecutionTrace cache ────────────────────────────────────────────

    /// Append de evento de trace com dedup por `(trace_id, seq_num)`.
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn push_execution_trace(
        &self,
        event: ExecutionTraceEvent,
    ) -> (ArcExecutionTraceEvent, bool) {
        let arc = Arc::new(event);
        if !self.accepts_key(&self.execution_traces, &arc.trace_id) {
            return (self.reject(CacheKind::ExecutionTraces, arc), false);
        }
        let mut entry = self
            .execution_traces
            .entry(arc.trace_id.clone())
            .or_default();
        if let Some(existing) = entry.iter_mut().find(|e| e.seq_num == arc.seq_num) {
            if arc.timestamp_ns >= existing.timestamp_ns {
                *existing = arc.clone();
            }
        } else {
            if entry.len() >= MAX_CHUNKS_PER_KEY {
                let _ = entry.pop_front();
            }
            entry.push_back(arc.clone());
        }
        (arc, true)
    }

    // ── Security caches ─────────────────────────────────────────────────

    /// Upsert de snapshot de política (vence o maior `timestamp_ns`).
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn upsert_security_snapshot(
        &self,
        snap: SecurityPolicySnapshot,
    ) -> (ArcSecurityPolicySnapshot, bool) {
        if !self.accepts_key(&self.security_snapshots, &snap.policy_id) {
            return (
                self.reject(CacheKind::SecuritySnapshots, Arc::new(snap)),
                false,
            );
        }
        (
            self.security_snapshots
                .entry(snap.policy_id.clone())
                .and_modify(|cur| {
                    if snap.timestamp_ns >= cur.timestamp_ns {
                        *cur = Arc::new(snap.clone());
                    }
                })
                .or_insert_with(|| Arc::new(snap))
                .clone(),
            true,
        )
    }

    /// Append de update de política (sem dedup — é um delta versionado).
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn push_security_update(
        &self,
        update: SecurityPolicyUpdate,
    ) -> (ArcSecurityPolicyUpdate, bool) {
        let arc = Arc::new(update);
        if !self.accepts_key(&self.security_updates, &arc.policy_id) {
            return (self.reject(CacheKind::SecurityUpdates, arc), false);
        }
        let mut entry = self
            .security_updates
            .entry(arc.policy_id.clone())
            .or_default();
        if entry.len() >= MAX_CHUNKS_PER_KEY {
            let _ = entry.pop_front();
        }
        entry.push_back(arc.clone());
        (arc, true)
    }

    // ── QoS caches ──────────────────────────────────────────────────────

    /// Upsert de perfil de roteamento (vence o maior `timestamp_ns`).
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn upsert_qos_routing(&self, profile: QoSRoutingProfile) -> (ArcQoSRoutingProfile, bool) {
        if !self.accepts_key(&self.qos_routing, &profile.profile_id) {
            return (self.reject(CacheKind::QosRouting, Arc::new(profile)), false);
        }
        (
            self.qos_routing
                .entry(profile.profile_id.clone())
                .and_modify(|cur| {
                    if profile.timestamp_ns >= cur.timestamp_ns {
                        *cur = Arc::new(profile.clone());
                    }
                })
                .or_insert_with(|| Arc::new(profile))
                .clone(),
            true,
        )
    }

    /// Upsert de métrica QoS (primeiro vence por `metric_id`).
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn upsert_qos_metric(&self, metric: QoSMetric) -> (ArcQoSMetric, bool) {
        if !self.accepts_key(&self.qos_metrics, &metric.metric_id) {
            return (self.reject(CacheKind::QosMetrics, Arc::new(metric)), false);
        }
        (
            self.qos_metrics
                .entry(metric.metric_id.clone())
                .or_insert_with(|| Arc::new(metric))
                .clone(),
            true,
        )
    }

    /// Upsert de violação QoS (primeiro vence por `violation_id`).
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn upsert_qos_violation(&self, violation: QoSViolation) -> (ArcQoSViolation, bool) {
        if !self.accepts_key(&self.qos_violations, &violation.violation_id) {
            return (
                self.reject(CacheKind::QosViolations, Arc::new(violation)),
                false,
            );
        }
        (
            self.qos_violations
                .entry(violation.violation_id.clone())
                .or_insert_with(|| Arc::new(violation))
                .clone(),
            true,
        )
    }

    /// Upsert de evento de discovery (primeiro vence por `event_id`).
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn upsert_discovery_event(&self, event: DiscoveryEvent) -> (ArcDiscoveryEvent, bool) {
        if !self.accepts_key(&self.discovery_events, &event.event_id) {
            return (
                self.reject(CacheKind::DiscoveryEvents, Arc::new(event)),
                false,
            );
        }
        (
            self.discovery_events
                .entry(event.event_id.clone())
                .or_insert_with(|| Arc::new(event))
                .clone(),
            true,
        )
    }

    /// Upsert de métrica de sistema. A chave do cache é o par composto
    /// `"metric_name:component_id"` (mesma chave de [`Self::read_system_metric`]) —
    /// a checagem de cap ANTES usava só `metric_name` e desligava a admissão
    /// de métricas de componentes novos quando um nome antigo saturava
    /// (T-820-06).
    pub fn upsert_system_metric(&self, metric: SystemMetric) -> (ArcSystemMetric, bool) {
        let key = format!("{}:{}", metric.metric_name, metric.component_id);
        if let Some(mut cur) = self.system_metrics.get_mut(&key) {
            if metric.timestamp_ns >= cur.value().timestamp_ns {
                *cur.value_mut() = Arc::new(metric);
            }
            return (Arc::clone(cur.value()), true);
        }
        if !self.accepts_key(&self.system_metrics, &key) {
            return (
                self.reject(CacheKind::SystemMetrics, Arc::new(metric)),
                false,
            );
        }
        match self.system_metrics.entry(key) {
            Entry::Occupied(mut occupied) => {
                if metric.timestamp_ns >= occupied.get().timestamp_ns {
                    occupied.insert(Arc::new(metric));
                }
                (Arc::clone(occupied.get()), true)
            }
            Entry::Vacant(vacant) => {
                let inserted = vacant.insert(Arc::new(metric));
                (Arc::clone(&inserted), true)
            }
        }
    }

    pub fn read_system_metric(
        &self,
        metric_name: &str,
        component_id: &str,
    ) -> Option<ArcSystemMetric> {
        let key = format!("{metric_name}:{component_id}");
        self.system_metrics.get(&key).map(|m| m.clone())
    }

    /// Upsert de status de servidor (last-write-wins por `server_id`).
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn upsert_server_status(&self, status: ServerStatus) -> (ArcServerStatus, bool) {
        if let Some(mut cur) = self.server_status.get_mut(&status.server_id) {
            *cur.value_mut() = Arc::new(status);
            return (Arc::clone(cur.value()), true);
        }
        if !self.accepts_key(&self.server_status, &status.server_id) {
            return (
                self.reject(CacheKind::ServerStatus, Arc::new(status)),
                false,
            );
        }
        match self.server_status.entry(status.server_id.clone()) {
            Entry::Occupied(mut occupied) => {
                occupied.insert(Arc::new(status));
                (Arc::clone(occupied.get()), true)
            }
            Entry::Vacant(vacant) => {
                let inserted = vacant.insert(Arc::new(status));
                (Arc::clone(&inserted), true)
            }
        }
    }

    pub fn read_server_status(&self, server_id: &str) -> Option<ArcServerStatus> {
        self.server_status.get(server_id).map(|s| s.clone())
    }

    /// Upsert de presença de instalação do Studio (T-890, 19º tópico
    /// `Studio.NodePresence`): vence o maior `last_seen_ns` (heartbeat mais
    /// recente — mesma semântica monotônica de [`Self::upsert_agent`]). O
    /// DDS mantém uma instância por `node_id` (@key); o Liveliness
    /// ManualByTopic do perfil cobre a morte silenciosa do publicador, e
    /// consumidores que precisam de frescor comparam `last_seen_ns` com o
    /// relógio local (aqui entra apenas o último valor visto).
    /// Retorna `(Arc, accepted)` — ver nota de admissão em [`TopicCaches::upsert_agent`].
    pub fn upsert_studio_node_presence(
        &self,
        presence: StudioNodePresence,
    ) -> (ArcStudioNodePresence, bool) {
        if !cache_accepts_key_with_cap(
            &self.studio_node_presences,
            &presence.node_id,
            MAX_STUDIO_PRESENCES,
        ) {
            return (
                self.reject(CacheKind::StudioPresences, Arc::new(presence)),
                false,
            );
        }
        (
            self.studio_node_presences
                .entry(presence.node_id.clone())
                .and_modify(|cur| {
                    if presence.last_seen_ns >= cur.last_seen_ns {
                        *cur = Arc::new(presence.clone());
                    }
                })
                .or_insert_with(|| Arc::new(presence))
                .clone(),
            true,
        )
    }

    /// Snapshot das presenças de Studio conhecidas (ordem indefinida —
    /// consumidor ordena se precisar).
    pub fn all_studio_node_presences(&self) -> Vec<ArcStudioNodePresence> {
        self.studio_node_presences
            .iter()
            .map(|p| p.clone())
            .collect()
    }

    /// Remove os dados associados a uma task que saiu do cache principal.
    fn remove_task_data(&self, id: &str) {
        self.outputs.remove(id);
        self.output_budget.remove_key(id);
        // LLM results/requests/errors keyed by request_id, not task_id.
        // They share the same UUID in the current codebase.
        self.llm_results.remove(id);
        self.llm_requests.remove(id);
        self.llm_errors.remove(id);
        self.context_updates.remove(id);
        self.execution_traces.remove(id);
        self.security_updates.remove(id);
    }

    /// Remove tasks em estado terminal (DONE/FAILED) completadas há mais de
    /// `max_age`. Evita crescimento indefinido dos caches.
    ///
    /// A condição é reavaliada sob o guard do shard na própria remoção
    /// (fase 914, REQ-914-02): entre a varredura e a remoção a task pode ter
    /// recebido uma tentativa nova (que não é terminal) — ela fica.
    pub fn evict_terminal_tasks(&self, max_age: std::time::Duration) {
        let now_ns = self.now_ns();
        let max_age_ns = max_age.as_nanos() as u64;
        let expired = |t: &Task| {
            orch_common::TaskStatus::is_terminal_i32(t.status)
                && t.completed_at_ns > 0
                && now_ns.saturating_sub(t.completed_at_ns) > max_age_ns
        };

        let ids: Vec<String> = self
            .tasks
            .iter()
            .filter(|e| expired(e.value()))
            .map(|e| e.key().clone())
            .collect();

        // `self.tasks` primeiro — sem isto, o mapa principal nunca
        // encolhe e todo scan de `all_tasks()` (ex.: `reap_dead_agents`,
        // rodando a cada ~2s) itera o histórico completo de TODA task já
        // vista pelo processo, ficando mais caro a cada ciclo ao longo
        // de uma campanha de horas — achado real da Rodada 6/7. Este era
        // o único mapa que o método não removia, apesar do próprio
        // conjunto de ids ser computado a partir dele.
        let mut removed = 0usize;
        for id in &ids {
            if self.tasks.remove_if(id, |_, t| expired(t)).is_some() {
                self.remove_task_data(id);
                removed += 1;
            }
        }

        if removed > 0 {
            self.tasks_evicted
                .fetch_add(removed as u64, Ordering::Relaxed);
            tracing::debug!(count = removed, "cache eviction: terminal tasks cleaned");
        }
    }

    /// A terminal de conclusão mais antiga do cache — ver [`oldest_terminal_in`].
    pub(crate) fn oldest_terminal(&self) -> Option<TerminalKey> {
        oldest_terminal_in(&self.tasks)
    }

    /// Remove a terminal `key` só se ela continua exatamente igual — ver
    /// [`remove_terminal_if_unchanged_in`]. Devolve se saiu (os dados derivados
    /// saem junto e o contador de evicção sobe).
    pub(crate) fn remove_terminal_if_unchanged(&self, key: &TerminalKey) -> bool {
        if !remove_terminal_if_unchanged_in(&self.tasks, key) {
            return false;
        }
        self.remove_task_data(&key.task_id);
        self.tasks_evicted.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// Abre uma vaga para uma chave nova, com o cache no teto. Duas passadas:
    /// terminais além da retirada de [`TERMINAL_TTL_UNDER_PRESSURE`] e, se
    /// ainda cheio, a terminal mais antiga — agora em O(log N) via min-heap
    /// indexado (`evict_state.terminals`) com fallback exato para varredura.
    /// `false` só quando não sobrou terminal (o cache está todo ativo).
    fn make_room(&self) -> bool {
        self.make_room_calls.fetch_add(1, Ordering::Relaxed);
        let mut idx = self.evict_state.lock();
        let cap = self.limits.max_tasks;
        if self.tasks.len() < cap {
            return true;
        }
        let now_ns = self.now_ns();
        let ttl_ns = TERMINAL_TTL_UNDER_PRESSURE.as_nanos() as u64;

        // 1) Drena do topo do min-heap apenas terminais expiradas (> TTL) em O(k log N).
        //    Se o topo não expirou, pula a varredura linear inteira em O(1).
        while let Some(Reverse((ts, _retry, _))) = idx.terminals.peek() {
            if *ts == 0 || now_ns.saturating_sub(*ts) <= ttl_ns {
                break;
            }
            let Some(Reverse((completed_at_ns, retry_count, task_id))) = idx.terminals.pop() else {
                break;
            };
            let key = TerminalKey {
                task_id,
                completed_at_ns,
                retry_count,
            };
            let _ = self.remove_terminal_if_unchanged(&key);
        }
        if self.tasks.len() < cap {
            self.make_room_index_hits.fetch_add(1, Ordering::Relaxed);
            return true;
        }

        // 2) Ainda cheio: retira UMA terminal mais antiga do min-heap em O(log N),
        //    revalidando atomicamente sob o guard do shard.
        while let Some(Reverse((completed_at_ns, retry_count, task_id))) = idx.terminals.pop() {
            let key = TerminalKey {
                task_id,
                completed_at_ns,
                retry_count,
            };
            if self.remove_terminal_if_unchanged(&key) {
                self.make_room_index_hits.fetch_add(1, Ordering::Relaxed);
                return true;
            }
        }

        // 3) Fallback exato se o índice esvaziou enquanto o mapa ainda está no teto.
        self.make_room_fallback_scans
            .fetch_add(1, Ordering::Relaxed);
        self.evict_terminal_tasks(TERMINAL_TTL_UNDER_PRESSURE);
        self.tasks.len() < cap || self.evict_one_oldest_terminal_locked()
    }

    /// Tira UMA terminal — a mais antiga, seja de que idade for. `false`
    /// quando não há terminal no cache (ou a candidata mudou durante a
    /// remoção em todas as tentativas).
    #[cfg(test)]
    pub(crate) fn evict_one_oldest_terminal(&self) -> bool {
        let _evictors = self.evict_state.lock();
        self.evict_one_oldest_terminal_locked()
    }

    /// Tira UMA terminal (a mais antiga), já com os evictores em fila.
    fn evict_one_oldest_terminal_locked(&self) -> bool {
        for _ in 0..EVICT_RETRIES {
            let Some(candidate) = self.oldest_terminal() else {
                return false;
            };
            if self.remove_terminal_if_unchanged(&candidate) {
                return true;
            }
        }
        false
    }

    /// Snapshot dos contadores de pressão do cache de tasks (RUST-CACHE-006):
    /// ocupação atual, rejeições por saturação e evictions de terminais.
    pub fn task_cache_stats(&self) -> TaskCacheStats {
        TaskCacheStats {
            tasks_len: self.tasks.len(),
            tasks_rejected: self.tasks_rejected.load(Ordering::Relaxed),
            tasks_evicted: self.tasks_evicted.load(Ordering::Relaxed),
        }
    }

    /// Soma de todos os contadores de recusa dos caches (tasks, demais caches
    /// e teto de bytes): é o que o diagnóstico periódico vigia para emitir uma
    /// linha fora do intervalo.
    #[cfg(feature = "dds")]
    pub(crate) fn total_rejections(&self) -> u64 {
        self.tasks_rejected.load(Ordering::Relaxed)
            + self.rejections.load(Ordering::Relaxed)
            + self.output_bytes_rejected.load(Ordering::Relaxed)
    }

    /// Número total de entradas em todos os caches Vec (outputs, results, etc.).
    /// Útil para monitoramento de pressão de memória.
    pub fn vec_cache_entries(&self) -> usize {
        let mut total = 0usize;
        for e in self.outputs.iter() {
            total += e.value().len();
        }
        for e in self.llm_results.iter() {
            total += e.value().len();
        }
        for e in self.context_updates.iter() {
            total += e.value().len();
        }
        for e in self.execution_traces.iter() {
            total += e.value().len();
        }
        for e in self.security_updates.iter() {
            total += e.value().len();
        }
        total += self.system_metrics.len();
        total += self.server_status.len();
        total
    }

    /// Limpa TODOS os caches de uma vez (`DataSpaceApi::shutdown` — sem a
    /// duplicação de `clear()`s que escondia os mapas re-limpados).
    pub fn clear_all(&self) {
        self.tasks.clear();
        self.agents.clear();
        self.outputs.clear();
        self.output_budget.clear();
        self.system_metrics.clear();
        self.server_status.clear();
        self.llm_requests.clear();
        self.llm_results.clear();
        self.llm_errors.clear();
        self.context_snapshots.clear();
        self.context_updates.clear();
        self.tool_calls.clear();
        self.execution_traces.clear();
        self.security_snapshots.clear();
        self.security_updates.clear();
        self.qos_routing.clear();
        self.qos_metrics.clear();
        self.qos_violations.clear();
        self.discovery_events.clear();
        self.studio_node_presences.clear();
        self.evict_state.lock().clear();
    }
}

/// Intervalo do diagnóstico periódico dos caches (REQ-914-01, fase 914): só
/// existe com `DDS_CACHE_STATS_EVERY_MS` definido (milissegundos, maior que
/// zero). Sem a variável nenhuma task nasce — custo zero.
#[cfg(feature = "dds")]
pub(crate) fn stats_interval_from_env() -> Option<std::time::Duration> {
    let ms: u64 = std::env::var("DDS_CACHE_STATS_EVERY_MS")
        .ok()?
        .parse()
        .ok()?;
    (ms > 0).then(|| std::time::Duration::from_millis(ms))
}

/// Memória residente do processo em KiB (`VmRSS` do Linux); 0 fora do Linux.
#[cfg(feature = "dds")]
fn resident_set_kb() -> u64 {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        status
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:"))
            .and_then(|value| value.split_whitespace().next())
            .and_then(|kb| kb.parse().ok())
            .unwrap_or(0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

/// Diagnóstico periódico dos caches (REQ-914-01, fase 914): uma linha
/// `cache_stats` na largada, uma por intervalo e outra a cada mudança nos
/// contadores de recusa. São contadores, não linhas de log: o aviso de recusa
/// é limitado por frequência ([`REJECTION_LOG_EVERY`]) e contar linhas não
/// mede rejeições. A task segura o cache por `Weak` — não prolonga a vida do
/// `DataSpace` e sai sozinha quando ele cai.
/// Só existe com a feature `dds`: é o construtor do `DataSpace` (também
/// `dds`) quem a inicia; sem a feature o workspace nega código morto.
#[cfg(feature = "dds")]
pub(crate) fn spawn_stats_logger(caches: std::sync::Weak<TopicCaches>) {
    let Some(every) = stats_interval_from_env() else {
        return;
    };
    // Checagem fina (no máximo a cada 200 ms) para a linha "na primeira
    // recusa"; as demais saem por intervalo.
    let tick = every.min(std::time::Duration::from_millis(200));
    _ = tokio::spawn(async move {
        let mut last_emit = std::time::Instant::now() - every;
        let mut last_rejections: Option<u64> = None;
        loop {
            tokio::time::sleep(tick).await;
            let Some(caches) = caches.upgrade() else {
                return;
            };
            let stats = caches.task_cache_stats();
            let rejections = caches.total_rejections();
            let changed = last_rejections.is_some_and(|prev| prev != rejections);
            if changed || last_emit.elapsed() >= every {
                last_emit = std::time::Instant::now();
                last_rejections = Some(rejections);
                // Recusas por tópico (`Tasks=64,Outputs=3`), só as não nulas.
                let kinds = caches
                    .rejections_by_kind()
                    .iter()
                    .map(|(kind, n)| format!("{}={}", kind.as_str(), n))
                    .collect::<Vec<_>>()
                    .join(",");
                // Recusas de bloco pelo teto de chaves dos outputs, por estado
                // da tarefa (`terminal=0,ausente=1209,ativa=0`), e as chaves
                // que saíram para abrir vaga, pelo mesmo estado.
                let outputs = caches.output_cache_stats();
                let por_estado = |valores: [u64; 3]| {
                    OutputKeyTaskState::ALL
                        .into_iter()
                        .zip(valores)
                        .map(|(state, n)| format!("{}={}", state.as_str(), n))
                        .collect::<Vec<_>>()
                        .join(",")
                };
                tracing::info!(
                    target: "cache_stats",
                    tasks_len = stats.tasks_len,
                    tasks_cap = caches.max_tasks(),
                    tasks_rejected = stats.tasks_rejected,
                    tasks_evicted = stats.tasks_evicted,
                    cache_rejections = caches.cache_rejections(),
                    output_bytes_rejected = caches.output_bytes_rejected(),
                    output_bytes = caches.output_bytes(),
                    output_bytes_peak = caches.output_bytes_peak(),
                    rejections_by_kind = %kinds,
                    outputs_len = outputs.outputs_len,
                    output_key_rejections = %por_estado(outputs.keys_rejected),
                    output_keys_evicted = %por_estado(outputs.keys_evicted),
                    evict_index_hits = caches.eviction_perf_stats().make_room_index_hits,
                    evict_fallbacks = caches.eviction_perf_stats().make_room_fallback_scans,
                    evict_out_fast = caches.eviction_perf_stats().make_room_outputs_fast_hits,
                    evict_out_fallbacks = caches.eviction_perf_stats().make_room_outputs_fallback_scans,
                    rss_kb = resident_set_kb(),
                    "cache_stats"
                );
            }
        }
    });
}

/// A terminal de conclusão mais antiga de um mapa de tasks (`completed_at_ns`
/// menor; empate pela menor tentativa). Só olha. Vale para o `FastMap` do
/// cache real e para o `DashMap` do mock: a política fica num lugar só.
pub(crate) fn oldest_terminal_in<S: std::hash::BuildHasher + Clone>(
    tasks: &DashMap<String, ArcTask, S>,
) -> Option<TerminalKey> {
    let mut best: Option<TerminalKey> = None;
    for e in tasks.iter() {
        let t = e.value();
        if !orch_common::TaskStatus::is_terminal_i32(t.status) {
            continue;
        }
        let rank = (t.completed_at_ns, t.retry_count);
        if best
            .as_ref()
            .is_none_or(|b| rank < (b.completed_at_ns, b.retry_count))
        {
            best = Some(TerminalKey::of(t));
        }
    }
    best
}

/// Remove a terminal `key` do mapa só se ela continua exatamente igual
/// (terminal, mesma conclusão, mesma tentativa): a conferência roda dentro do
/// `remove_if`, sob o guard do shard. Uma tentativa nova que chegou entre a
/// escolha e a remoção não é apagada. Devolve se saiu.
pub(crate) fn remove_terminal_if_unchanged_in<S: std::hash::BuildHasher + Clone>(
    tasks: &DashMap<String, ArcTask, S>,
    key: &TerminalKey,
) -> bool {
    let expected = key.clone();
    tasks
        .remove_if(&key.task_id, move |_, t| {
            orch_common::TaskStatus::is_terminal_i32(t.status) && TerminalKey::of(t) == expected
        })
        .is_some()
}

/// Contadores de pressão do cache de tasks (ver [`TopicCaches::task_cache_stats`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskCacheStats {
    pub tasks_len: usize,
    pub tasks_rejected: u64,
    pub tasks_evicted: u64,
}

/// Estado da tarefa de uma chave de `TaskOutput` no cache de tasks, no instante
/// da recusa pelo teto de chaves (fase 914, T-914-08b). Terminal: a tarefa
/// concluiu e ainda está no cache de tasks. Ausente: já saiu dele (ou a amostra
/// da tarefa ainda não chegou a este processo). Ativa: PENDING, ASSIGNED ou
/// RUNNING — bloco dela perdido é saída perdida em streaming.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutputKeyTaskState {
    Terminal,
    Absent,
    Active,
}

impl OutputKeyTaskState {
    /// Os três estados, na ordem dos contadores.
    pub const ALL: [OutputKeyTaskState; 3] = [
        OutputKeyTaskState::Terminal,
        OutputKeyTaskState::Absent,
        OutputKeyTaskState::Active,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            OutputKeyTaskState::Terminal => "terminal",
            OutputKeyTaskState::Absent => "ausente",
            OutputKeyTaskState::Active => "ativa",
        }
    }
}

/// Contadores de pressão do cache de outputs (ver
/// [`TopicCaches::output_cache_stats`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OutputCacheStats {
    /// Chaves no cache de outputs (uma por tarefa com pelo menos um bloco).
    pub outputs_len: usize,
    /// Blocos de tarefa nova recusados pelo teto de chaves, na ordem de
    /// [`OutputKeyTaskState::ALL`].
    pub keys_rejected: [u64; 3],
    /// Chaves que saíram do cache para abrir vaga, pelo estado da tarefa no
    /// instante em que saíram. De tarefa ativa é sempre 0.
    pub keys_evicted: [u64; 3],
}

/// Por que um bloco de tarefa nova não entrou no cache de outputs (T-914-08b).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputRejectReason {
    /// Teto de bytes: por tarefa ou total (`OutputBudget`).
    BytesBudget,
    /// Teto de chaves sem chave tirável: todas as do cache são de tarefa ativa.
    /// Bloco de tarefa ativa nunca sai para dar lugar a outro.
    KeysFullActive,
}

impl OutputRejectReason {
    pub fn as_str(self) -> &'static str {
        match self {
            OutputRejectReason::BytesBudget => "BytesBudget",
            OutputRejectReason::KeysFullActive => "KeysFullActive",
        }
    }
}

/// Resultado explícito de [`TopicCaches::push_output_typed`].
pub enum OutputPush {
    /// O bloco está no cache (inserido ou substituído): é legível via
    /// `outputs_of` e o chamador pode entregá-lo.
    Accepted(ArcTaskOutput),
    /// O bloco NÃO está no cache. O chamador não deve entregá-lo.
    Rejected {
        output: ArcTaskOutput,
        reason: OutputRejectReason,
    },
}

/// Chave do cache de outputs que pode sair para abrir uma vaga (T-914-08b): de
/// uma tarefa que já não está no cache de tasks, ou de uma tarefa terminal. De
/// tarefa ativa, nunca.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OutputVictim {
    Absent(String),
    Terminal(TerminalKey),
}

/// Primeira candidata a sair de um cache de outputs cheio: uma chave cuja
/// tarefa não está no cache de tasks — resíduo de tarefa que já saiu dele, que
/// nasce quando um bloco atrasado chega depois da evicção e que antes não saía
/// nunca; não havendo, a da tarefa terminal de conclusão mais antiga
/// (`completed_at_ns`, depois `retry_count`). Só olha. Vale para o `FastMap` do
/// cache real e para o `DashMap` do mock: a política fica num lugar só.
pub(crate) fn next_output_victim_in<O, SA, ST>(
    outputs: &DashMap<String, O, SA>,
    tasks: &DashMap<String, ArcTask, ST>,
) -> Option<OutputVictim>
where
    SA: std::hash::BuildHasher + Clone,
    ST: std::hash::BuildHasher + Clone,
{
    // As chaves são copiadas antes de olhar as tasks: nenhum guard de
    // `outputs` fica vivo enquanto um shard de `tasks` é travado. A ordem entre
    // chaves ausentes não importa — nenhuma delas tem dono neste processo.
    let chaves: Vec<String> = outputs.iter().map(|e| e.key().clone()).collect();
    let mut ausente: Option<String> = None;
    let mut terminal: Option<TerminalKey> = None;
    for id in chaves {
        match tasks.get(&id) {
            None => {
                if ausente.is_none() {
                    ausente = Some(id);
                }
            }
            Some(t) if orch_common::TaskStatus::is_terminal_i32(t.status) => {
                let rank = (t.completed_at_ns, t.retry_count);
                if terminal
                    .as_ref()
                    .is_none_or(|b| rank < (b.completed_at_ns, b.retry_count))
                {
                    terminal = Some(TerminalKey::of(&t));
                }
            }
            Some(_) => {}
        }
    }
    ausente
        .map(OutputVictim::Absent)
        .or_else(|| terminal.map(OutputVictim::Terminal))
}

/// Tira a `victim` do cache de outputs só se ela continua tirável. A conferência
/// roda dentro do `remove_if`, sob o guard do shard de `outputs`: a tarefa que
/// voltou ao cache de tasks (amostra nova, tentativa nova) entre a escolha e a
/// remoção não perde os blocos. Ordem de travas `outputs` → `tasks`; nenhum
/// caminho do cache trava na ordem contrária. Devolve se saiu.
pub(crate) fn remove_output_victim_in<O, SA, ST>(
    outputs: &DashMap<String, O, SA>,
    tasks: &DashMap<String, ArcTask, ST>,
    victim: &OutputVictim,
) -> bool
where
    SA: std::hash::BuildHasher + Clone,
    ST: std::hash::BuildHasher + Clone,
{
    match victim {
        OutputVictim::Absent(id) => outputs
            .remove_if(id, |_, _| !tasks.contains_key(id))
            .is_some(),
        OutputVictim::Terminal(key) => {
            let expected = key.clone();
            outputs
                .remove_if(&key.task_id, |_, _| {
                    matches!(tasks.get(&key.task_id), Some(t)
                        if orch_common::TaskStatus::is_terminal_i32(t.status)
                            && TerminalKey::of(&t) == expected)
                })
                .is_some()
        }
    }
}

/// `new` supera `cur`? Regra (espelha o `_tasks_cache` do dds_backend Python):
///
/// 1. **Regressão de estado → rejeita** (status para trás ou `assigned_agent`
///    preenchido→vazio; `retry_count` maior sempre vence).
/// 2. **Sem regressão → o incoming vence** (last-write-wins por chegada).
///    É assim que a arbitragem de Exclusive Ownership do mesh se reflete nos
///    caches dos dois lados: o vencedor (menor GUID em empate de strength)
///    chega por último e sobrescreve. Usar "maior timestamp" aqui quebraria a
///    arbitragem (cada lado manteria o seu claim → execução dupla).
///
/// `pub(crate)`: reusado pelo mock `InMemoryDataSpace` para espelhar o filtro
/// de regressão do cache real (T-820-07) — os dois lados não podem divergir.
pub(crate) fn supersedes(new: &Task, cur: &Task) -> bool {
    !is_regression(new, cur)
}

/// Regressão de estado (equivalente ao `_detect_state_regression` do Python).
pub(crate) fn is_regression(new: &Task, cur: &Task) -> bool {
    if new.retry_count > cur.retry_count {
        return false; // retry vence sempre
    }
    if new.retry_count < cur.retry_count {
        return true;
    }
    // assigned_agent preenchido no cache, vazio no incoming → regressão
    if !cur.assigned_agent.is_empty() && new.assigned_agent.is_empty() {
        return true;
    }
    // status avançou; incoming quer voltar → regressão
    new.status < cur.status
}

fn call_supersedes_tool_call(new: &ToolCallRequest, cur: &ToolCallRequest) -> bool {
    if new.created_at_ns < cur.created_at_ns {
        return false;
    }
    if is_call_terminal(cur.status) {
        return false;
    }
    if is_call_terminal(new.status) {
        return true;
    }
    if new.status < cur.status {
        return false;
    }
    true
}

/// Terminais do fluxo de tool call no canon (`models.py::ToolCallStatus`:
/// DENIED/COMPLETED/FAILED = 2|4|5) — resolvidos pelo tipo de `orch-common`
/// em vez de magic numbers (T-820-06/P3).
fn is_call_terminal(status: i32) -> bool {
    orch_common::ToolCallStatus::is_terminal_i32(status)
}

#[cfg(test)]
mod tests {
    use super::{
        log_rejection, ContextUpdate, TopicCaches, MAX_CHUNKS_PER_KEY, MAX_TASKS_IN_CACHE,
        REJECTION_LOG_EVERY,
    };
    use std::time::Instant;

    fn update(context_id: &str, seq: u64) -> ContextUpdate {
        ContextUpdate {
            context_id: context_id.into(),
            update_type: 0,
            messages_delta_json: String::new(),
            metadata_delta_json: String::new(),
            updated_at_ns: seq,
        }
    }

    /// P2 (review de 2026-12-18): os três caches de deltas eram `Vec` e, com
    /// o cap de 8192 atingido, cada inserção fazia `remove(0)` — um memmove
    /// de até 8.191 ponteiros por amostra. A janela continua sendo os 8192
    /// mais recentes, em ordem de chegada.
    #[test]
    fn cache_de_deltas_no_cap_mantem_os_mais_recentes_em_ordem() {
        let caches = TopicCaches::new();
        let total = MAX_CHUNKS_PER_KEY + 10;
        for seq in 0..total as u64 {
            assert!(caches.push_context_update(update("ctx", seq)).1);
        }
        let entry = caches.context_updates.get("ctx").expect("chave presente");
        assert_eq!(entry.len(), MAX_CHUNKS_PER_KEY);
        let retidos: Vec<u64> = entry.iter().map(|u| u.updated_at_ns).collect();
        let esperados: Vec<u64> = (10..total as u64).collect();
        assert_eq!(retidos, esperados);
    }

    /// O `warn!` de rejeição é limitado; o contador não pode ser.
    #[test]
    fn log_de_rejeicao_registra_a_primeira_e_depois_a_cada_256() {
        assert!(log_rejection(1));
        assert!(log_rejection(REJECTION_LOG_EVERY));
        assert!(log_rejection(2 * REJECTION_LOG_EVERY));
        assert!(!log_rejection(0));
        for n in [2, 3, REJECTION_LOG_EVERY - 1, REJECTION_LOG_EVERY + 1] {
            assert!(!log_rejection(n), "{n} nao deveria ser logado");
        }
    }

    #[test]
    fn rejeicao_acima_do_cap_de_chaves_conta_e_nao_entrega() {
        let caches = TopicCaches::new();
        for i in 0..MAX_TASKS_IN_CACHE {
            assert!(caches.push_context_update(update(&format!("k{i}"), 0)).1);
        }
        for extra in 0..3 {
            assert!(!caches.push_context_update(update("extra", extra as u64)).1);
        }
        assert_eq!(caches.cache_rejections(), 3);
    }

    /// Medição do caminho saturado (sem assert de tempo). Rodar com
    /// `cargo test -p dds-dataspace --lib -- --ignored --nocapture`.
    #[test]
    #[ignore = "medicao de tempo; rodar com --ignored --nocapture"]
    fn medicao_insercao_em_chave_saturada() {
        let caches = TopicCaches::new();
        for seq in 0..MAX_CHUNKS_PER_KEY as u64 {
            caches.push_context_update(update("ctx", seq));
        }
        let extra = 20_000u64;
        let t0 = Instant::now();
        for seq in 0..extra {
            caches.push_context_update(update("ctx", u64::MAX - seq));
        }
        let dt = t0.elapsed();
        eprintln!(
            "[P2 cache] {extra} insercoes em chave saturada (janela de {MAX_CHUNKS_PER_KEY}): \
             {dt:?} ({:.0} ns/insercao)",
            dt.as_nanos() as f64 / extra as f64
        );
    }
}

#[cfg(test)]
mod admission_tests {
    //! Admissão sob pressão (fase 914, REQ-914-02): o que só se testa por dentro
    //! (candidata à remoção, relógio injetado, leitura da variável de ambiente).
    //! O comportamento visto de fora está em `tests/cache_admission.rs`.
    use super::{
        parse_max_tasks, CacheKind, CacheLimits, ContextUpdate, RejectReason, TaskUpsert,
        TerminalKey, TopicCaches, MAX_TASKS_IN_CACHE, MAX_TASKS_IN_CACHE_ENV,
        TERMINAL_TTL_UNDER_PRESSURE,
    };
    use dds_contract::generated::dds_llm_orchestrator::{Task, TaskOutput};
    use std::sync::atomic::{AtomicU64, Ordering};

    const PENDING: i32 = 0;
    const RUNNING: i32 = 2;
    const DONE: i32 = 3;

    /// Relógio fixo dos testes de remoção. O da retirada de 30 s tem o próprio,
    /// porque ele muda durante o teste.
    const T0: u64 = 1_000_000_000_000;
    static NOW: AtomicU64 = AtomicU64::new(T0);

    fn clock() -> u64 {
        NOW.load(Ordering::SeqCst)
    }

    fn small(cap: usize) -> TopicCaches {
        let mut caches = TopicCaches::new();
        caches.set_limits(CacheLimits { max_tasks: cap });
        caches.set_clock(clock);
        caches
    }

    fn task(id: &str, status: i32, completed_at_ns: u64, retry_count: u32) -> Task {
        Task {
            task_id: id.into(),
            client_id: "c".into(),
            assigned_agent: String::new(),
            target_agent: String::new(),
            model_required: 0,
            model_name: "qwen".into(),
            messages_json: "[]".into(),
            temperature: 0.7,
            max_tokens: 8,
            stream: false,
            status,
            priority: 5,
            created_at_ns: 1,
            assigned_at_ns: 0,
            started_at_ns: 0,
            completed_at_ns,
            deadline_ns: 0,
            retry_count,
            finish_reason: String::new(),
            t_serialization_ns: 0,
            t_transport_send_ns: 0,
            t_agent_queue_ns: 0,
            t_inference_ns: 0,
            t_transport_return_ns: 0,
            t_deserialization_ns: 0,
        }
    }

    fn update(context_id: &str, seq: u64) -> ContextUpdate {
        ContextUpdate {
            context_id: context_id.into(),
            update_type: 0,
            messages_delta_json: String::new(),
            metadata_delta_json: String::new(),
            updated_at_ns: seq,
        }
    }

    /// A candidata à remoção é escolhida; antes de sair chega uma tentativa
    /// nova (retry 1, PENDING). A remoção reconfere e NÃO apaga.
    #[test]
    fn tentativa_nova_durante_a_remocao_nao_e_apagada() {
        let caches = small(4);
        let now = clock();
        assert!(caches.upsert_task(task("a", RUNNING, 0, 0)).is_accepted());
        assert!(caches
            .upsert_task(task("b", DONE, now - 50, 0))
            .is_accepted());
        assert!(caches
            .upsert_task(task("c", DONE, now - 10, 0))
            .is_accepted());
        assert!(caches.upsert_task(task("d", RUNNING, 0, 0)).is_accepted());

        let candidate = caches.oldest_terminal().expect("há terminais");
        assert_eq!(
            candidate,
            TerminalKey {
                task_id: "b".into(),
                completed_at_ns: now - 50,
                retry_count: 0,
            }
        );

        // Tentativa nova de "b" entra entre a escolha e a remoção.
        assert!(caches.upsert_task(task("b", PENDING, 0, 1)).is_accepted());
        assert!(
            !caches.remove_terminal_if_unchanged(&candidate),
            "a remoção tinha de ser barrada"
        );
        let b = caches.read_task("b").expect("a tentativa nova fica");
        assert_eq!((b.status, b.retry_count), (PENDING, 1));
        assert_eq!(caches.task_cache_stats().tasks_evicted, 0);

        // A passada não desiste: pega a outra terminal, e essa sai.
        assert!(caches.evict_one_oldest_terminal());
        assert!(caches.read_task("c").is_none());
        assert!(caches.read_task("b").is_some());
    }

    /// A candidata mudou de tentativa entre a escolha e a remoção: a chave
    /// obsoleta não remove nada; a passada seguinte trabalha com o estado atual.
    #[test]
    fn candidata_obsoleta_nao_remove_e_a_passada_seguinte_ve_o_estado_atual() {
        let caches = small(3);
        let now = clock();
        assert!(caches
            .upsert_task(task("velha", DONE, now - 90, 0))
            .is_accepted());
        assert!(caches
            .upsert_task(task("nova", DONE, now - 10, 0))
            .is_accepted());
        let stale = caches.oldest_terminal().unwrap();
        assert!(caches
            .upsert_task(task("velha", DONE, now - 90, 2))
            .is_accepted());
        assert!(!caches.remove_terminal_if_unchanged(&stale));
        assert!(caches.read_task("velha").is_some());
        // "velha" continua a mais antiga (mesma conclusão): sai com a tentativa 2.
        assert!(caches.evict_one_oldest_terminal());
        assert!(caches.read_task("velha").is_none());
        assert!(caches.read_task("nova").is_some());
    }

    /// A retirada de 30 s vale enquanto há espaço: sem pressão, terminal de
    /// qualquer idade fica. Sob pressão, saem primeiro as que passaram da
    /// retirada; a recente só sai quando não resta outra.
    #[test]
    fn retirada_de_30s_vale_enquanto_ha_espaco() {
        static CLOCK: AtomicU64 = AtomicU64::new(5_000_000_000_000);
        let t0 = CLOCK.load(Ordering::SeqCst);
        let ttl_ns = TERMINAL_TTL_UNDER_PRESSURE.as_nanos() as u64;
        let mut caches = TopicCaches::new();
        caches.set_clock(|| CLOCK.load(Ordering::SeqCst));
        caches.set_limits(CacheLimits { max_tasks: 3 });
        assert!(caches
            .upsert_task(task("ativa", RUNNING, 0, 0))
            .is_accepted());
        assert!(caches
            .upsert_task(task("velha", DONE, t0 - ttl_ns - 1, 0))
            .is_accepted());
        assert!(caches
            .upsert_task(task("recente", DONE, t0 - 1_000, 0))
            .is_accepted());

        // Sem pressão (abaixo do teto): o tempo passa e nada sai.
        caches.set_limits(CacheLimits { max_tasks: 4 });
        CLOCK.store(t0 + 10 * ttl_ns, Ordering::SeqCst);
        assert!(caches.upsert_task(task("x", PENDING, 0, 0)).is_accepted());
        assert!(
            caches.read_task("velha").is_some(),
            "sem pressão não há retirada por idade"
        );
        assert!(caches.read_task("recente").is_some());

        // Pressão no instante original: só a que passou da retirada sai; a recente fica.
        CLOCK.store(t0, Ordering::SeqCst);
        assert!(caches.upsert_task(task("y", PENDING, 0, 0)).is_accepted());
        assert!(
            caches.read_task("velha").is_none(),
            "passou da retirada: sai"
        );
        assert!(
            caches.read_task("recente").is_some(),
            "dentro da retirada, havendo outra: fica"
        );
        assert_eq!(caches.task_cache_stats().tasks_evicted, 1);

        // Pressão de novo, sem terminal além da retirada: sai a mais antiga que resta.
        assert!(caches.upsert_task(task("z", PENDING, 0, 0)).is_accepted());
        assert!(caches.read_task("recente").is_none());
        assert_eq!(caches.task_cache_stats().tasks_rejected, 0);
        assert!(caches.read_task("ativa").is_some());
    }

    /// Recusa tipada e contada por tópico quando só há ativas.
    #[test]
    fn so_com_ativas_recusa_tipada_e_conta_por_topico() {
        let caches = small(2);
        assert!(caches.upsert_task(task("a", PENDING, 0, 0)).is_accepted());
        assert!(caches.upsert_task(task("b", RUNNING, 0, 0)).is_accepted());
        let r = caches.upsert_task(task("c", PENDING, 0, 0));
        assert!(!r.is_accepted());
        assert_eq!(r.rejection_reason(), Some(RejectReason::CacheFullActive));
        assert!(matches!(
            r,
            TaskUpsert::Rejected {
                reason: RejectReason::CacheFullActive,
                ..
            }
        ));
        assert_eq!(caches.task_cache_stats().tasks_rejected, 1);
        assert_eq!(caches.rejections_of(CacheKind::Tasks), 1);
        assert_eq!(caches.rejections_of(CacheKind::Outputs), 0);
        assert_eq!(caches.rejections_by_kind(), vec![(CacheKind::Tasks, 1)]);
        // O total genérico (demais caches) não inclui o de tasks, que tem o próprio.
        assert_eq!(caches.cache_rejections(), 0);
        assert!(caches.read_task("a").is_some() && caches.read_task("b").is_some());
        assert!(caches
            .upsert_task(task("c", PENDING, 0, 0))
            .rejection_reason()
            .is_some());
        assert_eq!(caches.rejections_of(CacheKind::Tasks), 2);
    }

    /// O contador por tópico atribui cada recusa ao cache certo.
    #[test]
    fn contador_por_topico_atribui_cada_recusa_ao_cache_certo() {
        let mut caches = TopicCaches::new();
        caches.set_limits(CacheLimits { max_tasks: 1 });
        assert!(caches.push_context_update(update("ctx", 0)).1);
        assert!(
            !caches.push_context_update(update("outro", 0)).1,
            "cap de 1 chave"
        );
        assert_eq!(caches.rejections_of(CacheKind::ContextUpdates), 1);
        assert_eq!(caches.rejections_of(CacheKind::Agents), 0);
        assert_eq!(caches.cache_rejections(), 1);
        assert_eq!(
            caches.rejections_by_kind(),
            vec![(CacheKind::ContextUpdates, 1)]
        );
    }

    /// A retirada de dados derivados acompanha a task que sai.
    #[test]
    fn dados_derivados_da_task_evictada_saem_junto() {
        let caches = small(1);
        let now = clock();
        assert!(caches.upsert_task(task("t", DONE, now, 0)).is_accepted());
        let chunk = TaskOutput {
            task_id: "t".into(),
            seq_num: 0,
            content: "abc".into(),
            is_final: true,
            finish_reason: 0,
            agent_id: "agent-01".into(),
            token_count: 1,
            emitted_at_ns: now,
        };
        assert!(caches.push_output(chunk).1);
        assert_eq!(caches.outputs_of("t").len(), 1);
        assert!(caches.output_bytes() > 0);
        assert!(caches.evict_one_oldest_terminal());
        assert!(caches.read_task("t").is_none());
        assert!(caches.outputs_of("t").is_empty());
        assert_eq!(
            caches.output_bytes(),
            0,
            "o orçamento de bytes acompanha a retirada"
        );
    }

    /// Estresse: cada worker retoma suas tasks (tentativa nova, ids distintos
    /// por worker) enquanto o fluxo principal passa 4.000 ids novos. Enquanto
    /// uma task aceita está ativa, ela está no cache.
    #[test]
    fn task_ativa_aceita_nunca_desaparece_sob_pressao_concorrente() {
        const POR_WORKER: usize = 16;
        const WORKERS: usize = 4;
        const ROUNDS: usize = 600;
        let caches = std::sync::Arc::new(small(256));
        let now = clock();
        let workers: Vec<_> = (0..WORKERS)
            .map(|w| {
                let caches = std::sync::Arc::clone(&caches);
                std::thread::spawn(move || {
                    for r in 0..ROUNDS {
                        let id = format!("w{w}-t{}", r % POR_WORKER);
                        let retry = (r / POR_WORKER + 1) as u32;
                        // Chave que pode ter saído enquanto esteve terminal.
                        if !caches
                            .upsert_task(task(&id, PENDING, 0, retry))
                            .is_accepted()
                        {
                            panic!("tentativa ativa de {id} recusada com terminais no cache");
                        }
                        std::thread::yield_now();
                        let t = caches
                            .read_task(&id)
                            .unwrap_or_else(|| panic!("{id} ativa desapareceu"));
                        assert_eq!(
                            (t.status, t.retry_count),
                            (PENDING, retry),
                            "{id}: estado alterado"
                        );
                        if r + 1 < ROUNDS {
                            assert!(caches
                                .upsert_task(task(&id, DONE, now + r as u64, retry))
                                .is_accepted());
                        }
                    }
                })
            })
            .collect();
        for i in 0..4_000u64 {
            let id = format!("novo-{i}");
            let r = caches.upsert_task(task(&id, PENDING, 0, 0));
            assert!(r.is_accepted(), "{id} recusada: havia terminal a remover");
            assert!(caches
                .upsert_task(task(&id, DONE, now + i, 0))
                .is_accepted());
        }
        for w in workers {
            w.join().unwrap();
        }
        let stats = caches.task_cache_stats();
        // Cap soft: inserções concorrentes podem passar do teto por poucas entradas.
        assert!(
            stats.tasks_len <= 256 + WORKERS,
            "teto estourado: {}",
            stats.tasks_len
        );
        assert_eq!(stats.tasks_rejected, 0);
        assert!(stats.tasks_evicted > 0);
        // A última tentativa de cada worker ficou ativa: continua no cache.
        for w in 0..WORKERS {
            let id = format!("w{w}-t{}", (ROUNDS - 1) % POR_WORKER);
            assert!(caches.read_task(&id).is_some(), "{id} ativa sumiu no fim");
        }
    }

    /// Várias threads inserem chaves novas num cache cheio de terminais, ao
    /// mesmo tempo. Todas as chaves entram: ninguém é recusado enquanto houver
    /// terminal para sair. (Na primeira versão da 914, sem a fila de evictores,
    /// este cenário recusava por perder a corrida pela mesma candidata.)
    #[test]
    fn evictores_concorrentes_nao_recusam_enquanto_ha_terminais() {
        const CAP: usize = 64;
        const THREADS: usize = 8;
        const POR_THREAD: usize = 500;
        let caches = std::sync::Arc::new(small(CAP));
        let now = clock();
        for i in 0..CAP {
            assert!(caches
                .upsert_task(task(&format!("base-{i}"), DONE, now + i as u64, 0))
                .is_accepted());
        }
        let workers: Vec<_> = (0..THREADS)
            .map(|w| {
                let caches = std::sync::Arc::clone(&caches);
                std::thread::spawn(move || {
                    for k in 0..POR_THREAD {
                        let id = format!("t{w}-{k}");
                        if !caches.upsert_task(task(&id, PENDING, 0, 0)).is_accepted() {
                            panic!("{id} recusada com terminais no cache");
                        }
                        assert!(caches
                            .upsert_task(task(
                                &id,
                                DONE,
                                now + 10_000 + (w * POR_THREAD + k) as u64,
                                0
                            ))
                            .is_accepted());
                    }
                })
            })
            .collect();
        for w in workers {
            w.join().unwrap();
        }
        let stats = caches.task_cache_stats();
        assert_eq!(stats.tasks_rejected, 0);
        assert!(
            stats.tasks_len <= CAP + THREADS,
            "teto estourado: {}",
            stats.tasks_len
        );
        assert_eq!(caches.rejections_of(CacheKind::Tasks), 0);
    }

    #[test]
    fn capacidade_da_variavel_de_ambiente() {
        assert_eq!(parse_max_tasks(None), MAX_TASKS_IN_CACHE);
        assert_eq!(parse_max_tasks(Some("")), MAX_TASKS_IN_CACHE);
        assert_eq!(parse_max_tasks(Some("  ")), MAX_TASKS_IN_CACHE);
        assert_eq!(parse_max_tasks(Some("4096")), 4096);
        assert_eq!(parse_max_tasks(Some(" 8 ")), 8);
        assert_eq!(parse_max_tasks(Some("0")), MAX_TASKS_IN_CACHE);
        assert_eq!(parse_max_tasks(Some("-1")), MAX_TASKS_IN_CACHE);
        assert_eq!(parse_max_tasks(Some("muito")), MAX_TASKS_IN_CACHE);
        // Sem a variável, o default do limite é a constante.
        assert!(
            std::env::var(MAX_TASKS_IN_CACHE_ENV).is_err(),
            "o teste pressupõe a variável ausente"
        );
        assert_eq!(CacheLimits::default().max_tasks, MAX_TASKS_IN_CACHE);
        assert_eq!(TopicCaches::new().max_tasks(), MAX_TASKS_IN_CACHE);
    }

    /// Admissão do cache de outputs sob pressão (T-914-08b). O que só se testa
    /// por dentro: a ordem das candidatas, a reconferência na remoção e a
    /// contagem por estado da tarefa. O fluxo com DDS de verdade está em
    /// `tests/output_cache_flow.rs`.
    mod outputs {
        use super::super::{
            next_output_victim_in, remove_output_victim_in, OutputPush, OutputRejectReason,
            OutputVictim,
        };
        use super::*;

        fn bloco(task_id: &str) -> TaskOutput {
            TaskOutput {
                task_id: task_id.into(),
                seq_num: 0,
                content: "b".into(),
                is_final: true,
                finish_reason: 0,
                agent_id: "a".into(),
                token_count: 1,
                emitted_at_ns: 1,
            }
        }

        fn aceito(caches: &TopicCaches, id: &str) -> bool {
            caches.push_output(bloco(id)).1
        }

        fn recusa(caches: &TopicCaches, id: &str) -> OutputRejectReason {
            match caches.push_output_typed(bloco(id)) {
                OutputPush::Rejected { reason, .. } => reason,
                OutputPush::Accepted(_) => panic!("{id} foi aceito; esperava recusa"),
            }
        }

        /// (recusas por estado da tarefa, chaves que saíram por estado), na
        /// ordem terminal, ausente, ativa.
        fn contadores(caches: &TopicCaches) -> ([u64; 3], [u64; 3]) {
            let s = caches.output_cache_stats();
            (s.keys_rejected, s.keys_evicted)
        }

        /// O cache de outputs no teto e chega o primeiro bloco de uma tarefa
        /// ativa: entra, e sai a saída da tarefa terminal completada há mais
        /// tempo. Antes toda chave nova era recusada — era bloco de tarefa
        /// ativa perdido.
        #[test]
        fn chave_nova_entra_no_teto_e_sai_a_terminal_mais_antiga() {
            let caches = small(3);
            let now = clock();
            for (id, status, done) in [
                ("ativa", RUNNING, 0),
                ("velha", DONE, now - 50),
                ("recente", DONE, now - 10),
            ] {
                assert!(caches.upsert_task(task(id, status, done, 0)).is_accepted());
                assert!(aceito(&caches, id), "primeiro bloco de {id}");
            }
            assert_eq!(caches.output_cache_stats().outputs_len, 3);

            // A tarefa ativa nova entra direto no mapa de tasks: pelo teto de
            // tasks (o mesmo 3) ela tiraria a "velha" inteira, e a vaga no
            // cache de outputs nasceria sem a política dele.
            caches.tasks.insert(
                "nova".into(),
                std::sync::Arc::new(task("nova", RUNNING, 0, 0)),
            );
            assert!(
                aceito(&caches, "nova"),
                "bloco de tarefa ativa recusado com terminal para sair"
            );

            assert!(
                caches.outputs_of("velha").is_empty(),
                "sai a saída da terminal mais antiga"
            );
            for id in ["ativa", "recente", "nova"] {
                assert_eq!(caches.outputs_of(id).len(), 1, "{id} fica");
            }
            assert_eq!(
                caches.output_bytes_of("velha"),
                0,
                "os bytes da chave que saiu saem do orçamento"
            );
            assert_eq!(contadores(&caches), ([0; 3], [1, 0, 0]));
        }

        /// Resíduo de tarefa que já saiu do cache de tasks (bloco atrasado que
        /// chega depois da evicção) sai antes da saída de qualquer terminal que
        /// ainda está no cache.
        #[test]
        fn residuo_de_tarefa_que_saiu_do_cache_sai_antes_das_terminais() {
            let caches = small(3);
            let now = clock();
            assert!(caches
                .upsert_task(task("recente", DONE, now - 10, 0))
                .is_accepted());
            assert!(aceito(&caches, "recente"));
            assert!(aceito(&caches, "orfa-1"));
            assert!(aceito(&caches, "orfa-2"));
            assert_eq!(caches.output_cache_stats().outputs_len, 3);

            assert!(caches
                .upsert_task(task("nova", RUNNING, 0, 0))
                .is_accepted());
            assert!(aceito(&caches, "nova"));

            assert_eq!(
                caches.outputs_of("recente").len(),
                1,
                "terminal que está no cache não sai enquanto há resíduo"
            );
            let orfas = caches.outputs_of("orfa-1").len() + caches.outputs_of("orfa-2").len();
            assert_eq!(orfas, 1, "sai um dos resíduos, e só um");
            assert_eq!(caches.outputs_of("nova").len(), 1);
            assert_eq!(contadores(&caches), ([0; 3], [0, 1, 0]));
        }

        /// Só com saída de tarefa ativa no cache, o bloco novo é recusado com
        /// motivo tipado e nada sai. (Os tetos de tasks e de outputs são o
        /// mesmo, então a quarta tarefa ativa entra direto no mapa de tasks.)
        #[test]
        fn so_com_ativas_recusa_tipada_e_bloco_de_tarefa_ativa_nao_sai() {
            let caches = small(3);
            for id in ["a", "b", "c"] {
                assert!(caches.upsert_task(task(id, RUNNING, 0, 0)).is_accepted());
                assert!(aceito(&caches, id));
            }
            caches
                .tasks
                .insert("d".into(), std::sync::Arc::new(task("d", RUNNING, 0, 0)));

            assert_eq!(recusa(&caches, "d"), OutputRejectReason::KeysFullActive);
            for id in ["a", "b", "c"] {
                assert_eq!(caches.outputs_of(id).len(), 1, "{id} fica");
            }
            assert!(caches.outputs_of("d").is_empty());
            assert_eq!(contadores(&caches), ([0, 0, 1], [0; 3]));
            assert_eq!(caches.rejections_of(CacheKind::Outputs), 1);
            assert_eq!(caches.cache_rejections(), 1);
            // `push_output` continua devolvendo o par.
            assert!(!caches.push_output(bloco("d")).1);
            assert_eq!(caches.rejections_of(CacheKind::Outputs), 2);
        }

        /// A recusa pelo teto de chaves é contada pelo estado da tarefa no
        /// cache de tasks: é o que separa bloco de tarefa ativa perdido de
        /// bloco atrasado de tarefa que já saiu.
        #[test]
        fn recusa_por_teto_de_chaves_e_contada_por_estado_da_tarefa() {
            let caches = small(1);
            let now = clock();
            assert!(caches
                .upsert_task(task("ativa", RUNNING, 0, 0))
                .is_accepted());
            assert!(aceito(&caches, "ativa"));
            // As demais entram direto no mapa: o teto de tasks é o mesmo.
            for (id, status, done) in [("term", DONE, now), ("pend", PENDING, 0)] {
                caches
                    .tasks
                    .insert(id.into(), std::sync::Arc::new(task(id, status, done, 0)));
            }
            for id in ["term", "orfa", "pend"] {
                assert_eq!(recusa(&caches, id), OutputRejectReason::KeysFullActive);
            }
            assert_eq!(
                caches.output_cache_stats().keys_rejected,
                [1, 1, 1],
                "terminal, ausente e ativa, uma de cada"
            );
            assert_eq!(caches.rejections_of(CacheKind::Outputs), 3);
        }

        /// Entre a escolha e a remoção a candidata deixa de ser tirável — a
        /// tarefa ausente volta ao cache, a terminal ganha tentativa nova: a
        /// remoção é barrada e os blocos ficam.
        #[test]
        fn candidata_que_mudou_antes_da_remocao_nao_perde_os_blocos() {
            let caches = small(4);
            let now = clock();
            assert!(caches
                .upsert_task(task("velha", DONE, now - 50, 0))
                .is_accepted());
            assert!(aceito(&caches, "velha"));
            assert!(aceito(&caches, "orfa"));

            let victim = next_output_victim_in(&caches.outputs, &caches.tasks);
            assert_eq!(victim, Some(OutputVictim::Absent("orfa".into())));
            assert!(caches
                .upsert_task(task("orfa", RUNNING, 0, 0))
                .is_accepted());
            assert!(!remove_output_victim_in(
                &caches.outputs,
                &caches.tasks,
                &victim.unwrap()
            ));
            assert_eq!(caches.outputs_of("orfa").len(), 1);

            let victim = next_output_victim_in(&caches.outputs, &caches.tasks);
            assert!(matches!(victim, Some(OutputVictim::Terminal(_))));
            assert!(caches
                .upsert_task(task("velha", PENDING, 0, 1))
                .is_accepted());
            assert!(!remove_output_victim_in(
                &caches.outputs,
                &caches.tasks,
                victim.as_ref().unwrap()
            ));
            assert_eq!(caches.outputs_of("velha").len(), 1);
            // Sem candidata tirável: só sobrou ativa (e a "velha" reativada).
            assert_eq!(next_output_victim_in(&caches.outputs, &caches.tasks), None);
        }
    }
}

#[cfg(test)]
mod budget_tests {
    //! T-914-07: a decisão e a soma do orçamento são uma operação só. Na API
    //! anterior (`admits` seguido de `add`) duas threads que liam o mesmo total
    //! passavam as duas — com um `Barrier` a corrida era determinística (vermelho
    //! registrado antes da correção: 16 aceitas para um teto de 10).
    use super::OutputBudget;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};

    const THREADS: usize = 16;
    const TETO: usize = 10;

    /// 16 threads disputam 10 unidades ao mesmo tempo: cabem exatamente 10.
    #[test]
    fn reservas_concorrentes_nao_passam_do_teto() {
        let budget = Arc::new(OutputBudget::with_caps(1 << 20, TETO));
        let largada = Arc::new(Barrier::new(THREADS));
        let aceitas = Arc::new(AtomicUsize::new(0));
        let handles: Vec<_> = (0..THREADS)
            .map(|i| {
                let budget = Arc::clone(&budget);
                let largada = Arc::clone(&largada);
                let aceitas = Arc::clone(&aceitas);
                std::thread::spawn(move || {
                    let task = format!("t{i}");
                    largada.wait();
                    if budget.reserve(&task, 1) {
                        aceitas.fetch_add(1, Ordering::SeqCst);
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(
            aceitas.load(Ordering::SeqCst),
            TETO,
            "só {TETO} das {THREADS} reservas cabem no teto"
        );
        assert_eq!(budget.total() as usize, TETO, "total");
        assert!(budget.peak() as usize <= TETO, "pico passou do teto");
        // Cada aceita vale um byte; as recusadas não deixaram rastro.
        let contadas = (0..THREADS)
            .filter(|i| budget.of(&format!("t{i}")) == 1)
            .count();
        assert_eq!(contadas, TETO, "bytes por chave");
    }

    #[test]
    fn reserva_que_nao_cabe_nao_muda_nada() {
        let budget = OutputBudget::with_caps(8, 10);
        assert!(budget.reserve("a", 6));
        assert!(!budget.reserve("a", 3), "por chave: 6 + 3 > 8");
        assert_eq!((budget.of("a"), budget.total()), (6, 6));
        assert!(!budget.reserve("b", 9), "chunk maior que o teto por chave");
        assert_eq!(budget.of("b"), 0, "chave recusada não nasce");
        assert!(!budget.reserve("c", 5), "total: 6 + 5 > 10");
        assert_eq!(budget.of("c"), 0);
        assert_eq!(budget.total(), 6, "a recusa não soma");
        assert!(budget.reserve("c", 4));
        assert_eq!(budget.total(), 10);
        assert!(!budget.reserve("d", 1), "teto cheio");
    }

    #[test]
    fn troca_liquida_obedece_os_dois_tetos() {
        let budget = OutputBudget::with_caps(8, 10);
        assert!(budget.reserve("a", 6));
        assert!(budget.reserve("b", 4));
        assert_eq!(budget.total(), 10);

        assert!(budget.replace("a", 6, 2), "troca que diminui");
        assert_eq!((budget.of("a"), budget.total()), (2, 6));
        assert!(budget.replace("a", 2, 5), "troca que cresce e cabe");
        assert_eq!((budget.of("a"), budget.total()), (5, 9));
        assert!(!budget.replace("b", 4, 6), "9 - 4 + 6 > 10");
        assert_eq!(
            (budget.of("b"), budget.total()),
            (4, 9),
            "recusa não altera"
        );
        assert!(!budget.replace("a", 5, 9), "9 > teto por chave");
        assert!(!budget.replace("a", 5, 8), "9 - 5 + 8 = 12 > 10");
        assert_eq!((budget.of("a"), budget.total()), (5, 9));
        assert!(budget.replace("a", 5, 0), "só sai");
        assert_eq!((budget.of("a"), budget.total()), (0, 4));
        assert!(budget.replace("a", 0, 3));
        assert_eq!((budget.of("a"), budget.total()), (3, 7));
        assert!(budget.replace("nova", 0, 3), "chave ausente: entra");
        assert_eq!((budget.of("nova"), budget.total()), (3, 10));
        assert!(budget.replace("nova", 3, 3), "troca igual");
        assert_eq!(budget.total(), 10);
        assert_eq!(budget.peak(), 10);
    }

    /// Reservas e trocas concorrentes em chaves distintas: o total nunca passa
    /// do teto e, no fim, é igual à soma das chaves.
    #[test]
    fn reservas_e_trocas_concorrentes_fecham_a_conta() {
        const CHAVES: usize = 8;
        const PASSOS: usize = 4_000;
        let budget = Arc::new(OutputBudget::with_caps(100, 1_000));
        let parar = Arc::new(AtomicBool::new(false));
        let violacoes = Arc::new(AtomicUsize::new(0));
        let vigia = {
            let budget = Arc::clone(&budget);
            let parar = Arc::clone(&parar);
            let violacoes = Arc::clone(&violacoes);
            std::thread::spawn(move || {
                while !parar.load(Ordering::SeqCst) {
                    if budget.total() > 1_000 {
                        violacoes.fetch_add(1, Ordering::SeqCst);
                    }
                    std::hint::spin_loop();
                }
            })
        };
        let handles: Vec<_> = (0..CHAVES)
            .map(|i| {
                let budget = Arc::clone(&budget);
                std::thread::spawn(move || {
                    let chave = format!("k{i}");
                    for passo in 0..PASSOS {
                        if passo % 7 == 0 {
                            // Devolve 30 bytes (satura em zero se não houver).
                            assert!(budget.replace(&chave, 30, 0));
                        } else {
                            let _ = budget.reserve(&chave, 10);
                        }
                        if budget.total() > 1_000 {
                            panic!("total {} passou do teto", budget.total());
                        }
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        parar.store(true, Ordering::SeqCst);
        vigia.join().unwrap();
        assert_eq!(
            violacoes.load(Ordering::SeqCst),
            0,
            "o vigia viu o teto estourar"
        );
        assert!(budget.peak() <= 1_000);
        let soma: usize = (0..CHAVES).map(|i| budget.of(&format!("k{i}"))).sum();
        assert_eq!(budget.total() as usize, soma, "total != soma das chaves");
        for i in 0..CHAVES {
            if i % 2 == 0 {
                budget.remove_key(&format!("k{i}"));
            }
        }
        let soma_impar: usize = (0..CHAVES)
            .filter(|i| i % 2 == 1)
            .map(|i| budget.of(&format!("k{i}")))
            .sum();
        assert_eq!(budget.total() as usize, soma_impar, "remove_key desconta");
    }
}
