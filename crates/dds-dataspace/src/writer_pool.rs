//! Pool de writers MPMC com backpressure (T-305, REQ-305).
//!
//! Substitui a thread única de escrita do Python (`_write_queue`, maxsize 10k,
//! 1 `dds-write-loop`): K workers drenam um canal `crossbeam` bounded e escrevem
//! no DDS em paralelo real (sem GIL). `DataWriter` do CycloneDDS é thread-safe
//! para `write` concorrente no mesmo writer.
//!
//! **Política de backpressure (documentada):** canal bounded; quando cheio,
//! `submit` falha rápido com `WriteFailed("backpressure: fila cheia")` — o
//! chamador decide (retry com backoff / coalescer / dropar). Nunca bloqueia o
//! hot path de quem produz (ex.: stream de inferência do agente).
//!
//! **Falhas de escrita (P1-10, review de 2026-12-18):** cada task leva um
//! [`OutputWriteState`] em todos os seus chunks. O worker (1) retenta o erro
//! transiente de `dds_write` (`Timeout`/`OutOfResources`, até
//! [`MAX_WRITE_ATTEMPTS`]), (2) registra a primeira falha definitiva no estado
//! da task — antes um chunk do meio que falhava era só log do pool e a task
//! ia DONE com buraco no stream — e (3) NÃO escreve o chunk final cujo ack o
//! produtor já abandonou — antes o final saía depois do FAILED publicado por
//! timeout do ack (terminal fantasma). Quem decide o terminal é o produtor,
//! com [`OutputWriteState::first_error`] e [`OutputWriteState::wait_drained`].

use crate::api::DataSpaceError;
use crossbeam_channel::{Receiver, Sender, TrySendError};
use cyclonedds::{DataWriter, DdsError, DdsResult, DdsString, WriteLoan};
use dds_contract::generated::dds_llm_orchestrator::{AgentState, Task, TaskOutput};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::oneshot;

/// Tentativas de um mesmo `dds_write` com erro transiente.
const MAX_WRITE_ATTEMPTS: u32 = 5;
const RETRY_INITIAL: Duration = Duration::from_millis(1);
const RETRY_MAX: Duration = Duration::from_millis(16);

/// Estado de escrita dos chunks de UMA task, compartilhado entre o produtor
/// (agente) e os workers do pool.
#[derive(Debug)]
pub struct OutputWriteState {
    first_error: OnceLock<String>,
    /// Chunks enfileirados que os workers ainda não finalizaram (sucesso,
    /// falha definitiva ou pulo). Sobe antes do enqueue e desce no worker.
    pending: AtomicUsize,
    /// Acorda [`Self::wait_drained`] quando `pending` chega a zero.
    drained: tokio::sync::Notify,
}

/// Handle do estado de escrita de uma task.
pub type OutputWrite = Arc<OutputWriteState>;

impl Default for OutputWriteState {
    fn default() -> Self {
        Self {
            first_error: OnceLock::new(),
            pending: AtomicUsize::new(0),
            drained: tokio::sync::Notify::const_new(),
        }
    }
}

impl OutputWriteState {
    /// Estado novo de uma task (um por tentativa de execução).
    pub fn new() -> OutputWrite {
        Arc::new(Self::default())
    }

    /// Primeira falha definitiva de escrita desta task, se houver.
    pub fn first_error(&self) -> Option<&str> {
        self.first_error.get().map(String::as_str)
    }

    /// Chunks desta task que os workers ainda não finalizaram.
    pub fn pending(&self) -> usize {
        self.pending.load(Ordering::Acquire)
    }

    /// Espera os workers finalizarem todos os chunks desta task. `Err` devolve
    /// quantos seguiam pendentes ao esgotar o prazo. Ao devolver `Ok`, tudo o
    /// que os workers registraram (inclusive [`Self::first_error`]) já está
    /// visível para o chamador.
    pub async fn wait_drained(&self, timeout: Duration) -> Result<(), usize> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            // Habilita a notificação ANTES de reler `pending`: o
            // `notify_waiters` de um worker que zerou a contagem no meio
            // deste caminho não se perde.
            let notified = self.drained.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let pending = self.pending();
            if pending == 0 {
                return Ok(());
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return Err(self.pending());
            }
        }
    }

    fn record_error(&self, err: &DataSpaceError) {
        // Só a primeira falha decide o terminal; as demais já estão no log.
        let _ = self.first_error.set(err.to_string());
    }

    /// Chamado pelo worker ao finalizar um chunk desta task.
    fn finished_one(&self) {
        if self.pending.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.drained.notify_waiters();
        }
    }
}

