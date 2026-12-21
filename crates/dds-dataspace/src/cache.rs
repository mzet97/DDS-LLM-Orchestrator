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
use std::collections::{BTreeMap, VecDeque};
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

/// Contabilidade de bytes do cache de `TaskOutput` (FIX12).
///
/// Tetos EXPLÍCITOS por task e global. Estourar **rejeita a admissão** de
/// forma tipada (o chamador recebe `accepted == false` e a montagem do
/// artefato vira `SeqGap`) — nunca descarta em silêncio. Sob concorrência a
/// checagem e a atualização não são atômicas entre si: o teto é "soft" por
/// algumas amostras, o que é aceitável para um limite de proteção de memória.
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

    /// `true` quando o chunk cabe nos dois tetos.
    pub fn admits(&self, task_id: &str, bytes: usize) -> bool {
        if bytes > self.per_key_cap {
            return false;
        }
        let cur = self.per_key.get(task_id).map(|v| *v).unwrap_or(0);
        if cur.saturating_add(bytes) > self.per_key_cap {
            return false;
        }
        self.total
            .load(Ordering::Relaxed)
            .saturating_add(bytes as u64)
            <= self.total_cap as u64
    }

    /// `true` quando a TROCA de um chunk já presente (`old_bytes`) por um
    /// novo (`new_bytes`) cabe nos dois tetos — o dedup por `seq_num` não
    /// pode ser barrado pelo próprio chunk que ele substitui.
    pub fn admits_replacing(&self, task_id: &str, new_bytes: usize, old_bytes: usize) -> bool {
        if new_bytes > self.per_key_cap {
            return false;
        }
        let cur = self.per_key.get(task_id).map(|v| *v).unwrap_or(0);
        let net_key = cur.saturating_sub(old_bytes).saturating_add(new_bytes);
        if net_key > self.per_key_cap {
            return false;
        }
        let net_total = self
            .total
            .load(Ordering::Relaxed)
            .saturating_sub(old_bytes as u64)
            .saturating_add(new_bytes as u64);
        net_total <= self.total_cap as u64
    }

    pub fn add(&self, task_id: &str, bytes: usize) {
        if let Some(mut cur) = self.per_key.get_mut(task_id) {
            *cur += bytes;
        } else {
            *self.per_key.entry(task_id.to_string()).or_insert(0) += bytes;
        }
        let total = self.total.fetch_add(bytes as u64, Ordering::Relaxed) + bytes as u64;
        self.peak.fetch_max(total, Ordering::Relaxed);
    }

    // `fetch_update` foi renomeado para `try_update` no nightly; o stable do
    // projeto ainda nao expoe o novo nome. O allow mantem os jobs de Miri e
    // ASan (nightly, `-D warnings`) compilando sem mudar o comportamento.
    #[allow(deprecated)]
    pub fn sub(&self, task_id: &str, bytes: usize) {
        if let Some(mut e) = self.per_key.get_mut(task_id) {
            *e = e.saturating_sub(bytes);
        }
        let _ = self
            .total
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
                Some(cur.saturating_sub(bytes as u64))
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
    /// Cache saturado mesmo após eviction de terminais: a amostra NÃO está
    /// no cache. O chamador não deve entregá-la ao consumidor.
    Rejected(ArcTask),
}

impl TaskUpsert {
    /// `true` quando a amostra entregue é recuperável do cache.
    pub fn is_accepted(&self) -> bool {
        matches!(self, TaskUpsert::Accepted(_))
    }

    /// Consome o resultado e devolve o Arc (vencedor ou rejeitado).
    pub fn into_arc(self) -> ArcTask {
        match self {
            TaskUpsert::Accepted(t) | TaskUpsert::Rejected(t) => t,
        }
    }
}

impl Deref for TaskUpsert {
    type Target = ArcTask;
    fn deref(&self) -> &ArcTask {
        match self {
            TaskUpsert::Accepted(t) | TaskUpsert::Rejected(t) => t,
        }
    }
}

fn cache_accepts_key<V>(cache: &FastMap<String, V>, key: &str) -> bool {
    cache_accepts_key_with_cap(cache, key, MAX_TASKS_IN_CACHE)
}

/// Variante com cap explícito (T-890): mapas pequenos por design (ex. presença
/// de Studio) usam cap dedicado em vez do cap geral de tasks. Mesma semântica
/// "soft" de [`cache_accepts_key`].
fn cache_accepts_key_with_cap<V>(cache: &FastMap<String, V>, key: &str, cap: usize) -> bool {
    cache.contains_key(key) || cache.len() < cap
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
}

