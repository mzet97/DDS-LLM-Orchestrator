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
//! ia DONE com buraco no stream — e (3) NÃO escreve o chunk final que o
//! produtor cancelou — antes o final saía depois do FAILED publicado por
//! timeout do ack (terminal fantasma). Quem decide o terminal é o produtor,
//! com [`OutputWriteState::first_error`] e [`OutputWriteState::wait_drained`].
//!
//! **Tíquete do write final (T-914-09, fase 914):** quem chega primeiro ao
//! chunk final — o worker (iniciar) ou o produtor (cancelar) — decide por um
//! único CAS ([`FinalTicket`]). Antes o worker conferia `ack.is_closed()` e
//! escrevia depois: entre a conferência e o write o produtor desistia do ack,
//! publicava FAILED e o final saía assim mesmo; e o contrário também — o write
//! já tinha começado, o produtor lia o timeout como "não foi escrito" e
//! publicava FAILED com o final na malha. Agora o produtor não descarta o
//! receptor: no estouro do prazo ele cancela e, se o worker já tinha iniciado,
//! espera o desfecho real num segundo prazo ([`FinalAck::resolve`]).

use crate::api::DataSpaceError;
use crossbeam_channel::{Receiver, Sender, TrySendError};
use cyclonedds::{DataWriter, DdsError, DdsResult, DdsString, WriteLoan};
use dds_contract::generated::dds_llm_orchestrator::{AgentState, Task, TaskOutput};
use std::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering};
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
    /// depois desse ack; falha/timeout vira FAILED com causa observável) e
    /// antes disso disputa o tíquete com o produtor (T-914-09). O `write_fn`
    /// não envia o ack; ele recebe o pedido por referência.
    OutputAck(OutputWrite, TaskOutput, FinalSender),
    /// Libera instâncias `(task_id, seq_num)` no WHC `TransientLocal` do
    /// `outputs_writer` após a janela de dreno terminal (Fase 914 / Bloco 0).
    DisposeOutputs(String, Vec<u32>),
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

/// Fases do tíquete do write final.
const PHASE_PENDING: u8 = 0;
const PHASE_STARTED: u8 = 1;
const PHASE_CANCELLED: u8 = 2;

/// Tíquete do write final, compartilhado entre o worker do pool e o produtor:
/// um único CAS decide quem chegou primeiro, o worker (iniciar) ou o produtor
/// (cancelar). Depois de decidido, o outro lado lê a fase e sabe o que fazer
/// sem janela de corrida: cancelado antes de iniciar ⇒ nada será escrito;
/// iniciado ⇒ o desfecho do `dds_write` é o que decide.
#[derive(Debug, Default)]
pub struct FinalTicket {
    phase: AtomicU8,
}