/// Pedido de escrita genérico.
pub enum WriteRequest {
    Task(Task),
    Agent(AgentState),
    /// Chunk não final de um stream. Leva o estado da task: uma falha fica
    /// registrada para o produtor decidir o terminal (P1-10).
    Output(OutputWrite, TaskOutput),
    /// Chunk final de um stream: o worker responde o resultado REAL do
    /// `dds_write` pelo canal (RUST-PROTO-005 — o agente só publica DONE
    /// depois desse ack; falha/timeout vira FAILED com causa observável).
    /// O `write_fn` não envia o ack; ele recebe o pedido por referência.
    OutputAck(
        OutputWrite,
        TaskOutput,
        oneshot::Sender<Result<(), DataSpaceError>>,
    ),
}

impl WriteRequest {
    fn output_state(&self) -> Option<&OutputWrite> {
        match self {
            Self::Output(state, _) | Self::OutputAck(state, _, _) => Some(state),
            _ => None,
        }
    }

    fn is_final(&self) -> bool {
        matches!(self, Self::OutputAck(..))
    }
}

/// O que o worker fez com um pedido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteOutcome {
    /// `dds_write` devolveu OK (na primeira tentativa ou depois de um retry).
    Written,
    /// Final cujo ack o produtor já abandonou: nada foi escrito.
    Skipped,
}

/// Closure de escrita: recebe o pedido por referência e devolve o resultado
/// REAL do `dds_write` para que o pool conte `completed`/`failed` corretamente
/// (T-820-06 — antes o `completed` incrementava mesmo com write falho e a
/// falha era só log). [`DataSpaceError::Timeout`] é tratado como transiente
/// (o worker retenta); as demais variantes são definitivas.
pub type WriteFn = Arc<dyn Fn(&WriteRequest) -> Result<(), DataSpaceError> + Send + Sync>;

/// Snapshot dos contadores do pool. Só é estável depois de
/// [`WriterPool::drain_and_shutdown`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WriterPoolStats {
    pub submitted: u64,
    /// Writes com `dds_write` bem-sucedido (T-820-06).
    pub completed: u64,
    /// Enqueue rejeitado + `dds_write` que falhou definitivamente.
    pub failed: u64,
    /// Novas tentativas de `dds_write` por erro transiente.
    pub output_write_retries: u64,
    /// Chunks de `TaskOutput` cuja escrita falhou definitivamente.
    pub output_chunks_failed: u64,
    /// Finais pulados porque o produtor já tinha abandonado o ack.
    pub output_ghost_final: u64,
    /// Vezes que o produtor esgorou o prazo do ack (ver [`WriterPool::note_ack_timeout`]).
    pub output_ack_timeouts: u64,
}

#[derive(Debug, Default)]
struct Counters {
    submitted: AtomicU64,
    completed: AtomicU64,
    failed: AtomicU64,
    output_write_retries: AtomicU64,
    output_chunks_failed: AtomicU64,
    output_ghost_final: AtomicU64,
    output_ack_timeouts: AtomicU64,
}

impl Counters {
    fn snapshot(&self) -> WriterPoolStats {
        let load = |c: &AtomicU64| c.load(Ordering::Relaxed);
        WriterPoolStats {
            submitted: load(&self.submitted),
            completed: load(&self.completed),
            failed: load(&self.failed),
            output_write_retries: load(&self.output_write_retries),
            output_chunks_failed: load(&self.output_chunks_failed),
            output_ghost_final: load(&self.output_ghost_final),
            output_ack_timeouts: load(&self.output_ack_timeouts),
        }
    }
}

/// Pool de workers de escrita.
pub struct WriterPool {
    tx: Option<Sender<WriteRequest>>,
    workers: Vec<std::thread::JoinHandle<()>>,
    counters: Arc<Counters>,
}