/// A rejeição N é logada na primeira vez e depois a cada tantas: um `warn!`
/// por amostra rejeitada amplificava o log justamente sob saturação. Os
/// contadores (`task_cache_stats`, [`TopicCaches::cache_rejections`],
/// [`TopicCaches::output_bytes_rejected`]) continuam exatos.
const REJECTION_LOG_EVERY: u64 = 256;

fn log_rejection(rejected_total: u64) -> bool {
    // Os contadores começam em 1; o `> 0` só fecha a porta para um eventual
    // chamador passando 0 (0 é múltiplo de tudo).
    rejected_total == 1
        || (rejected_total > 0 && rejected_total.is_multiple_of(REJECTION_LOG_EVERY))
}

impl TopicCaches {
    pub fn new() -> Self {
        Self::default()
    }

    /// Contabiliza uma rejeição de admissão nos caches fora o de tasks e
    /// devolve o Arc rejeitado (o chamador decide descartar; streams NÃO
    /// entregam — T-820-06).
    fn reject<T>(&self, arc: Arc<T>) -> Arc<T> {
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

    /// Rejeição pelo teto de bytes dos outputs: loga a causa na primeira vez
    /// e depois a cada [`REJECTION_LOG_EVERY`] e fecha a rejeição genérica.
    fn reject_output_bytes(&self, arc: ArcTaskOutput, chunk_bytes: usize) -> ArcTaskOutput {
        let by_bytes = self.output_bytes_rejected.fetch_add(1, Ordering::Relaxed) + 1;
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
    /// Sob pressão (cap), tenta eviction de terminais antes de rejeitar
    /// (RUST-CACHE-006): o cache volta a aceitar tasks novas depois que
    /// terminais antigas saem.
    ///
    /// Aquisições do shard (review de 2026-12-18 — conferido no código,
    /// não mudado): chave já presente, que é o caso de todo tick, custa
    /// `contains_key` + `get_mut` e nenhuma alocação; a checagem do cap e o
    /// `entry()` só acontecem para chave nova, uma vez por task. A varredura
    /// do hot path é [`Self::all_tasks`]: 40 µs com o cache cheio (2 048
    /// tasks), medido em release.
    pub fn upsert_task(&self, task: Task) -> TaskUpsert {
        // Cap soft verificado ANTES do entry(): `len()` trava todos os shards
        // e não pode ser chamado segurando o guard de um shard (deadlock).
        if !self.tasks.contains_key(&task.task_id) && self.tasks.len() >= MAX_TASKS_IN_CACHE {
            // Evict-before-reject: alivia terminais antigas e re-checa.
            self.evict_terminal_tasks(TERMINAL_TTL_UNDER_PRESSURE);
            if self.tasks.len() >= MAX_TASKS_IN_CACHE {
                let rejected_total = self.tasks_rejected.fetch_add(1, Ordering::Relaxed) + 1;
                // P2 (review de 2026-12-18): era um `warn!` por task
                // rejeitada — sob saturação o log virava o gargalo.
                if log_rejection(rejected_total) {
                    tracing::warn!(
                        cache_size = self.tasks.len(),
                        rejected_total,
                        "task cache full, rejecting new task (NOT delivered downstream)"
                    );
                }
                return TaskUpsert::Rejected(Arc::new(task));
            }
        }
        if let Some(mut e) = self.tasks.get_mut(&task.task_id) {
            if supersedes(&task, e.value()) {
                *e.value_mut() = Arc::new(task);
            }
            return TaskUpsert::Accepted(Arc::clone(e.value()));
        }
        match self.tasks.entry(task.task_id.clone()) {
            Entry::Occupied(mut e) => {
                if supersedes(&task, e.get()) {
                    *e.get_mut() = Arc::new(task);
                }
                TaskUpsert::Accepted(Arc::clone(e.get()))
            }
            Entry::Vacant(e) => TaskUpsert::Accepted(Arc::clone(&e.insert(Arc::new(task)))),
        }
    }

    /// Upsert de agente: vence o maior `last_update_ns` (heartbeat mais recente).
    ///
    /// Retorna `(Arc vencedor, accepted)` — `accepted == false` significa
    /// cache saturado e a amostra NÃO está legível via `read_agent`
    /// (T-820-06: o chamador/stream não deve entregá-la).
    pub fn upsert_agent(&self, state: AgentState) -> (ArcAgentState, bool) {
        if !cache_accepts_key(&self.agents, &state.agent_id) {
            return (self.reject(Arc::new(state)), false);
        }
        // P2 (review 2026-12-18): antes, `and_modify` clonava o `AgentState`
        // inteiro (com todas as Strings) a cada heartbeat mais recente. Com o
        // `Entry` explícito o estado é MOVIDO para dentro do `Arc`, sem clone,
        // e a atomicidade do `entry()` — que o `get_mut` + `or_insert` perdia —
        // continua valendo.
        match self.agents.entry(state.agent_id.clone()) {
            Entry::Occupied(mut occupied) => {
                if state.last_update_ns >= occupied.get().last_update_ns {
                    occupied.insert(Arc::new(state));
                }
                (Arc::clone(occupied.get()), true)
            }
            Entry::Vacant(vacant) => {
                // `insert` devolve o `RefMut` do shard; o `Arc` é clonado por
                // deref (o guard é solto no fim do braço).
                let inserted = vacant.insert(Arc::new(state));
                (Arc::clone(&inserted), true)
            }
        }
    }

    /// Append de output com dedup por `(task_id, seq_num)` (reentrega DDS não duplica).
    /// Limita a `MAX_CHUNKS_PER_KEY` entradas por task para evitar OOM.
    ///
    /// Retorna `(Arc, accepted)` — `accepted == false` quando o cap do cache
    /// rejeitou a amostra (não legível via `outputs_of`; T-820-06).
    pub fn push_output(&self, output: TaskOutput) -> (ArcTaskOutput, bool) {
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
        // (2) Chave NOVA (uma vez por task): o cap (`cache_accepts_key` chama
        // `len()`, que trava todos os shards — não pode rodar com guard vivo) e
        // o orçamento decidem ANTES de a chave nascer; o `or_default()` antigo
        // inseria a chave VAZIA e um primeiro chunk rejeitado ficava ocupando
        // vaga no cap.
        let accepted = if let Some(mut entry) = self.outputs.get_mut(&arc.task_id) {
            Self::push_output_into(&mut entry, &arc, chunk_bytes, &self.output_budget)
        } else {
            if !cache_accepts_key(&self.outputs, &arc.task_id) {
                return (self.reject(arc), false);
            }
            match self.outputs.entry(arc.task_id.clone()) {
                // Outra thread inseriu a chave entre o `get_mut` e o `entry`.
                Entry::Occupied(mut occupied) => Self::push_output_into(
                    occupied.get_mut(),
                    &arc,
                    chunk_bytes,
                    &self.output_budget,
                ),
                Entry::Vacant(vacant) => {
                    if !self.output_budget.admits(&arc.task_id, chunk_bytes) {
                        false
                    } else {
                        let mut chunks: BTreeMap<u32, ArcTaskOutput> = BTreeMap::new();
                        chunks.insert(arc.seq_num, Arc::clone(&arc));
                        self.output_budget.add(&arc.task_id, chunk_bytes);
                        vacant.insert(chunks);
                        true
                    }
                }
            }
        };
        if !accepted {
            // Os guards de shard já foram soltos (fim do braço): a rejeição mexe
            // em outros mapas.
            return (self.reject_output_bytes(arc, chunk_bytes), false);
        }
        (arc, true)
    }

    /// Dedup por `seq_num`, troca líquida no orçamento e evicção do chunk mais
    /// antigo no cap, sobre a entrada que já existe. `false` = o orçamento
    /// recusou e nada foi alterado.
    fn push_output_into(
        entry: &mut BTreeMap<u32, ArcTaskOutput>,
        arc: &ArcTaskOutput,
        chunk_bytes: usize,
        budget: &OutputBudget,
    ) -> bool {
        let seq = arc.seq_num;
        let old_bytes = entry.get(&seq).map(|o| output_chunk_bytes(o));
        // FIX12: tetos EXPLÍCITOS de memória (por task e global), contando a
        // troca LÍQUIDA quando o mesmo `seq_num` já está no cache — o dedup não
        // pode ser barrado pelo próprio chunk que substitui. Estourar rejeita a
        // admissão de forma tipada: a amostra NÃO fica legível.
        let fits = match old_bytes {
            Some(old) => budget.admits_replacing(&arc.task_id, chunk_bytes, old),
            None => budget.admits(&arc.task_id, chunk_bytes),
        };
        if !fits {
            return false;
        }
        if let Some(existing) = entry.get_mut(&seq) {
            if arc.emitted_at_ns >= existing.emitted_at_ns {
                *existing = Arc::clone(arc);
                let old = old_bytes.unwrap_or(0);
                if old >= chunk_bytes {
                    budget.sub(&arc.task_id, old - chunk_bytes);
                } else {
                    budget.add(&arc.task_id, chunk_bytes - old);
                }
            }
        } else {
            if entry.len() >= MAX_CHUNKS_PER_KEY {
                if let Some((_, removed)) = entry.pop_first() {
                    budget.sub(&arc.task_id, output_chunk_bytes(&removed));
                }
            }
            entry.insert(seq, Arc::clone(arc));
            budget.add(&arc.task_id, chunk_bytes);
        }
        true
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
        if self.llm_requests.len() >= MAX_TASKS_IN_CACHE {
            return (self.reject(Arc::new(req)), false);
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
        if !cache_accepts_key(&self.llm_results, &arc.request_id) {
            return (self.reject(arc), false);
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
        if !cache_accepts_key(&self.llm_errors, &error.request_id) {
            return (self.reject(Arc::new(error)), false);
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
        if !cache_accepts_key(&self.context_snapshots, &snap.context_id) {
            return (self.reject(Arc::new(snap)), false);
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
        if !cache_accepts_key(&self.context_updates, &arc.context_id) {
            return (self.reject(arc), false);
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
        if !cache_accepts_key(&self.tool_calls, &call.call_id) {
            return (self.reject(Arc::new(call)), false);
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
        if !cache_accepts_key(&self.execution_traces, &arc.trace_id) {
            return (self.reject(arc), false);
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
        if !cache_accepts_key(&self.security_snapshots, &snap.policy_id) {
            return (self.reject(Arc::new(snap)), false);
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
        if !cache_accepts_key(&self.security_updates, &arc.policy_id) {
            return (self.reject(arc), false);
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
        if !cache_accepts_key(&self.qos_routing, &profile.profile_id) {
            return (self.reject(Arc::new(profile)), false);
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
        if !cache_accepts_key(&self.qos_metrics, &metric.metric_id) {
            return (self.reject(Arc::new(metric)), false);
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
        if !cache_accepts_key(&self.qos_violations, &violation.violation_id) {
            return (self.reject(Arc::new(violation)), false);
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
        if !cache_accepts_key(&self.discovery_events, &event.event_id) {
            return (self.reject(Arc::new(event)), false);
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
        if !cache_accepts_key(&self.system_metrics, &key) {
            return (self.reject(Arc::new(metric)), false);
        }
        (
            self.system_metrics
                .entry(key)
                .and_modify(|cur| {
                    if metric.timestamp_ns >= cur.timestamp_ns {
                        *cur = Arc::new(metric.clone());
                    }
                })
                .or_insert_with(|| Arc::new(metric))
                .clone(),
            true,
        )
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
        if !cache_accepts_key(&self.server_status, &status.server_id) {
            return (self.reject(Arc::new(status)), false);
        }
        (
            self.server_status
                .entry(status.server_id.clone())
                .and_modify(|cur| *cur = Arc::new(status.clone()))
                .or_insert_with(|| Arc::new(status))
                .clone(),
            true,
        )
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
            return (self.reject(Arc::new(presence)), false);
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

    /// Remove dados associados a tasks em estado terminal (DONE/FAILED) completadas
    /// há mais de `max_age`. Evita crescimento indefinido dos caches Vec.
    pub fn evict_terminal_tasks(&self, max_age: std::time::Duration) {
        let now_ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        let max_age_ns = max_age.as_nanos() as u64;

        let terminal_ids: Vec<String> = self
            .tasks
            .iter()
            .filter(|t| {
                orch_common::TaskStatus::is_terminal_i32(t.status)
                    && t.completed_at_ns > 0
                    && now_ns.saturating_sub(t.completed_at_ns) > max_age_ns
            })
            .map(|t| t.task_id.clone())
            .collect();

        for id in &terminal_ids {
            // `self.tasks` primeiro — sem isto, o mapa principal nunca
            // encolhe e todo scan de `all_tasks()` (ex.: `reap_dead_agents`,
            // rodando a cada ~2s) itera o histórico completo de TODA task já
            // vista pelo processo, ficando mais caro a cada ciclo ao longo
            // de uma campanha de horas — achado real da Rodada 6/7. Este era
            // o único mapa que o método não removia, apesar do próprio
            // `terminal_ids` ser computado a partir dele.
            self.tasks.remove(id);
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

        if !terminal_ids.is_empty() {
            self.tasks_evicted
                .fetch_add(terminal_ids.len() as u64, Ordering::Relaxed);
            tracing::debug!(
                count = terminal_ids.len(),
                "cache eviction: terminal tasks cleaned"
            );
        }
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
                tracing::info!(
                    target: "cache_stats",
                    tasks_len = stats.tasks_len,
                    tasks_rejected = stats.tasks_rejected,
                    tasks_evicted = stats.tasks_evicted,
                    cache_rejections = caches.cache_rejections(),
                    output_bytes_rejected = caches.output_bytes_rejected(),
                    output_bytes = caches.output_bytes(),
                    output_bytes_peak = caches.output_bytes_peak(),
                    rss_kb = resident_set_kb(),
                    "cache_stats"
                );
            }
        }
    });
}

/// Contadores de pressão do cache de tasks (ver [`TopicCaches::task_cache_stats`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskCacheStats {
    pub tasks_len: usize,
    pub tasks_rejected: u64,
    pub tasks_evicted: u64,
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