impl FinalTicket {
    /// O worker reserva o write. `false` = o produtor já cancelou.
    fn try_start(&self) -> bool {
        self.phase
            .compare_exchange(
                PHASE_PENDING,
                PHASE_STARTED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    /// O produtor cancela. `true` = o worker ainda não tinha iniciado, e não
    /// vai escrever.
    fn try_cancel(&self) -> bool {
        self.phase
            .compare_exchange(
                PHASE_PENDING,
                PHASE_CANCELLED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }
}

/// Lado do worker do tíquete: responde pelo canal depois do write. `pub` só
/// porque aparece no tipo público [`WriteRequest::OutputAck`]; os campos são
/// privados e só o pool constrói.
pub struct FinalSender {
    ticket: Arc<FinalTicket>,
    reply: oneshot::Sender<Result<WriteOutcome, DataSpaceError>>,
}

/// Lado do produtor do tíquete do write final (devolvido por
/// [`WriterPool::submit_final_with_ack`]).
pub struct FinalAck {
    ticket: Arc<FinalTicket>,
    reply: oneshot::Receiver<Result<WriteOutcome, DataSpaceError>>,
}

/// Por que [`FinalAck::wait`] não devolveu a resposta do worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AckWait {
    /// O prazo estourou; o tíquete continua válido — use [`FinalAck::resolve`].
    Timeout,
    /// O pool encerrou sem responder (worker caiu antes de terminar o pedido).
    Closed,
}

/// Desfecho do write final depois que o primeiro prazo estourou
/// ([`FinalAck::resolve`]).
#[derive(Debug)]
pub enum FinalResolution {
    /// O worker já tinha iniciado e o `dds_write` confirmou: o final foi
    /// escrito.
    Written,
    /// Cancelado antes de o worker iniciar: nada foi escrito.
    Cancelled,
    /// O worker já tinha iniciado e o `dds_write` falhou.
    Failed(DataSpaceError),
    /// O worker já tinha iniciado e não respondeu no segundo prazo. O final
    /// ainda pode sair depois — o terminal do produtor não pode dizer DONE.
    Unresolved,
    /// O pool encerrou sem responder.
    Closed,
    /// Pulo desligado (`WRITER_POOL_SKIP_CLOSED_ACK=0`): o produtor desistiu e
    /// o worker escreve o final de qualquer forma (A/B do P1-10).
    Abandoned,
}

impl FinalAck {
    /// Espera a resposta do worker até `timeout`.
    pub async fn wait(
        &mut self,
        timeout: Duration,
    ) -> Result<Result<WriteOutcome, DataSpaceError>, AckWait> {
        match tokio::time::timeout(timeout, &mut self.reply).await {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(_closed)) => Err(AckWait::Closed),
            Err(_elapsed) => Err(AckWait::Timeout),
        }
    }

    /// Primeiro prazo esgotado: tenta cancelar e, se o worker já tinha
    /// iniciado, espera o desfecho real por `grace`.
    ///
    /// Cancelar antes do início é definitivo (o worker não escreve), então
    /// não há o que esperar; com o worker já dentro do write, o timeout local
    /// não diz nada sobre o que foi escrito — só a resposta do worker diz.
    pub async fn resolve(self, grace: Duration) -> FinalResolution {
        if !skip_closed_ack() {
            return FinalResolution::Abandoned;
        }
        if self.ticket.try_cancel() {
            return FinalResolution::Cancelled;
        }
        let mut this = self;
        match tokio::time::timeout(grace, &mut this.reply).await {
            Ok(Ok(Ok(WriteOutcome::Written))) => FinalResolution::Written,
            // Só acontece se o tíquete fosse cancelado, o que não pode ser
            // com a fase `STARTED`; tratado como cancelado por segurança.
            Ok(Ok(Ok(WriteOutcome::Skipped))) => FinalResolution::Cancelled,
            Ok(Ok(Err(e))) => FinalResolution::Failed(e),
            Ok(Err(_closed)) => FinalResolution::Closed,
            Err(_elapsed) => FinalResolution::Unresolved,
        }
    }
}

impl Drop for FinalAck {
    /// Produtor que desiste sem resolver (task abortada, `panic`): cancela o
    /// que ainda não começou — o mesmo que o `ack.is_closed()` do P1-10.
    fn drop(&mut self) {
        let _ = self.ticket.try_cancel();
    }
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
    /// Finais não escritos porque o produtor cancelou antes de o worker
    /// iniciar.
    pub output_ghost_final: u64,
    /// Vezes que o produtor esgorou o prazo do ack (ver [`WriterPool::note_ack_timeout`]).
    pub output_ack_timeouts: u64,
    /// Vezes que o worker já tinha iniciado o write final e não respondeu no
    /// segundo prazo (T-914-09; ver [`WriterPool::note_final_unresolved`]).
    pub output_final_unresolved: u64,
    /// Vezes que os chunks não finais não drenaram no prazo (T-914-10; ver
    /// [`WriterPool::note_drain_timeout`]).
    pub output_drain_timeouts: u64,
    /// Pedidos `DisposeOutputs` submetidos ao pool (Fase 919 A2, Caminho D).
    pub dispose_submitted: u64,
    /// Pedidos `DisposeOutputs` aceitos na fila do pool.
    pub dispose_accepted: u64,
    /// Pedidos `DisposeOutputs` rejeitados por backpressure ou pool encerrado.
    pub dispose_rejected: u64,
    /// Pedidos `DisposeOutputs` concluídos sem erro nativo pelos workers.
    pub dispose_processed: u64,
    /// Total de chaves `(task_id, seq_num)` incluídas nos `DisposeOutputs` aceitos.
    pub dispose_keys_total: u64,
    /// Pedidos `DisposeOutputs` cujo `unregister_instance` retornou erro nativo.
    pub dispose_failed: u64,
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
    output_final_unresolved: AtomicU64,
    output_drain_timeouts: AtomicU64,
    dispose_submitted: AtomicU64,
    dispose_accepted: AtomicU64,
    dispose_rejected: AtomicU64,
    dispose_processed: AtomicU64,
    dispose_keys_total: AtomicU64,
    dispose_failed: AtomicU64,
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
            output_final_unresolved: load(&self.output_final_unresolved),
            output_drain_timeouts: load(&self.output_drain_timeouts),
            dispose_submitted: load(&self.dispose_submitted),
            dispose_accepted: load(&self.dispose_accepted),
            dispose_rejected: load(&self.dispose_rejected),
            dispose_processed: load(&self.dispose_processed),
            dispose_keys_total: load(&self.dispose_keys_total),
            dispose_failed: load(&self.dispose_failed),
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
                            let is_dispose = matches!(req, WriteRequest::DisposeOutputs(..));
                            let result = execute(&write_fn, &req, &counters);
                            // T-820-06: `completed` só conta `dds_write`
                            // bem-sucedido; falha de write conta em `failed`
                            // (além das falhas de enqueue já contadas em
                            // `submit`).
                            match &result {
                                Ok(WriteOutcome::Written) => {
                                    counters.completed.fetch_add(1, Ordering::Relaxed);
                                    if is_dispose {
                                        counters.dispose_processed.fetch_add(1, Ordering::Relaxed);
                                    }
                                }
                                Ok(WriteOutcome::Skipped) => {}
                                Err(e) => {
                                    tracing::error!(
                                        error = %e,
                                        final_chunk = req.is_final(),
                                        is_dispose,
                                        "writer_pool: write falhou (dds_write)"
                                    );
                                    counters.failed.fetch_add(1, Ordering::Relaxed);
                                    if is_dispose {
                                        counters.dispose_failed.fetch_add(1, Ordering::Relaxed);
                                    }
                                }
                            }
                            if let Some(state) = req.output_state() {
                                state.finished_one();
                            }
                            if let WriteRequest::OutputAck(_, _, ack) = req {
                                let _ = ack.reply.send(result);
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
        let dispose_keys = match &req {
            WriteRequest::DisposeOutputs(_, seqs) => {
                self.counters
                    .dispose_submitted
                    .fetch_add(1, Ordering::Relaxed);
                Some(seqs.len() as u64)
            }
            _ => None,
        };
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
            Ok(()) => {
                if let Some(keys) = dispose_keys {
                    self.counters
                        .dispose_accepted
                        .fetch_add(1, Ordering::Relaxed);
                    self.counters
                        .dispose_keys_total
                        .fetch_add(keys, Ordering::Relaxed);
                }
                Ok(())
            }
            Err(TrySendError::Full(req)) => self.reject(req, "backpressure: fila de escrita cheia"),
            Err(TrySendError::Disconnected(req)) => self.reject(req, "writer pool encerrado"),
        }
    }

