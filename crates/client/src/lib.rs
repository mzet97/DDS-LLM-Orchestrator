//! # Client — Submissão de tasks (Fase 3)
//!
//! Substitui `src/orchestrator/client/` (~0,2k LOC Python).
//! Resolve o deadlock de 20 clientes: UM participante servindo N tasks async.
//!
//! ## REQ-410/411
//! - `submit(task) -> Future<Result>` + stream de chunks
//! - ≥ 50 clientes concorrentes sem deadlock

pub mod dag_runner;
pub mod wf_assembly;

/// Capacidade padrão de cada canal de eventos do cliente (`Tasks` e
/// `TaskOutput`), em amostras. Os pumps do `DdsClientDds` publicam neles toda
/// amostra DDS; um consumidor mais lento que a malha enche o canal, e a
/// request dele falha com [`ClientError::EventLagged`] (`skipped` diz quantas
/// amostras ficaram para trás).
pub const DEFAULT_EVENT_CHANNEL_CAPACITY: usize = 4096;

use dds_contract::generated::dds_llm_orchestrator::Task;
use std::time::{SystemTime, UNIX_EPOCH};

/// Erro do cliente.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("timeout aguardando resultado da task {0}")]
    Timeout(String),
    #[error("task falhou: {0}")]
    TaskFailed(String),
    #[error("DDS error: {0}")]
    DdsError(String),
    #[error("canal de eventos {topic} perdeu {skipped} amostras")]
    EventLagged { topic: &'static str, skipped: u64 },
    #[error("canal de eventos {0} foi encerrado")]
    EventChannelClosed(&'static str),
    #[error("DdsClientDds requer um runtime Tokio ativo")]
    RuntimeUnavailable,
    #[error("falha ao inicializar o pump DDS do tópico {0}")]
    EventPumpInit(&'static str),
    /// T-820-11: stream de `TaskOutput` com buraco de `seq_num` — chunk
    /// intermediário perdido no transporte. Sem esta checagem o cliente
    /// concatenava o conteúdo truncado com `success: true` (corrupção
    /// silenciosa). `expected` é o `seq_num` que deveria vir na posição;
    /// `got` é o que veio.
    #[error(
        "stream incompleto da task {task_id}: esperado seq_num {expected}, recebido {got} (chunk perdido)"
    )]
    IncompleteStream {
        task_id: String,
        expected: u32,
        got: u32,
    },
    /// T-820-11: o orchestrator respondeu HTTP não-2xx — `status` com o código
    /// e `body` com o corpo truncado (256 chars) para diagnóstico.
    #[error("HTTP {status} do orchestrator: {body}")]
    HttpStatus { status: u16, body: String },
}

/// Configuração do cliente.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub client_id: String,
    pub dds_domain: u32,
    pub timeout_ms: u64,
    /// Capacidade (em amostras) de cada canal de eventos do cliente
    /// ([`DEFAULT_EVENT_CHANNEL_CAPACITY`]). P2 do review de 2026-12-18: era
    /// constante privada do módulo `dds_impl`, sem como ajustar sem
    /// recompilar. Mínimo efetivo: 1.
    pub event_channel_capacity: usize,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            client_id: format!("client-{}", uuid::Uuid::new_v4()),
            dds_domain: 0,
            timeout_ms: 120_000,
            event_channel_capacity: DEFAULT_EVENT_CHANNEL_CAPACITY,
        }
    }
}

/// Resultado de uma task.
#[derive(Debug, Clone)]
pub struct TaskResult {
    pub task_id: String,
    pub content: String,
    pub success: bool,
    pub latency_ms: u64,
    /// O-1 (TTFC/ICL): latência do PRIMEIRO chunk observado. Em modo
    /// não-streaming (sem chunks parciais) o único chunk é o final —
    /// ttfc_ms ≈ latency_ms (TTFC = 100% do total, o estado pré-O-1).
    pub ttfc_ms: u64,
    pub tokens_prompt: u32,
    pub tokens_completion: u32,
}

/// Cliente DDS — submete tasks e recebe resultados.
///
/// Usa UM participante DDS para N tasks async (resolve deadlock de 20).
/// Para DDS real, use `dds_impl::DdsClientDds` (feature-gated).
pub struct DdsClient {
    config: ClientConfig,
}

impl DdsClient {
    pub fn new(config: ClientConfig) -> Self {
        Self { config }
    }