impl Drop for WriterPool {
    fn drop(&mut self) {
        // `drain_and_shutdown` consome o pool (workers já encerrados). Chegar
        // aqui com workers vivos é descarte SEM drain: o `tx` cai logo em
        // seguida, o canal fecha e os workers ainda escrevem o que ficou na
        // fila — mas já ninguém espera pelos acks. Fica registrado (P2 do
        // review de 2026-12-18).
        let queued = self.tx.as_ref().map_or(0, Sender::len);
        if !self.workers.is_empty() && queued > 0 {
            tracing::warn!(
                queued,
                "writer_pool: descartado sem drain_and_shutdown — pedidos na fila serão escritos depois do descarte"
            );
        }
    }
}

impl WriterPool {
    /// Cria o pool com `n_workers` drenando um canal bounded de `capacity`.
    /// `write_fn` recebe o pedido, escreve no DDS e devolve o resultado.
    /// Falível: spawn de thread pode falhar (exaustão de recursos) — `Err`
    /// em vez de panic na inicialização.
    pub fn new(
        n_workers: usize,
        capacity: usize,
        write_fn: WriteFn,
    ) -> Result<Self, DataSpaceError> {
        let (tx, rx) = crossbeam_channel::bounded(capacity);
        let counters = Arc::new(Counters::default());

        let mut workers = Vec::with_capacity(n_workers);
        for i in 0..n_workers {
            let rx: Receiver<WriteRequest> = rx.clone();
            let write_fn = Arc::clone(&write_fn);
            let counters = Arc::clone(&counters);
            workers.push(
                std::thread::Builder::new()
                    .name(format!("dds-writer-{i}"))
                    .spawn(move || {
                        while let Ok(req) = rx.recv() {
                            let result = execute(&write_fn, &req, &counters);
                            // T-820-06: `completed` só conta `dds_write`
                            // bem-sucedido; falha de write conta em `failed`
                            // (além das falhas de enqueue já contadas em
                            // `submit`).
                            match &result {
                                Ok(WriteOutcome::Written) => {
                                    counters.completed.fetch_add(1, Ordering::Relaxed);
                                }
                                Ok(WriteOutcome::Skipped) => {}
                                Err(e) => {
                                    tracing::error!(
                                        error = %e,
                                        final_chunk = req.is_final(),
                                        "writer_pool: write falhou (dds_write)"
                                    );
                                    counters.failed.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                            if let Some(state) = req.output_state() {
                                state.finished_one();
                            }
                            if let WriteRequest::OutputAck(_, _, ack) = req {
                                let _ = ack.send(result.map(|_| ()));
                            }
                        }
                        // canal fechado + drenado → sai
                    })
                    .map_err(|e| {
                        DataSpaceError::WriteFailed(format!("spawn dds-writer-{i}: {e}"))
                    })?,
            );
        }

        Ok(Self {
            tx: Some(tx),
            workers,
            counters,
        })
    }

    /// Enfileira uma escrita. Falha rápido se a fila estiver cheia (backpressure).
    pub fn submit(&self, req: WriteRequest) -> Result<(), DataSpaceError> {
        self.counters.submitted.fetch_add(1, Ordering::Relaxed);
        // A contagem de pendentes sobe ANTES do enqueue: o worker pode pegar
        // o pedido na hora e o `finished_one` dele não pode achar zero.
        if let Some(state) = req.output_state() {
            state.pending.fetch_add(1, Ordering::Relaxed);
        }
        match self
            .tx
            .as_ref()
            .expect("tx do pool vive até drain_and_shutdown")
            .try_send(req)
        {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(req)) => self.reject(req, "backpressure: fila de escrita cheia"),
            Err(TrySendError::Disconnected(req)) => self.reject(req, "writer pool encerrado"),
        }
    }

    fn reject(&self, req: WriteRequest, msg: &str) -> Result<(), DataSpaceError> {
        if let Some(state) = req.output_state() {
            state.record_error(&DataSpaceError::WriteFailed(msg.into()));
            state.finished_one();
        }
        self.counters.failed.fetch_add(1, Ordering::Relaxed);
        Err(DataSpaceError::WriteFailed(msg.into()))
    }

    /// Enfileira um chunk NÃO final de `TaskOutput` (o caminho de maior
    /// volume: um por chunk de streaming).
    pub fn submit_output(
        &self,
        state: &OutputWrite,
        output: TaskOutput,
    ) -> Result<(), DataSpaceError> {
        self.submit(WriteRequest::Output(Arc::clone(state), output))
    }

    /// Enfileira o write FINAL de um stream e devolve o canal de confirmação
    /// (RUST-PROTO-005). O ack carrega o resultado real do `dds_write` feito
    /// pelo worker — enqueue com sucesso NÃO conta como entrega.
    ///
    /// Se o produtor abandonar o receiver antes de o worker chegar a este
    /// pedido (ex.: prazo do ack esgotado), o worker NÃO escreve (P1-10):
    /// evita o final fantasma depois de a task já ter ido a FAILED.
    ///
    /// Shutdown: `drain_and_shutdown` drena o canal antes de encerrar os
    /// workers, então todo ack enfileirado é respondido; se o pool for
    /// dropado sem drain, os workers ainda drenam a fila em segundo plano.
    pub fn submit_final_with_ack(
        &self,
        state: &OutputWrite,
        output: TaskOutput,
    ) -> Result<oneshot::Receiver<Result<(), DataSpaceError>>, DataSpaceError> {
        let (tx, rx) = oneshot::channel();
        self.submit(WriteRequest::OutputAck(Arc::clone(state), output, tx))?;
        Ok(rx)
    }

    /// Registra que o produtor esgorou o prazo de um ack (P1-10).
    pub fn note_ack_timeout(&self) {
        self.counters
            .output_ack_timeouts
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn submitted(&self) -> u64 {
        self.counters.submitted.load(Ordering::Relaxed)
    }
    /// Escritas concluídas com `dds_write` bem-sucedido (T-820-06: antes
    /// contava também as falhas de write — métrica enganosa).
    pub fn completed(&self) -> u64 {
        self.counters.completed.load(Ordering::Relaxed)
    }
    /// Falhas: enqueue rejeitado (backpressure/pool encerrado) + `dds_write`
    /// que retornou erro (T-820-06).
    pub fn failed(&self) -> u64 {
        self.counters.failed.load(Ordering::Relaxed)
    }
    /// Snapshot de todos os contadores (ver a nota de estabilidade em
    /// [`WriterPoolStats`]).
    pub fn stats(&self) -> WriterPoolStats {
        self.counters.snapshot()
    }

    /// Fecha o canal e espera os workers drenarem, devolvendo as estatísticas
    /// finais `(submitted, completed, failed)` — só são estáveis após o join
    /// dos workers (T-820-06: ler antes do drain é corrida).
    pub fn drain_and_shutdown(mut self) -> (u64, u64, u64) {
        // Fecha o canal: os workers drenam o que ficou na fila e saem.
        self.tx.take();
        for (i, w) in self.workers.drain(..).enumerate() {
            if let Err(e) = w.join() {
                tracing::error!(worker = i, error = ?e, "writer_pool: worker panou");
            }
        }
        let s = self.counters.snapshot();
        (s.submitted, s.completed, s.failed)
    }
}

/// Erro de `dds_write` que merece nova tentativa: `Timeout` quando o histórico
/// do writer está cheio no momento (leitor atrasado) e `OutOfResources` quando
/// falta recurso temporário — os dois somem sozinhos. `make_write_fn` mapeia
/// esses casos em [`DataSpaceError::Timeout`].
fn is_transient(err: &DataSpaceError) -> bool {
    matches!(err, DataSpaceError::Timeout(_))
}

/// Pulo do final cujo ack foi abandonado (P1-10). `WRITER_POOL_SKIP_CLOSED_ACK=0`
/// desliga — é o A/B do experimento de backpressure do review de 2026-12-18.
fn skip_closed_ack() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("WRITER_POOL_SKIP_CLOSED_ACK").as_deref() != Ok("0"))
}