    fn reject(&self, req: WriteRequest, msg: &str) -> Result<(), DataSpaceError> {
        if matches!(req, WriteRequest::DisposeOutputs(..)) {
            self.counters
                .dispose_rejected
                .fetch_add(1, Ordering::Relaxed);
        }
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

    /// Enfileira o write FINAL de um stream e devolve o tíquete de confirmação
    /// (RUST-PROTO-005). O ack carrega o resultado real do `dds_write` feito
    /// pelo worker — enqueue com sucesso NÃO conta como entrega.
    ///
    /// Tíquete (T-914-09): o worker só escreve se ainda não tiver sido
    /// cancelado. O produtor não descarta o receptor: no estouro do prazo,
    /// [`FinalAck::resolve`] cancela (nada é escrito) ou, se o worker já tinha
    /// iniciado, espera o desfecho real. Abandonar o tíquete sem resolver
    /// (drop) cancela o que ainda não começou — o final não sai depois de o
    /// produtor ter desistido.
    ///
    /// Shutdown: `drain_and_shutdown` drena o canal antes de encerrar os
    /// workers, então todo ack enfileirado é respondido; se o pool for
    /// dropado sem drain, os workers ainda drenam a fila em segundo plano.
    pub fn submit_final_with_ack(
        &self,
        state: &OutputWrite,
        output: TaskOutput,
    ) -> Result<FinalAck, DataSpaceError> {
        let (tx, rx) = oneshot::channel();
        let ticket = Arc::new(FinalTicket::default());
        self.submit(WriteRequest::OutputAck(
            Arc::clone(state),
            output,
            FinalSender {
                ticket: Arc::clone(&ticket),
                reply: tx,
            },
        ))?;
        Ok(FinalAck { ticket, reply: rx })
    }

    /// Registra que o produtor esgorou o prazo de um ack (P1-10).
    pub fn note_ack_timeout(&self) {
        self.counters
            .output_ack_timeouts
            .fetch_add(1, Ordering::Relaxed);
    }

    /// Registra que o worker já tinha iniciado o write final e não respondeu no
    /// segundo prazo (T-914-09): o final pode sair depois do FAILED publicado.
    pub fn note_final_unresolved(&self) {
        self.counters
            .output_final_unresolved
            .fetch_add(1, Ordering::Relaxed);
    }

    /// Registra que os chunks não finais não drenaram no prazo (T-914-10).
    pub fn note_drain_timeout(&self) {
        self.counters
            .output_drain_timeouts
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

/// Pulo do final cancelado pelo produtor (P1-10, T-914-09).
/// `WRITER_POOL_SKIP_CLOSED_ACK=0` desliga — é o A/B do experimento de
/// backpressure do review de 2026-12-18: com o pulo desligado o worker escreve
/// o final mesmo cancelado, e o produtor que estoura o prazo desiste
/// ([`FinalResolution::Abandoned`]).
fn skip_closed_ack() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("WRITER_POOL_SKIP_CLOSED_ACK").as_deref() != Ok("0"))
}

/// Executa um pedido no worker: disputa o tíquete do final com o produtor,
/// retenta o erro transiente e registra a falha definitiva no estado da task.
/// Função livre (sem thread) — testável com `write_fn` injetado.
fn execute(
    write_fn: &WriteFn,
    req: &WriteRequest,
    counters: &Counters,
) -> Result<WriteOutcome, DataSpaceError> {
    if let WriteRequest::OutputAck(_, o, ack) = req {
        if !ack.ticket.try_start() {
            if skip_closed_ack() {
                // T-914-09: o produtor cancelou antes de o worker chegar aqui.
                // Escrever agora seria um terminal fantasma: o cliente veria
                // sucesso numa task que o produtor já deu como FAILED.
                counters.output_ghost_final.fetch_add(1, Ordering::Relaxed);
                tracing::warn!(
                    task_id = %o.task_id,
                    "writer_pool: write final cancelado pelo produtor antes de iniciar — chunk final NÃO escrito"
                );
                return Ok(WriteOutcome::Skipped);
            }
            tracing::warn!(
                task_id = %o.task_id,
                "writer_pool: write final cancelado, mas o pulo está desligado — chunk final escrito mesmo assim"
            );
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
            WriteRequest::DisposeOutputs(task_id, seqs) => {
                let mut first_err: Option<DdsError> = None;
                for &seq_num in seqs {
                    let key = TaskOutput {
                        task_id: task_id.clone(),
                        seq_num,
                        ..TaskOutput::default()
                    };
                    if outputs_writer.lookup_instance(&key) != 0 {
                        // O(1) por chave (`autodispose=true` envia DISPOSE|UNREGISTER
                        // sem invocar `ddsi_tkmap_find_by_id` O(N)).
                        match outputs_writer.unregister_instance(&key) {
                            Ok(()) | Err(DdsError::PreconditionNotMet(_)) => {}
                            Err(e) => {
                                tracing::warn!(
                                    task_id = %task_id,
                                    seq_num,
                                    error = %e,
                                    "writer_pool: falha ao desregistrar instância TaskOutput"
                                );
                                if first_err.is_none() {
                                    first_err = Some(e);
                                }
                            }
                        }
                    }
                }
                match first_err {
                    None => Ok(()),
                    Some(e) => Err(map_dds_error(e)),
                }
            }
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