    /// Cria uma task PENDING para submissão.
    pub fn create_task(
        &self,
        model: &str,
        messages_json: &str,
        priority: i32,
        stream: bool,
    ) -> Task {
        let now_ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;

        Task {
            task_id: uuid::Uuid::new_v4().to_string(),
            client_id: self.config.client_id.clone(),
            assigned_agent: String::new(),
            target_agent: String::new(),
            model_required: 0,
            model_name: model.to_string(),
            messages_json: messages_json.to_string(),
            temperature: 0.7,
            max_tokens: 256,
            stream,
            status: 0, // PENDING
            priority,
            created_at_ns: now_ns,
            assigned_at_ns: 0,
            started_at_ns: 0,
            completed_at_ns: 0,
            deadline_ns: now_ns + self.config.timeout_ms * 1_000_000,
            retry_count: 0,
            finish_reason: String::new(),
            t_serialization_ns: 0,
            t_transport_send_ns: 0,
            t_agent_queue_ns: 0,
            t_inference_ns: 0,
            t_transport_return_ns: 0,
            t_deserialization_ns: 0,
        }
    }

    /// Submete task via HTTP (paridade com API do orchestrator).
    pub async fn submit_http(
        &self,
        orchestrator_url: &str,
        task: &Task,
    ) -> Result<String, ClientError> {
        let client = reqwest::Client::new();
        let url = format!("{}/api/v1/chat/completions", orchestrator_url);

        // T-820-11: JSON malformado propaga erro — o `unwrap_or_default()`
        // original enviava `messages: []` silenciosamente (mesma classe do
        // fix do engine HTTP, T-820-09).
        let messages: Vec<serde_json::Value> = serde_json::from_str(&task.messages_json)
            .map_err(|e| ClientError::DdsError(format!("messages_json malformado: {e}")))?;

        let body = serde_json::json!({
            "model": task.model_name,
            "messages": messages,
            "temperature": task.temperature,
            "max_tokens": task.max_tokens,
            "stream": task.stream,
        });

        let resp = client
            .post(&url)
            .json(&body)
            .send()
            .await
            .map_err(|e| ClientError::DdsError(e.to_string()))?;

        // T-820-11: não-2xx vira erro tipado com status + corpo truncado —
        // antes o `.json()` sobre um corpo de erro HTML/texto falhava com
        // "resposta sem task_id"/erro de decode, escondendo o status real.
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            let truncated: String = body.chars().take(256).collect();
            return Err(ClientError::HttpStatus {
                status: status.as_u16(),
                body: truncated,
            });
        }

        let data: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ClientError::DdsError(e.to_string()))?;

        data.get("task_id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| ClientError::DdsError("resposta sem task_id".into()))
    }
}

/// T-820-11: valida que os `seq_num` coletados de um `TaskOutput` são
/// contíguos **a partir de `base`**. Retorna `Some((expected, got))` no
/// primeiro buraco, `None` se completo.
///
/// A base é [`dds_contract::attempt::seq_base`] do `retry_count` da tentativa:
/// desde a identidade de tentativa (W1) o agente publica
/// `seq_base(retry_count) + i`, então uma task reatribuída pelo reaper **não**
/// começa em 0. Validar com base 0 rejeitaria todo failover com
/// `IncompleteStream` falso.
///
/// Pública de propósito: [`dds_impl::DdsClientDds::submit`] usa a mesma
/// checagem antes de reportar `success: true`, e consumidores de
/// `submit_stream` (que recebem os chunks parciais e podem terminar sem o
/// erro de contiguidade, ex.: cancelamento) precisam poder validar a coleção
/// que acumularam. Compilada e testada também sem a feature `dds`.
pub fn seq_gap_from(base: u32, seq_nums: impl Iterator<Item = u32>) -> Option<(u32, u32)> {
    let mut seq_nums: Vec<u32> = seq_nums.collect();
    seq_nums.sort_unstable();
    // A entrega do DDS é at-least-once: a MESMA amostra `(task_id, seq_num)`
    // pode chegar duas vezes (redelivery/confirmação perdida). O contrato
    // deduplica por essa chave, então duplicata não é buraco — buraco é
    // `seq_num` ausente depois do dedup.
    seq_nums.dedup();
    for (idx, seq) in seq_nums.iter().enumerate() {
        let expected = base.saturating_add(idx as u32);
        if *seq != expected {
            return Some((expected, *seq));
        }
    }
    None
}

/// Atalho de [`seq_gap_from`] para a primeira tentativa (`base == 0`).
pub fn seq_gap(seq_nums: impl Iterator<Item = u32>) -> Option<(u32, u32)> {
    seq_gap_from(0, seq_nums)
}

#[cfg(test)]
mod tests {
    use super::{seq_gap, seq_gap_from};

    /// T-820-11: sequência completa 0..n → sem buraco.
    #[test]
    fn seq_gap_aceita_sequencia_contigua_fora_de_ordem() {
        assert_eq!(seq_gap([2u32, 0, 3, 1].into_iter()), None);
        assert_eq!(seq_gap([0u32].into_iter()), None);
        assert_eq!(seq_gap(std::iter::empty()), None);
    }