/// Executa um pedido no worker: pula o final cujo ack foi abandonado, retenta
/// o erro transiente e registra a falha definitiva no estado da task.
/// Função livre (sem thread) — testável com `write_fn` injetado.
fn execute(
    write_fn: &WriteFn,
    req: &WriteRequest,
    counters: &Counters,
) -> Result<WriteOutcome, DataSpaceError> {
    if let WriteRequest::OutputAck(_, o, ack) = req {
        if ack.is_closed() && !skip_closed_ack() {
            tracing::warn!(
                task_id = %o.task_id,
                "writer_pool: ack do write final abandonado, mas o pulo está desligado — chunk final escrito mesmo assim"
            );
        }
        if ack.is_closed() && skip_closed_ack() {
            // P1-10: o produtor já desistiu deste ack (prazo esgotado e FAILED
            // publicado). Escrever agora seria um terminal fantasma: o
            // cliente veria sucesso numa task FAILED.
            counters.output_ghost_final.fetch_add(1, Ordering::Relaxed);
            tracing::warn!(
                task_id = %o.task_id,
                "writer_pool: ack do write final abandonado — chunk final NÃO escrito"
            );
            return Ok(WriteOutcome::Skipped);
        }
    }

    let mut attempt = 1u32;
    let mut backoff = RETRY_INITIAL;
    let result = loop {
        match write_fn(req) {
            Ok(()) => break Ok(()),
            Err(e) if is_transient(&e) && attempt < MAX_WRITE_ATTEMPTS => {
                counters
                    .output_write_retries
                    .fetch_add(1, Ordering::Relaxed);
                tracing::debug!(
                    attempt,
                    max_attempts = MAX_WRITE_ATTEMPTS,
                    error = %e,
                    "writer_pool: erro transiente no dds_write; nova tentativa"
                );
                std::thread::sleep(backoff);
                backoff = (backoff * 2).min(RETRY_MAX);
                attempt += 1;
            }
            Err(e) => break Err(e),
        }
    };
    if let Err(e) = &result {
        if let Some(state) = req.output_state() {
            state.record_error(e);
            counters
                .output_chunks_failed
                .fetch_add(1, Ordering::Relaxed);
        }
    }
    result.map(|()| WriteOutcome::Written)
}