    /// T-820-11: chunk intermediário perdido → buraco detectado com o par
    /// (esperado, recebido).
    #[test]
    fn seq_gap_detecta_chunk_perdido_no_meio() {
        assert_eq!(seq_gap([0u32, 1, 3, 4].into_iter()), Some((2, 3)));
        // Primeiro chunk perdido: esperado 0, recebido 1.
        assert_eq!(seq_gap([1u32, 2].into_iter()), Some((0, 1)));
        // Buraco depois de duplicatas: o dedup não esconde chunk perdido.
        assert_eq!(seq_gap([0u32, 0, 2].into_iter()), Some((1, 2)));
    }

    /// Entrega at-least-once: duplicata de `(task_id, seq_num)` é dedupada e
    /// não vira erro (medido no braço DDS: 2 runs em 40 falharam com
    /// "esperado seq_num 1, recebido 0").
    #[test]
    fn seq_gap_tolera_duplicata_at_least_once() {
        assert_eq!(seq_gap([0u32, 0].into_iter()), None);
        assert_eq!(seq_gap([0u32, 1, 1].into_iter()), None);
        assert_eq!(seq_gap([1u32, 0, 1, 0].into_iter()), None);
    }

    /// Identidade de tentativa (W1): uma task reatribuída publica a partir de
    /// `seq_base(retry_count)` — validar com base 0 rejeitaria todo failover
    /// com `IncompleteStream` falso.
    #[test]
    fn seq_gap_from_aceita_tentativa_reatribuida() {
        let base = dds_contract::attempt::seq_base(1);
        assert_eq!(base, 1 << 20);
        assert_eq!(
            seq_gap_from(base, [base, base + 1, base + 2].into_iter()),
            None
        );
        // Primeiro chunk da tentativa perdido.
        assert_eq!(
            seq_gap_from(base, [base + 1, base + 2].into_iter()),
            Some((base, base + 1))
        );
        // Buraco no meio.
        assert_eq!(
            seq_gap_from(base, [base, base + 2].into_iter()),
            Some((base + 1, base + 2))
        );
        // Duplicata at-least-once continua tolerada.
        assert_eq!(seq_gap_from(base, [base, base, base + 1].into_iter()), None);
    }

    /// Chunks de outra tentativa não são contíguos a partir desta base.
    #[test]
    fn seq_gap_from_rejeita_chunks_de_outra_tentativa() {
        let base = dds_contract::attempt::seq_base(1);
        assert_eq!(seq_gap_from(base, [0u32, 1].into_iter()), Some((base, 0)));
    }
}

// ── Implementação DDS real (T-410, REQ-410/411) ────────────────────────────

/// Cliente DDS real — UM participante servindo N tasks async (resolve o
/// deadlock de 20 clientes do Python: cada cliente Python criava um
/// DDSDataSpace com 17 tópicos+threads e o GIL travava em 20).
#[cfg(feature = "dds")]
pub mod dds_impl {
    use super::{seq_gap_from, ClientConfig, ClientError, TaskResult};
    use async_stream::stream;
    use dashmap::DashMap;
    use dds_contract::generated::dds_llm_orchestrator::{Task, TaskOutput};
    use dds_dataspace::api::DataSpaceApi;
    use dds_dataspace::DataSpace;
    use futures_core::Stream;
    use futures_util::StreamExt;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use tokio::sync::{broadcast, mpsc};
    use tokio::task::JoinHandle;

    use std::sync::atomic::{AtomicU64, Ordering};

    const TASKS_TOPIC: &str = "Tasks";
    const TASK_OUTPUT_TOPIC: &str = "TaskOutput";

    enum RoutedEvent<T> {
        Sample(T),
        Lagged,
    }

    type TaskWaiters =
        Arc<DashMap<String, mpsc::Sender<RoutedEvent<dds_dataspace::cache::ArcTask>>>>;
    type OutputWaiters =
        Arc<DashMap<String, mpsc::Sender<RoutedEvent<dds_dataspace::cache::ArcTaskOutput>>>>;

    pub struct DdsClientDds {
        config: ClientConfig,
        dataspace: Arc<DataSpace>,
        #[allow(dead_code)]
        tasks_rx: broadcast::Receiver<dds_dataspace::cache::ArcTask>,
        #[allow(dead_code)]
        outputs_rx: broadcast::Receiver<dds_dataspace::cache::ArcTaskOutput>,
        /// T-916: roteamento O(1) por `task_id` — evita O(C²) de broadcast sob
        /// alta concorrência (cada amostra só vai para o waiter daquela task).
        task_waiters: TaskWaiters,
        output_waiters: OutputWaiters,
        pump_handles: [JoinHandle<()>; 3],
        /// Amostras que os pumps publicaram e algum consumidor não alcançou
        /// ler (canal cheio) — `(Tasks, TaskOutput)`; ver [`Self::events_lagged`].
        tasks_lagged: Arc<AtomicU64>,
        outputs_lagged: Arc<AtomicU64>,
        /// Amostras drenadas pelos dois pumps internos de `DdsClientDds`
        /// (`Tasks`, `TaskOutput`), independentemente de o chamador assinar os
        /// canais (T-914-15).
        tasks_pumped: Arc<AtomicU64>,
        outputs_pumped: Arc<AtomicU64>,
    }

    fn client_unregister_task_enabled() -> bool {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| std::env::var("TESE_CLIENT_UNREGISTER_TASK").as_deref() != Ok("0"))
    }

    struct ClientTaskCleanup<'a> {
        dataspace: &'a DataSpace,
        task_waiters: &'a TaskWaiters,
        output_waiters: &'a OutputWaiters,
        task_id: String,
    }

    impl Drop for ClientTaskCleanup<'_> {
        fn drop(&mut self) {
            self.task_waiters.remove(&self.task_id);
            self.output_waiters.remove(&self.task_id);
            if client_unregister_task_enabled() {
                let _ = self.dataspace.unregister_task_sync(&self.task_id);
            }
        }
    }

    struct ClearOnDrop<T>(Arc<DashMap<String, mpsc::Sender<RoutedEvent<T>>>>);

    impl<T> Drop for ClearOnDrop<T> {
        fn drop(&mut self) {
            self.0.clear();
        }
    }

    impl DdsClientDds {
        /// Pico histórico de bytes do cache de `TaskOutput` deste cliente.
        ///
        /// Métrica de memória consumida pelo manifesto de campanha (B5 / residual
        /// de FIX12): o `submit-one` a publica no JSON de saída e o driver a
        /// consolida por campanha.
        pub fn output_bytes_peak(&self) -> u64 {
            self.dataspace.caches().output_bytes_peak()
        }

        /// Cria o cliente com UM participante no domínio.
        pub fn new(config: ClientConfig) -> Result<Self, ClientError> {
            let runtime = tokio::runtime::Handle::try_current()
                .map_err(|_| ClientError::RuntimeUnavailable)?;
            let dataspace = Arc::new(
                DataSpace::new_without_mesh_readers(config.dds_domain, DataSpace::STRENGTH_CLIENT)
                    .map_err(|e| ClientError::DdsError(e.to_string()))?,
            );
            // `broadcast::channel(0)` entra em pânico: mínimo efetivo 1.
            let capacity = config.event_channel_capacity.max(1);
            let (tasks_tx, tasks_rx) = broadcast::channel(capacity);
            let (outputs_tx, outputs_rx) = broadcast::channel(capacity);
            let task_waiters: TaskWaiters = Arc::new(DashMap::new());
            let output_waiters: OutputWaiters = Arc::new(DashMap::new());
            let tasks_lagged = Arc::new(AtomicU64::new(0));
            let outputs_lagged = Arc::new(AtomicU64::new(0));

            let tasks_stream = dataspace.stream_tasks();
            if dataspace.shared_waitset().registration_count() != 1 {
                return Err(ClientError::EventPumpInit(TASKS_TOPIC));
            }
            let outputs_stream = dataspace.stream_task_outputs();
            if dataspace.shared_waitset().registration_count() != 2 {
                return Err(ClientError::EventPumpInit(TASK_OUTPUT_TOPIC));
            }

            let tasks_pumped = Arc::new(AtomicU64::new(0));
            let outputs_pumped = Arc::new(AtomicU64::new(0));
            let tasks_pumped_bg = Arc::clone(&tasks_pumped);
            let outputs_pumped_bg = Arc::clone(&outputs_pumped);
            let tw_bg = Arc::clone(&task_waiters);
            let ow_bg = Arc::clone(&output_waiters);
            let tl_bg = Arc::clone(&tasks_lagged);
            let ol_bg = Arc::clone(&outputs_lagged);

            let tasks_pump = runtime.spawn(async move {
                let _guard = ClearOnDrop(Arc::clone(&tw_bg));
                let mut tasks = Box::pin(tasks_stream);
                while let Some(task) = tasks.next().await {
                    tasks_pumped_bg.fetch_add(1, Ordering::Relaxed);
                    if let Some(entry) = tw_bg.get(&task.task_id) {
                        if let Err(mpsc::error::TrySendError::Full(_)) = entry
                            .value()
                            .try_send(RoutedEvent::Sample(Arc::clone(&task)))
                        {
                            tl_bg.fetch_add(1, Ordering::Relaxed);
                            let _ = entry.value().try_send(RoutedEvent::Lagged);
                        }
                    }
                    // Mantém broadcast compatível para testes/observadores sem custo quando não há assinantes extras.
                    if tasks_tx.receiver_count() > 1 {
                        let _ = tasks_tx.send(task);
                    }
                }
            });

            let outputs_pump = runtime.spawn(async move {
                let _guard = ClearOnDrop(Arc::clone(&ow_bg));
                let mut outputs = Box::pin(outputs_stream);
                while let Some(output) = outputs.next().await {
                    outputs_pumped_bg.fetch_add(1, Ordering::Relaxed);
                    if let Some(entry) = ow_bg.get(&output.task_id) {
                        if let Err(mpsc::error::TrySendError::Full(_)) = entry
                            .value()
                            .try_send(RoutedEvent::Sample(Arc::clone(&output)))
                        {
                            ol_bg.fetch_add(1, Ordering::Relaxed);
                            let _ = entry.value().try_send(RoutedEvent::Lagged);
                        }
                    }
                    if outputs_tx.receiver_count() > 1 {
                        let _ = outputs_tx.send(output);
                    }
                }
            });

            let ds_sweep = Arc::clone(&dataspace);
            let sweeper = runtime.spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(10));
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    interval.tick().await;
                    ds_sweep
                        .caches()
                        .evict_terminal_tasks(Duration::from_secs(30));
                    dds_dataspace::trim_allocator_memory();
                }
            });

            Ok(Self {
                config,
                dataspace,
                tasks_rx,
                outputs_rx,
                task_waiters,
                output_waiters,
                pump_handles: [tasks_pump, outputs_pump, sweeper],
                tasks_lagged,
                outputs_lagged,
                tasks_pumped,
                outputs_pumped,
            })
        }

        /// Amostras drenadas pelos dois pumps internos de `DdsClientDds`
        /// (`Tasks`, `TaskOutput`) desde a criação do cliente (T-914-15).
        pub fn internal_pump_counts(&self) -> (u64, u64) {
            (
                self.tasks_pumped.load(Ordering::Relaxed),
                self.outputs_pumped.load(Ordering::Relaxed),
            )
        }

        /// Amostras que os pumps publicaram mas algum consumidor não alcançou
        /// ler — `(Tasks, TaskOutput)`, somadas desde a criação do cliente.
        ///
        /// P2 do review de 2026-12-18: o `Lagged` já falhava a request afetada
        /// ([`ClientError::EventLagged`]), mas não deixava rastro no cliente —
        /// um processo de longa duração não tinha como saber quantas amostras
        /// a lentidão do próprio consumidor custou.
        pub fn events_lagged(&self) -> (u64, u64) {
            (
                self.tasks_lagged.load(Ordering::Relaxed),
                self.outputs_lagged.load(Ordering::Relaxed),
            )
        }

        pub fn dataspace(&self) -> &DataSpace {
            &self.dataspace
        }

        /// Submete a task e aguarda o resultado completo (DONE/FAILED).
        pub async fn submit(&self, task: Task) -> Result<TaskResult, ClientError> {
            let task_id = task.task_id.clone();
            let start = Instant::now();
            let cap = self.config.event_channel_capacity.max(1);
            let st_cap = cap.min(64);
            let out_cap = if task.stream { cap } else { cap.min(64) };
            let (st_tx, mut status_rx) = mpsc::channel(st_cap);
            let (out_tx, mut outputs_rx) = mpsc::channel(out_cap);
            // Registra waiters ANTES de publicar no DDS (evita perder resposta rápida).
            self.task_waiters.insert(task_id.clone(), st_tx);
            self.output_waiters.insert(task_id.clone(), out_tx);
            let _whc_cleanup = ClientTaskCleanup {
                dataspace: &self.dataspace,
                task_waiters: &self.task_waiters,
                output_waiters: &self.output_waiters,
                task_id: task_id.clone(),
            };
            self.dataspace
                .write_task(task)
                .await
                .map_err(|e| ClientError::DdsError(e.to_string()))?;

            let timeout = Duration::from_millis(self.config.timeout_ms);
            let sleep = tokio::time::sleep(timeout);
            tokio::pin!(sleep);

            let mut chunks: Vec<TaskOutput> = Vec::new();
            let mut first_chunk_ms: Option<u64> = None;
            let mut done_retry_count: Option<u32> = None;
            loop {
                tokio::select! {
                    out = outputs_rx.recv() => {
                        match out {
                            Some(RoutedEvent::Sample(o)) => {
                                if first_chunk_ms.is_none() {
                                    first_chunk_ms = Some(start.elapsed().as_millis() as u64);
                                }
                                let is_final = o.is_final;
                                let seq_num = o.seq_num;
                                chunks.push((*o).clone());
                                if is_final {
                                    if let Some(retry_count) = done_retry_count {
                                        if dds_contract::attempt::belongs_to_attempt(
                                            seq_num,
                                            dds_contract::attempt::seq_base(retry_count),
                                        ) {
                                            if let Some(outcome) = finish_attempt(
                                                &task_id,
                                                &chunks,
                                                retry_count,
                                                start,
                                                first_chunk_ms,
                                            ) {
                                                return outcome;
                                            }
                                        }
                                    }
                                }
                            }
                            Some(RoutedEvent::Lagged) => {
                                return Err(ClientError::EventLagged {
                                    topic: TASK_OUTPUT_TOPIC,
                                    skipped: 1,
                                });
                            }
                            None => {
                                return Err(ClientError::EventChannelClosed(TASK_OUTPUT_TOPIC));
                            }
                        }
                    }
                    st = status_rx.recv() => {
                        match st {
                            Some(RoutedEvent::Sample(t)) => {
                                if t.status == 3 {
                                    done_retry_count = Some(t.retry_count);
                                    if let Some(outcome) = finish_attempt(
                                        &task_id,
                                        &chunks,
                                        t.retry_count,
                                        start,
                                        first_chunk_ms,
                                    ) {
                                        return outcome;
                                    }
                                } else if t.status == 4 {
                                    return Err(ClientError::TaskFailed(t.finish_reason.clone()));
                                }
                            }
                            Some(RoutedEvent::Lagged) => {
                                return Err(ClientError::EventLagged {
                                    topic: TASKS_TOPIC,
                                    skipped: 1,
                                });
                            }
                            None => {
                                return Err(ClientError::EventChannelClosed(TASKS_TOPIC));
                            }
                        }
                    }
                    _ = &mut sleep => {
                        return Err(ClientError::Timeout(task_id));
                    }
                }
            }
        }

        /// Submete e emite chunks até observar `is_final` e o estado `DONE`.
        pub fn submit_stream(
            &self,
            task: Task,
        ) -> Pin<Box<dyn Stream<Item = Result<TaskOutput, ClientError>> + Send + '_>> {
            let task_id = task.task_id.clone();
            let cap = self.config.event_channel_capacity.max(1);
            let (st_tx, mut status) = mpsc::channel(cap);
            let (out_tx, mut outputs) = mpsc::channel(cap);
            self.task_waiters.insert(task_id.clone(), st_tx);
            self.output_waiters.insert(task_id.clone(), out_tx);
            Box::pin(stream! {
                let _whc_cleanup = ClientTaskCleanup {
                    dataspace: &self.dataspace,
                    task_waiters: &self.task_waiters,
                    output_waiters: &self.output_waiters,
                    task_id: task_id.clone(),
                };
                if let Err(e) = self.dataspace.write_task(task).await {
                    yield Err(ClientError::DdsError(e.to_string()));
                    return;
                }

                let timeout = Duration::from_millis(self.config.timeout_ms);
                let sleep = tokio::time::sleep(timeout);
                tokio::pin!(sleep);
                let mut done_retry_count: Option<u32> = None;
                let mut current_attempt: u32 = 0;
                let mut final_chunk_received = false;
                let mut seq_nums: Vec<u32> = Vec::new();

                loop {
                    tokio::select! {
                        out = outputs.recv() => {
                            match out {
                                Some(RoutedEvent::Sample(o)) => {
                                    let attempt =
                                        o.seq_num / dds_contract::attempt::ATTEMPT_SEQ_STRIDE;
                                    if attempt > current_attempt {
                                        current_attempt = attempt;
                                        final_chunk_received = false;
                                        seq_nums.clear();
                                    }
                                    if attempt != current_attempt {
                                        continue;
                                    }
                                    let is_final = o.is_final;
                                    seq_nums.push(o.seq_num);
                                    yield Ok((*o).clone());
                                    if is_final {
                                        final_chunk_received = true;
                                    }
                                    if final_chunk_received {
                                        if let Some(retry_count) = done_retry_count {
                                            if current_attempt == retry_count {
                                                let base =
                                                    dds_contract::attempt::seq_base(retry_count);
                                                if let Some((expected, got)) =
                                                    seq_gap_from(base, seq_nums.iter().copied())
                                                {
                                                    yield Err(ClientError::IncompleteStream {
                                                        task_id: task_id.clone(),
                                                        expected,
                                                        got,
                                                    });
                                                }
                                                return;
                                            }
                                        }
                                    }
                                }
                                Some(RoutedEvent::Lagged) => {
                                    yield Err(ClientError::EventLagged {
                                        topic: TASK_OUTPUT_TOPIC,
                                        skipped: 1,
                                    });
                                    return;
                                }
                                None => {
                                    yield Err(ClientError::EventChannelClosed(TASK_OUTPUT_TOPIC));
                                    return;
                                }
                            }
                        }
                        st = status.recv() => {
                            match st {
                                Some(RoutedEvent::Sample(t)) => {
                                    if t.status == 3 {
                                        done_retry_count = Some(t.retry_count);
                                        if final_chunk_received && current_attempt == t.retry_count
                                        {
                                            let base =
                                                dds_contract::attempt::seq_base(t.retry_count);
                                            if let Some((expected, got)) =
                                                seq_gap_from(base, seq_nums.iter().copied())
                                            {
                                                yield Err(ClientError::IncompleteStream {
                                                    task_id: task_id.clone(),
                                                    expected,
                                                    got,
                                                });
                                            }
                                            return;
                                        }
                                    } else if t.status == 4 {
                                        yield Err(ClientError::TaskFailed(t.finish_reason.clone()));
                                        return;
                                    }
                                }
                                Some(RoutedEvent::Lagged) => {
                                    yield Err(ClientError::EventLagged {
                                        topic: TASKS_TOPIC,
                                        skipped: 1,
                                    });
                                    return;
                                }
                                None => {
                                    yield Err(ClientError::EventChannelClosed(TASKS_TOPIC));
                                    return;
                                }
                            }
                        }
                        _ = &mut sleep => {
                            yield Err(ClientError::Timeout(task_id));
                            return;
                        }
                    }
                }
            })
        }
    }

    impl Drop for DdsClientDds {
        fn drop(&mut self) {
            for handle in &self.pump_handles {
                handle.abort();
            }
        }
    }

    #[cfg(test)]
    impl DdsClientDds {
        /// Erro de canal, contando as amostras perdidas no tópico. Canal
        /// fechado (pump abortado) não é perda de amostras.
        fn channel_error(
            &self,
            topic: &'static str,
            error: broadcast::error::RecvError,
        ) -> ClientError {
            match error {
                broadcast::error::RecvError::Lagged(skipped) => {
                    let counter = if topic == TASKS_TOPIC {
                        &self.tasks_lagged
                    } else {
                        &self.outputs_lagged
                    };
                    counter.fetch_add(skipped, Ordering::Relaxed);
                    tracing::warn!(
                        topic,
                        skipped,
                        "canal de eventos do cliente cheio; a request falhou (EventLagged)"
                    );
                    ClientError::EventLagged { topic, skipped }
                }
                broadcast::error::RecvError::Closed => ClientError::EventChannelClosed(topic),
            }
        }
    }

    /// Monta o resultado da **tentativa terminal** (`retry_count` do Task DONE)
    /// ou devolve `None` se o chunk `is_final` dela ainda não chegou.
    ///
    /// Chunks de tentativas anteriores (agente morto, reatribuído pelo reaper)
    /// são descartados: a identidade de tentativa (W1) faz cada tentativa
    /// publicar a partir de `seq_base(retry_count)`, e validar com base 0
    /// rejeitaria todo failover com `IncompleteStream` falso.
    fn finish_attempt(
        task_id: &str,
        chunks: &[TaskOutput],
        retry_count: u32,
        start: Instant,
        first_chunk_ms: Option<u64>,
    ) -> Option<Result<TaskResult, ClientError>> {
        let base = dds_contract::attempt::seq_base(retry_count);
        let mut attempt: Vec<&TaskOutput> = chunks
            .iter()
            .filter(|c| dds_contract::attempt::belongs_to_attempt(c.seq_num, base))
            .collect();
        if !attempt.iter().any(|c| c.is_final) {
            return None;
        }
        attempt.sort_by_key(|c| c.seq_num);
        // T-820-11: gap-check ANTES de reportar sucesso — chunk intermediário
        // perdido produzia conteúdo truncado com `success: true` (corrupção
        // silenciosa). A contiguidade é exigida a partir da base da tentativa.
        if let Some((expected, got)) = seq_gap_from(base, attempt.iter().map(|c| c.seq_num)) {
            return Some(Err(ClientError::IncompleteStream {
                task_id: task_id.to_string(),
                expected,
                got,
            }));
        }
        let total_len: usize = attempt.iter().map(|c| c.content.len()).sum();
        let mut content = String::with_capacity(total_len);
        for c in &attempt {
            content.push_str(&c.content);
        }
        let tokens_completion = attempt.last().map(|c| c.token_count).unwrap_or(0);
        Some(Ok(TaskResult {
            task_id: task_id.to_string(),
            content,
            success: true,
            latency_ms: start.elapsed().as_millis() as u64,
            ttfc_ms: first_chunk_ms.unwrap_or(0),
            tokens_prompt: 0,
            tokens_completion,
        }))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[tokio::test]
        async fn aborted_pump_closes_its_event_channel() {
            let client = DdsClientDds::new(ClientConfig {
                client_id: "pump-health".into(),
                dds_domain: 111,
                timeout_ms: 1_000,
                event_channel_capacity: crate::DEFAULT_EVENT_CHANNEL_CAPACITY,
            })
            .unwrap();
            let mut receiver = client.tasks_rx.resubscribe();

            client.pump_handles[0].abort();
            tokio::task::yield_now().await;

            assert!(matches!(
                receiver.recv().await,
                Err(broadcast::error::RecvError::Closed)
            ));
        }

        fn out(seq: u32, content: &str, is_final: bool) -> TaskOutput {
            TaskOutput {
                task_id: "t1".into(),
                seq_num: seq,
                content: content.into(),
                is_final,
                finish_reason: 0,
                agent_id: "a1".into(),
                token_count: 1,
                emitted_at_ns: 0,
            }
        }

        /// P2 (review de 2026-12-18): o `Lagged` falha a request E deixa
        /// rastro, por tópico; canal fechado não conta como perda.
        #[tokio::test]
        async fn lagged_conta_as_amostras_perdidas_por_topico() {
            let client = DdsClientDds::new(ClientConfig {
                client_id: "lagged".into(),
                dds_domain: 111,
                timeout_ms: 1_000,
                // Capacidade 1 chega a lakear com qualquer rajada — o que
                // vale aqui é a contabilidade, exercitada direto abaixo.
                event_channel_capacity: 1,
            })
            .unwrap();
            assert_eq!(client.events_lagged(), (0, 0));

            let e1 = client.channel_error(TASKS_TOPIC, broadcast::error::RecvError::Lagged(7));
            assert!(matches!(e1, ClientError::EventLagged { skipped: 7, .. }));
            let e2 =
                client.channel_error(TASK_OUTPUT_TOPIC, broadcast::error::RecvError::Lagged(5));
            assert!(matches!(e2, ClientError::EventLagged { skipped: 5, .. }));
            assert_eq!(client.events_lagged(), (7, 5));

            let e3 = client.channel_error(TASKS_TOPIC, broadcast::error::RecvError::Closed);
            assert!(matches!(e3, ClientError::EventChannelClosed(_)));
            assert_eq!(client.events_lagged(), (7, 5));
        }

        /// P0-1 (review de 2026-12-18): a validação usa a base da tentativa
        /// terminal e ignora os chunks das tentativas superadas — um `is_final`
        /// da tentativa que morreu não pode encerrar a resposta.
        #[test]
        fn finish_attempt_ignora_tentativas_superadas() {
            let base0 = dds_contract::attempt::seq_base(0);
            let base1 = dds_contract::attempt::seq_base(1);
            let chunks = vec![
                out(base0, "morto", true),
                out(base1, "a", false),
                out(base1 + 1, "b", true),
            ];
            let outcome = finish_attempt("t1", &chunks, 1, Instant::now(), Some(0))
                .expect("tentativa terminal completa");
            match outcome {
                Ok(result) => {
                    assert!(result.success);
                    assert_eq!(result.content, "ab");
                }
                Err(e) => panic!("esperava Ok, veio {e:?}"),
            }
        }

        #[test]
        fn finish_attempt_nao_fecha_com_final_de_tentativa_superada() {
            let base0 = dds_contract::attempt::seq_base(0);
            let base1 = dds_contract::attempt::seq_base(1);
            let chunks = vec![out(base0, "morto", true), out(base1, "a", false)];
            assert!(
                finish_attempt("t1", &chunks, 1, Instant::now(), Some(0)).is_none(),
                "o is_final da tentativa superada não pode encerrar"
            );
        }

        #[test]
        fn finish_attempt_detecta_buraco_na_tentativa_terminal() {
            let base1 = dds_contract::attempt::seq_base(1);
            let chunks = vec![out(base1, "a", false), out(base1 + 2, "c", true)];
            let outcome = finish_attempt("t1", &chunks, 1, Instant::now(), Some(0))
                .expect("há chunk final da tentativa terminal");
            match outcome {
                Err(ClientError::IncompleteStream { expected, got, .. }) => {
                    assert_eq!(expected, base1 + 1);
                    assert_eq!(got, base1 + 2);
                }
                Err(e) => panic!("esperava IncompleteStream, veio {e:?}"),
                Ok(_) => panic!("esperava IncompleteStream, veio Ok"),
            }
        }
    }
}