/// `DdsError` → `DataSpaceError` sem perder a classe: `Timeout` e
/// `OutOfResources` são transientes (o worker retenta) e vão em
/// [`DataSpaceError::Timeout`]; o resto é falha definitiva de escrita.
fn map_dds_error(e: DdsError) -> DataSpaceError {
    match e {
        DdsError::Timeout | DdsError::OutOfResources => DataSpaceError::Timeout(e.to_string()),
        other => DataSpaceError::WriteFailed(other.to_string()),
    }
}

/// Constrói a closure de escrita sobre os DataWriters do DataSpace
/// (DataWriter é handle copiável/thread-safe para write concorrente).
///
/// `tasks_writers` é um POOL (não um único writer): ver
/// `crate::select_task_writer_slot`/`crate::build_tasks_writer_pool` — o
/// mesmo mecanismo de força variada por slot usado no caminho de claim
/// principal (`DataSpace::write_task`), para que `WriteRequest::Task` nunca
/// reintroduza o desbalanceamento de carga entre agentes corrigido nesta
/// sessão, caso algum dia passe a ter um chamador em produção.
///
/// Falível (T-820-06): `tasks_writers` vazio era panic por indexação
/// (`tasks_writers[idx]`) no primeiro `WriteRequest::Task` — agora devolve
/// `Err` na construção. Os logs de falha de write continuam aqui (contexto do
/// request); o resultado é devolvido para o pool contabilizar `failed`.
pub fn make_write_fn(
    tasks_writers: Vec<DataWriter<Task>>,
    agents_writer: DataWriter<AgentState>,
    outputs_writer: DataWriter<TaskOutput>,
) -> Result<WriteFn, DataSpaceError> {
    // P1-12 (review 2026-12-18): o pool de writers de `Tasks` passou a ser
    // OPCIONAL — `WriteRequest::Task` não tem chamador em produção e os 64
    // writers por processo agente pesavam em SEDP/RHC sem uso. Sem pool, a
    // variante `Task` vira erro tipado no write, em vez de erro na construção.
    let has_tasks = !tasks_writers.is_empty();
    Ok(Arc::new(move |req: &WriteRequest| {
        // Match único: cada variante é tratada no próprio braço, sem
        // pré-checagem + `unreachable!`.
        match req {
            // Zero-copy: TaskOutput é o tópico de maior volume de samples (um
            // por chunk de streaming de inferência) — T-616. Ver
            // `write_output_loan` para o porquê do loan em vez de `.write()`.
            // O ack do final é enviado pelo worker do pool, não aqui.
            WriteRequest::Output(_, o) | WriteRequest::OutputAck(_, o, _) => {
                write_output_loan(&outputs_writer, o).map_err(map_dds_error)
            }
            WriteRequest::Task(t) => {
                if !has_tasks {
                    return Err(DataSpaceError::WriteFailed(
                        "writer_pool: pool sem writers de Tasks (use new_writer_pool_with_tasks)"
                            .into(),
                    ));
                }
                let idx = crate::select_task_writer_slot(&t.task_id, tasks_writers.len());
                tasks_writers[idx].write(t).map_err(|e| {
                    tracing::error!(error = %e, "writer_pool: falha ao escrever no DDS");
                    map_dds_error(e)
                })
            }
            WriteRequest::Agent(a) => agents_writer.write(a).map_err(|e| {
                tracing::error!(error = %e, "writer_pool: falha ao escrever no DDS");
                map_dds_error(e)
            }),
        }
    }))
}

/// Escreve um `TaskOutput` via loan zero-copy em vez de `.write()` (que
/// serializa para uma representação intermediária via `WriteArena` a cada
/// chamada). `TaskOutput` é o tópico de maior volume por sessão de inferência
/// (um sample por chunk de streaming) — o alvo certo para essa otimização.
///
/// Usa `DataWriter::request_loan`/`WriteLoan`, corrigido nesta sessão na
/// crate `cyclonedds` (ver `DdsType::Native` e o histórico no doc comment de
/// `request_loan` em `third_party/cyclonedds-rust/.../writer.rs`): antes da
/// correção, o loan zerava/interpretava o buffer como o tipo Rust ergonômico
/// (`TaskOutput`, com `String`), quando CycloneDDS na verdade aloca
/// `size_of::<TaskOutput::Native>()` bytes (menor, com `DdsString` de 8
/// bytes) — um estouro de buffer real, não só um risco teórico. Populamos os
/// 3 campos `String` como `DdsString` no tipo nativo; os demais campos são
/// primitivos e são copiados diretamente.
/// `pub` (não só de uso interno do `WriterPool`) para permitir o microbenchmark
/// `criterion` em `benches/write_loan.rs` (Fase R3) comparar diretamente contra
/// `DataWriter::write`.
///
/// Piso de cópias por chunk (P1-8 do review de 2026-12-18): o IDL tem três
/// `string` e `DdsString` não tem variante emprestada (`new` chama
/// `dds_string_dup`), então cada chunk custa 1 `Vec` (o `Loan`) + 2 `String`
/// (`task_id`, `agent_id` do `TaskOutput`) + 3 alocações do C. Só daria para
/// baixar disso recebendo o `TaskOutput` por valor e movendo as três
/// `String` para o loan — depende de a lib expor a construção de `DdsString`
/// a partir de um ponteiro próprio, e o C liberar os três ponteiros em todos
/// os caminhos.
pub fn write_output_loan(writer: &DataWriter<TaskOutput>, o: &TaskOutput) -> DdsResult<()> {
    let mut loan = writer.request_loan()?;
    // SAFETY (`WriteLoan::get_mut` exige preservar os invariantes de `Native`):
    // (1) o buffer foi alocado e zerado pelo CycloneDDS com exatamente
    // `size_of::<Native>()` bytes, e o estado zerado é válido (ponteiro nulo
    // para `DdsString`, zero válido para primitivos) — ver `request_loan`;
    // (2) abaixo TODOS os 8 campos são atribuídos: escalares por cópia e
    // strings via `DdsString::new` (construtor checado — NUL vira `Err`);
    // (3) `Native` não tem enums (discriminantes) nem opcionais com
    // proveniência — nada além do atribuído precisa ser preservado.
    // Miri é inviável aqui (exige participant DDS vivo + FFI C).
    let native = unsafe { loan.get_mut() };
    native.task_id = DdsString::new(&o.task_id)?;
    native.seq_num = o.seq_num;
    native.content = DdsString::new(&o.content)?;
    native.is_final = o.is_final;
    native.finish_reason = o.finish_reason;
    native.agent_id = DdsString::new(&o.agent_id)?;
    native.token_count = o.token_count;
    native.emitted_at_ns = o.emitted_at_ns;
    WriteLoan::write(loan)
}
