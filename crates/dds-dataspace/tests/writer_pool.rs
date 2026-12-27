//! Testes T-305: pool de writers MPMC (throughput real DDS) + backpressure.
//!
//! Rode com: `CYCLONEDDS_STATIC=1 cargo test -p dds-dataspace --features dds -- --test-threads=1`
#![cfg(feature = "dds")]

use dds_contract::generated::dds_llm_orchestrator::{Task, TaskOutput};
use dds_dataspace::api::DataSpaceError;
use dds_dataspace::writer_pool::{
    AckWait, FinalResolution, OutputWriteState, WriteOutcome, WriteRequest, WriterPool,
};
use dds_dataspace::DataSpace;
use futures::StreamExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DOMAIN: u32 = 84;

fn make_task(id: &str) -> Task {
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    Task {
        task_id: id.into(),
        client_id: "pool".into(),
        assigned_agent: String::new(),
        target_agent: String::new(),
        model_required: 0,
        model_name: "qwen3.5-0.8b".into(),
        messages_json: "[]".into(),
        temperature: 0.7,
        max_tokens: 16,
        stream: false,
        status: 0,
        priority: 5,
        created_at_ns: now_ns,
        assigned_at_ns: 0,
        started_at_ns: 0,
        completed_at_ns: 0,
        deadline_ns: now_ns + 60_000_000_000,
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

/// Throughput: 5.000 tasks por 8 threads num pool K=4 — nenhuma perda SILENCIOSA.
///
/// Contrato pós-RUST-CACHE-006: o cache do assinante guarda no máximo 2.048
/// tasks não-terminais; o excedente é REJEITADO explicitamente (contador
/// `tasks_rejected`) e não é entregue ao stream. O teste publica 5.000 ids
/// distintos (todos PENDING, logo nada evictável) e exige que cada amostra
/// seja ou entregue (e legível via read_task) ou contabilizada como rejeitada.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn writer_pool_throughput_5k() {
    let ds_pub = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let ds_sub = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let pool = ds_pub
        .new_writer_pool_with_tasks(4, 8_192)
        .expect("spawn do pool");

    const N: usize = 5000;
    const CACHE_CAP: usize = 2048; // MAX_TASKS_IN_CACHE (cache.rs)
    let counter = Arc::new(AtomicUsize::new(0));

    // Assinante conta as ENTREGUES (Accepted) via stream; rejeitadas saem
    // pelo contador do cache. Para quando delivered + rejected == N.
    let counter2 = Arc::clone(&counter);
    let caches_sub = ds_sub.caches();
    let caches_probe = Arc::clone(&caches_sub);
    let delivered_ids = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let delivered_ids2 = Arc::clone(&delivered_ids);
    let mut stream = Box::pin(ds_sub.stream_tasks());
    let collector = tokio::spawn(async move {
        loop {
            let delivered = counter2.load(Ordering::Relaxed);
            let rejected = caches_probe.task_cache_stats().tasks_rejected as usize;
            if delivered + rejected >= N {
                break;
            }
            match tokio::time::timeout(Duration::from_secs(30), stream.next()).await {
                Ok(Some(task)) => {
                    // guarda os primeiros ids ENTREGUES para o probe de readback
                    let mut ids = delivered_ids2.lock().unwrap();
                    if ids.len() < 3 {
                        ids.push(task.task_id.clone());
                    }
                    drop(ids);
                    counter2.fetch_add(1, Ordering::Relaxed);
                }
                Ok(None) => break, // stream encerrado
                Err(_) => {}       // timeout parcial: re-checa contadores
            }
        }
        counter2.load(Ordering::Relaxed)
    });

    tokio::time::sleep(Duration::from_millis(2000)).await; // settle/match

    let t0 = Instant::now();
    let mut handles = Vec::new();
    let pool = Arc::new(pool);
    for th in 0..8 {
        let p = Arc::clone(&pool);
        handles.push(std::thread::spawn(move || {
            for i in 0..(N / 8) {
                p.submit(WriteRequest::Task(make_task(&format!("pool-{th}-{i}"))))
                    .expect("submit");
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }

    // Timeout global: sem ele, qualquer amostra perdida fazia o teste rodar
    // para sempre (o collector descarta cada timeout de 30 s e re-tenta sem
    // limite) — observado na validação da Fase 2 (>110 min pendurado).
    let got = tokio::time::timeout(Duration::from_secs(180), collector)
        .await
        .unwrap_or_else(|_| {
            panic!(
                "collector não terminou em 180 s: {}/{} amostras recebidas",
                counter.load(Ordering::Relaxed),
                N
            )
        })
        .unwrap();
    let elapsed = t0.elapsed();
    let stats = caches_sub.task_cache_stats();
    let rejected = stats.tasks_rejected as usize;
    println!(
        "[T-305] {} entregues + {} rejeitadas = {} publicadas em {:?} ({:.0} tasks/s aceitas)",
        got,
        rejected,
        got + rejected,
        elapsed,
        got as f64 / elapsed.as_secs_f64()
    );

    // (1) Nenhuma perda silenciosa: toda amostra foi entregue ou rejeitada.
    assert_eq!(
        got + rejected,
        N,
        "perda silenciosa: entregues+rejeitadas != publicadas"
    );
    // (2) O cap engatou: só as primeiras ~CACHE_CAP foram aceitas/entregues.
    assert!(
        got <= CACHE_CAP && rejected > 0,
        "cap de {CACHE_CAP} não engatou: {got} entregues, {rejected} rejeitadas"
    );
    // (3) Invariante stream→readback: amostra ENTREGUE é legível do cache
    // (sonda ids que o stream de fato entregou — a ordem de entrega DDS não é
    // a ordem de publicação, então não dá para adivinhar ids aceitos).
    for id in delivered_ids.lock().unwrap().iter() {
        assert!(
            caches_sub.read_task(id).is_some(),
            "task entregue {id} não está no cache"
        );
    }
    assert_eq!(pool.failed(), 0, "backpressure não deveria disparar a 5k");

    let pool = Arc::try_unwrap(pool).ok().expect("pool sem refs");
    pool.drain_and_shutdown();
    ds_pub.shutdown().await.unwrap();
    ds_sub.shutdown().await.unwrap();
}

/// Backpressure: fila minúscula + consumidor lento → submit falha rápido.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn writer_pool_backpressure_fail_fast() {
    // write_fn lento (mock — sem DDS): 50 ms por item
    let slow = Arc::new(|_req: &WriteRequest| -> Result<(), DataSpaceError> {
        std::thread::sleep(Duration::from_millis(50));
        Ok(())
    });
    let pool = WriterPool::new(1, 4, slow).expect("spawn do pool");

    let mut failed = 0;
    for i in 0..16 {
        if pool
            .submit(WriteRequest::Task(make_task(&format!("bp-{i}"))))
            .is_err()
        {
            failed += 1;
        }
    }
    println!("[T-305] backpressure: {failed}/16 submits rejeitados com fila cheia");
    assert!(
        failed > 0,
        "backpressure não disparou com fila de 4 e consumidor lento"
    );
    assert_eq!(pool.failed() as usize, failed);
    pool.drain_and_shutdown();
}

fn make_final_output(task_id: &str) -> TaskOutput {
    TaskOutput {
        task_id: task_id.into(),
        seq_num: 7,
        content: "fim".into(),
        is_final: true,
        finish_reason: 1,
        agent_id: "agent-test".into(),
        token_count: 42,
        emitted_at_ns: 123,
    }
}

/// RUST-PROTO-005: o ack do write final carrega o resultado REAL do write —
/// sucesso confirmado chega como Ok ao produtor. O ack é enviado pelo worker
/// do pool a partir do resultado do `write_fn` (P1-10: o `write_fn` não envia).
#[tokio::test]
async fn ack_write_final_confirma_sucesso() {
    let write_fn: dds_dataspace::writer_pool::WriteFn = Arc::new(|_req: &WriteRequest| Ok(()));
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();

    let mut rx = pool
        .submit_final_with_ack(&state, make_final_output("ack-ok"))
        .expect("submit_final_with_ack");
    let result = rx
        .wait(Duration::from_secs(5))
        .await
        .expect("ack dentro do prazo");
    assert!(
        matches!(result, Ok(WriteOutcome::Written)),
        "write final bem-sucedido deve confirmar Written: {result:?}"
    );

    pool.drain_and_shutdown();
}

/// RUST-PROTO-005: falha do write APÓS o enqueue chega ao produtor como Err —
/// é o que permite o agente publicar FAILED em vez de DONE sem saída final.
#[tokio::test]
async fn ack_write_final_propaga_falha_pos_enqueue() {
    // T-820-06: o write falho também é reportado ao pool para contagem de
    // `failed` (o ack E a métrica carregam o mesmo resultado real).
    let write_fn = Arc::new(|_req: &WriteRequest| -> Result<(), DataSpaceError> {
        Err(DataSpaceError::WriteFailed("falha injetada".into()))
    });
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();

    // enqueue tem sucesso; o fracasso aparece somente no ack.
    let mut rx = pool
        .submit_final_with_ack(&state, make_final_output("ack-fail"))
        .expect("enqueue ok");
    let err = match rx
        .wait(Duration::from_secs(5))
        .await
        .expect("ack dentro do prazo")
    {
        Err(e) => e,
        other => panic!("write final falho deve chegar como Err: {other:?}"),
    };
    assert!(err.to_string().contains("falha injetada"));

    pool.drain_and_shutdown();
}

/// RUST-PROTO-005: shutdown drena a fila e responde acks pendentes — nenhum
/// produtor fica esperando confirmação que nunca chega.
#[tokio::test]
async fn drain_responde_acks_pendentes() {
    let write_fn = Arc::new(|req: &WriteRequest| -> Result<(), DataSpaceError> {
        if let WriteRequest::OutputAck(..) = req {
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    });
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();

    let rx1 = pool
        .submit_final_with_ack(&state, make_final_output("drain-1"))
        .unwrap();
    let rx2 = pool
        .submit_final_with_ack(&state, make_final_output("drain-2"))
        .unwrap();
    pool.drain_and_shutdown();

    for mut rx in [rx1, rx2] {
        let result = rx
            .wait(Duration::from_secs(5))
            .await
            .expect("ack respondido no drain");
        assert!(matches!(result, Ok(WriteOutcome::Written)), "{result:?}");
    }
}

/// T-820-06: `completed` conta SOMENTE writes bem-sucedidos; falha do
/// `dds_write` (simulada pelo write_fn) conta em `failed` — antes o
/// `completed` incrementava mesmo com erro (métrica enganosa).
#[test]
fn metricas_separam_sucesso_e_falha_de_write() {
    let fail_fn: dds_dataspace::writer_pool::WriteFn =
        Arc::new(|_req: &WriteRequest| -> Result<(), DataSpaceError> {
            Err(DataSpaceError::WriteFailed("falha injetada".into()))
        });
    let pool = WriterPool::new(2, 8, fail_fn).expect("spawn do pool");
    for i in 0..4 {
        pool.submit(WriteRequest::Task(make_task(&format!("metrica-{i}"))))
            .expect("enqueue ok");
    }
    // Contadores só são estáveis após o drain: workers processam de forma
    // assíncrona, então ler antes do shutdown é corrida (T-820-06) — o drain
    // devolve as estatísticas finais.
    let (submitted, completed, failed) = pool.drain_and_shutdown();
    assert_eq!(submitted, 4);
    assert_eq!(completed, 0, "write falho NÃO é completed");
    assert_eq!(failed, 4, "falha de write deve contar em failed");
}

/// P1-12 (review 2026-12-18): o pool de writers de `Tasks` passou a ser
/// opcional. Sem pool, `make_write_fn` é aceito e `WriteRequest::Task` vira
/// erro tipado no write — sem pânico de indexação (o contrato anterior
/// rejeitava o pool vazio na construção).
// `DataSpace::new` cria o driver do SharedWaitSet via tokio::spawn — o teste
// precisa de um runtime (T-820-06).
#[tokio::test]
async fn make_write_fn_pool_vazio_falha_sem_panic() {
    let ds = DataSpace::new(DOMAIN + 2, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let agents_writer = ds
        .agents_writer_with(&dds_dataspace::qos::profiles::agent_registry().unwrap())
        .unwrap();
    let outputs_writer = ds
        .outputs_writer_with(&dds_dataspace::qos::profiles::task_output(None).unwrap())
        .unwrap();
    let write_fn =
        dds_dataspace::writer_pool::make_write_fn(Vec::new(), agents_writer, outputs_writer)
            .expect("pool de Tasks vazio é aceito (P1-12)");
    let req = WriteRequest::Task(make_task("sem-pool"));
    let err = write_fn(&req).expect_err("WriteRequest::Task sem pool deve falhar");
    assert!(
        err.to_string().contains("sem writers de Tasks"),
        "veio {err}"
    );
}

// ---- P1-10 (review de 2026-12-18): falha de escrita visível ao produtor ----
//
// Os testes abaixo não dependem de DDS: o `write_fn` injetado faz o papel do
// `dds_write` e o que se verifica é a política do pool.

fn make_output(task_id: &str, seq: u32, is_final: bool) -> TaskOutput {
    TaskOutput {
        task_id: task_id.into(),
        seq_num: seq,
        content: format!("c{seq}"),
        is_final,
        finish_reason: i32::from(is_final),
        agent_id: "agent-test".into(),
        token_count: seq,
        emitted_at_ns: 123,
    }
}

type WriteFn = dds_dataspace::writer_pool::WriteFn;

/// `write_fn` que conta as tentativas e devolve o erro de `fail_if`.
fn counting_write_fn(
    fail_if: impl Fn(&WriteRequest) -> Option<DataSpaceError> + Send + Sync + 'static,
) -> (WriteFn, Arc<AtomicUsize>) {
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_in = Arc::clone(&attempts);
    let write_fn: WriteFn = Arc::new(move |req: &WriteRequest| {
        attempts_in.fetch_add(1, Ordering::SeqCst);
        match fail_if(req) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    });
    (write_fn, attempts)
}

/// Um chunk do meio cujo `dds_write` falha fica registrado no estado da task.
/// Antes a falha era só log do pool: a task ia DONE com buraco no stream.
#[tokio::test]
async fn chunk_do_meio_que_falha_fica_registrado_no_estado_da_task() {
    let (write_fn, _) = counting_write_fn(|req| match req {
        WriteRequest::Output(_, o) if o.seq_num == 2 => {
            Some(DataSpaceError::WriteFailed("falha injetada".into()))
        }
        _ => None,
    });
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();

    for seq in 0..5 {
        pool.submit_output(&state, make_output("buraco", seq, false))
            .expect("enqueue");
    }
    let mut rx = pool
        .submit_final_with_ack(&state, make_output("buraco", 5, true))
        .expect("enqueue");
    let r = rx
        .wait(Duration::from_secs(5))
        .await
        .expect("ack dentro do prazo");
    assert!(
        matches!(r, Ok(WriteOutcome::Written)),
        "o final em si foi escrito: {r:?}"
    );
    state
        .wait_drained(Duration::from_secs(5))
        .await
        .expect("todos os chunks finalizados");

    let err = state
        .first_error()
        .expect("a falha do chunk 2 tem que estar no estado da task");
    assert!(err.contains("falha injetada"), "veio {err}");
    assert_eq!(state.pending(), 0);
    let stats = pool.stats();
    assert_eq!((stats.completed, stats.failed), (5, 1));
    assert_eq!(stats.output_chunks_failed, 1);
    pool.drain_and_shutdown();
}

/// Tíquete abandonado (drop sem resolver — task abortada, `panic`): o worker
/// NÃO escreve o final, o mesmo que o P1-10. O caso do prazo esgotado, em que
/// o produtor resolve o tíquete em vez de abandoná-lo, está nos testes da
/// T-914-09 adiante.
#[tokio::test]
async fn ack_abandonado_nao_escreve_final_fantasma() {
    // O primeiro pedido segura o único worker numa barreira: o final fica na
    // fila até o receiver do ack já ter caído.
    let gate = Arc::new(std::sync::Barrier::new(2));
    let (write_fn, attempts) = counting_write_fn({
        let gate = Arc::clone(&gate);
        move |_req| {
            gate.wait();
            None
        }
    });
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();

    pool.submit_output(&state, make_output("fantasma", 0, false))
        .expect("enqueue");
    let rx = pool
        .submit_final_with_ack(&state, make_output("fantasma", 1, true))
        .expect("enqueue");
    drop(rx); // produtor desiste sem resolver: o tíquete é cancelado
    gate.wait(); // libera o worker; só agora o final chega a ele

    state
        .wait_drained(Duration::from_secs(5))
        .await
        .expect("o pulo também finaliza o chunk");
    let stats = pool.stats();
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        1,
        "o final não pode chegar ao dds_write"
    );
    assert_eq!(stats.output_ghost_final, 1);
    assert_eq!((stats.completed, stats.failed), (1, 0), "pular não é falha");
    pool.drain_and_shutdown();
}

/// Erro transiente é retentado pelo worker (backoff curto, até o teto) e some.
#[tokio::test]
async fn erro_transiente_e_retratado_ate_dar_certo() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let write_fn: WriteFn = {
        let attempts = Arc::clone(&attempts);
        Arc::new(move |_req: &WriteRequest| {
            // As duas primeiras tentativas batem num histórico cheio.
            if attempts.fetch_add(1, Ordering::SeqCst) < 2 {
                return Err(DataSpaceError::Timeout("histórico cheio".into()));
            }
            Ok(())
        })
    };
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();

    pool.submit_output(&state, make_output("retry", 0, false))
        .expect("enqueue");
    state
        .wait_drained(Duration::from_secs(5))
        .await
        .expect("chunk finalizado");
    assert_eq!(attempts.load(Ordering::SeqCst), 3);
    assert!(
        state.first_error().is_none(),
        "retry bem-sucedido não é erro"
    );
    let stats = pool.stats();
    assert_eq!(
        (
            stats.completed,
            stats.failed,
            stats.output_write_retries,
            stats.output_chunks_failed
        ),
        (1, 0, 2, 0)
    );
    pool.drain_and_shutdown();
}

/// Transiente que não passa vira falha definitiva depois do teto (5 tentativas).
#[tokio::test]
async fn erro_transiente_persistente_vira_falha_definitiva() {
    let (write_fn, attempts) =
        counting_write_fn(|_| Some(DataSpaceError::Timeout("histórico cheio".into())));
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();

    let mut rx = pool
        .submit_final_with_ack(&state, make_output("teimo", 0, true))
        .expect("enqueue");
    let err = match rx
        .wait(Duration::from_secs(5))
        .await
        .expect("ack dentro do prazo")
    {
        Err(e) => e,
        other => panic!("transiente persistente falha o write: {other:?}"),
    };
    assert!(
        err.to_string().contains("histórico cheio"),
        "o ack carrega o último erro real: {err}"
    );
    state
        .wait_drained(Duration::from_secs(5))
        .await
        .expect("chunk finalizado");
    assert_eq!(attempts.load(Ordering::SeqCst), 5);
    let stats = pool.stats();
    assert_eq!(
        (
            stats.completed,
            stats.failed,
            stats.output_write_retries,
            stats.output_chunks_failed
        ),
        (0, 1, 4, 1)
    );
    pool.drain_and_shutdown();
}

/// Erro definitivo (não transiente) não é retentado.
#[tokio::test]
async fn erro_definitivo_nao_e_retratado() {
    let (write_fn, attempts) =
        counting_write_fn(|_| Some(DataSpaceError::WriteFailed("falha injetada".into())));
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();

    pool.submit_output(&state, make_output("definitivo", 0, false))
        .expect("enqueue");
    state
        .wait_drained(Duration::from_secs(5))
        .await
        .expect("chunk finalizado");
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    let stats = pool.stats();
    assert_eq!((stats.failed, stats.output_write_retries), (1, 0));
    pool.drain_and_shutdown();
}

/// Rejeição de enqueue devolve a contagem de pendentes e registra a falha — o
/// produtor decide o terminal sem esperar por um chunk que nunca será escrito.
#[tokio::test]
async fn rejeicao_de_enqueue_devolve_a_contagem_e_registra_a_falha() {
    // Só o PRIMEIRO pedido prende o worker; ele avisa quando já saiu da fila.
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let release_rx = std::sync::Mutex::new(Some(release_rx));
    let (taken_tx, taken_rx) = std::sync::mpsc::channel();
    let (write_fn, _) = counting_write_fn(move |_req| {
        if let Some(rx) = release_rx.lock().unwrap().take() {
            let _ = taken_tx.send(());
            let _ = rx.recv(); // fica aqui até o teste liberar
        }
        None
    });
    // Fila de 1: o worker fica preso no primeiro pedido, o segundo ocupa a
    // fila e o terceiro é rejeitado.
    let pool = WriterPool::new(1, 1, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();

    pool.submit_output(&state, make_output("rej", 0, false))
        .expect("1º: vai para o worker");
    taken_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("o worker já pegou o 1º");
    pool.submit_output(&state, make_output("rej", 1, false))
        .expect("2º: ocupa a fila");
    let err = pool
        .submit_output(&state, make_output("rej", 2, false))
        .expect_err("3º: fila cheia");
    assert!(err.to_string().contains("backpressure"), "veio {err}");
    assert_eq!(state.pending(), 2, "o rejeitado não conta como pendente");
    assert!(state.first_error().is_some());

    release_tx
        .send(())
        .expect("o worker ainda espera a liberação");
    state
        .wait_drained(Duration::from_secs(5))
        .await
        .expect("os dois enfileirados saem");
    assert_eq!(state.pending(), 0);
    pool.drain_and_shutdown();
}

// ---- T-914-09 (fase 914): tíquete do write final — cancelar × iniciar ----
//
// O worker segura o `dds_write` numa barreira: o resultado de cada caso vem
// do estado do tíquete, não de sleeps. O sleep que existe serve só para o
// prazo do produtor já ter estourado quando o teste libera o worker.

/// Segura o worker dentro do `write_fn` até o teste liberar.
struct Hold {
    entrou: Arc<std::sync::Barrier>,
    libera: Arc<std::sync::Barrier>,
}

impl Hold {
    fn new() -> Self {
        Self {
            entrou: Arc::new(std::sync::Barrier::new(2)),
            libera: Arc::new(std::sync::Barrier::new(2)),
        }
    }

    async fn wait_entered(&self) {
        let b = Arc::clone(&self.entrou);
        tokio::task::spawn_blocking(move || b.wait())
            .await
            .expect("worker entrou no write");
    }

    fn release(&self) {
        self.libera.wait();
    }
}

/// Produtor cancela antes de o worker chegar ao final: nada é escrito.
#[tokio::test]
async fn cancelar_antes_de_iniciar_nao_escreve() {
    let hold = Hold::new();
    let (write_fn, attempts) = counting_write_fn({
        let (entrou, libera) = (Arc::clone(&hold.entrou), Arc::clone(&hold.libera));
        move |req| {
            if let WriteRequest::Output(..) = req {
                entrou.wait();
                libera.wait();
            }
            None
        }
    });
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();

    pool.submit_output(&state, make_output("cancel", 0, false))
        .expect("enqueue");
    hold.wait_entered().await;
    let ack = pool
        .submit_final_with_ack(&state, make_output("cancel", 1, true))
        .expect("enqueue");
    let r = ack.resolve(Duration::from_secs(5)).await;
    assert!(matches!(r, FinalResolution::Cancelled), "veio {r:?}");

    hold.release();
    state
        .wait_drained(Duration::from_secs(5))
        .await
        .expect("fila drenada");
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        1,
        "o final não pode chegar ao dds_write"
    );
    let stats = pool.stats();
    assert_eq!(
        (stats.output_ghost_final, stats.completed, stats.failed),
        (1, 1, 0)
    );
    pool.drain_and_shutdown();
}

/// O worker já está dentro do write do final quando o produtor cancela: a
/// resposta real decide — aqui, `Written`.
#[tokio::test]
async fn cancelar_com_escrita_em_andamento_devolve_o_resultado_real() {
    let hold = Hold::new();
    let (write_fn, attempts) = counting_write_fn({
        let (entrou, libera) = (Arc::clone(&hold.entrou), Arc::clone(&hold.libera));
        move |_req| {
            entrou.wait();
            libera.wait();
            None
        }
    });
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();
    let ack = pool
        .submit_final_with_ack(&state, make_output("andamento", 0, true))
        .expect("enqueue");
    hold.wait_entered().await;
    let wait = tokio::spawn(async move { ack.resolve(Duration::from_secs(5)).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    hold.release();
    let r = wait.await.expect("task do produtor");
    assert!(matches!(r, FinalResolution::Written), "veio {r:?}");
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    let stats = pool.stats();
    assert_eq!((stats.output_ghost_final, stats.completed), (0, 1));
    pool.drain_and_shutdown();
}

/// Mesma corrida, com falha real do write: a resolução carrega o erro, e o
/// final não é contado como pulado.
#[tokio::test]
async fn cancelar_com_escrita_em_andamento_e_falha_real() {
    let hold = Hold::new();
    let write_fn: WriteFn = {
        let (entrou, libera) = (Arc::clone(&hold.entrou), Arc::clone(&hold.libera));
        Arc::new(move |_req: &WriteRequest| {
            entrou.wait();
            libera.wait();
            Err(DataSpaceError::WriteFailed("sem recurso".into()))
        })
    };
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();
    let ack = pool
        .submit_final_with_ack(&state, make_output("andamento-falha", 0, true))
        .expect("enqueue");
    hold.wait_entered().await;
    let wait = tokio::spawn(async move { ack.resolve(Duration::from_secs(5)).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    hold.release();
    match wait.await.expect("task do produtor") {
        FinalResolution::Failed(e) => assert!(e.to_string().contains("sem recurso"), "{e}"),
        other => panic!("a falha real do write tem que chegar: {other:?}"),
    }
    let stats = pool.stats();
    assert_eq!(
        (
            stats.output_ghost_final,
            stats.output_chunks_failed,
            stats.failed
        ),
        (0, 1, 1)
    );
    pool.drain_and_shutdown();
}

/// Segundo prazo esgotado com o worker dentro do write: `Unresolved`. O
/// final sai depois — o produtor foi avisado de que não sabe o desfecho.
#[tokio::test]
async fn segundo_prazo_esgotado_vira_unresolved() {
    let hold = Hold::new();
    let (write_fn, _) = counting_write_fn({
        let (entrou, libera) = (Arc::clone(&hold.entrou), Arc::clone(&hold.libera));
        move |_req| {
            entrou.wait();
            libera.wait();
            None
        }
    });
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();
    let ack = pool
        .submit_final_with_ack(&state, make_output("sem-resposta", 0, true))
        .expect("enqueue");
    hold.wait_entered().await;
    let r = ack.resolve(Duration::from_millis(50)).await;
    assert!(matches!(r, FinalResolution::Unresolved), "veio {r:?}");
    hold.release();
    state
        .wait_drained(Duration::from_secs(5))
        .await
        .expect("fila drenada");
    let stats = pool.stats();
    assert_eq!((stats.output_ghost_final, stats.completed), (0, 1));
    pool.drain_and_shutdown();
}

/// Canal encerrado: o worker que panica no write do final não responde.
#[tokio::test]
async fn worker_que_panica_fecha_o_canal_do_final() {
    let write_fn: WriteFn = Arc::new(|_req: &WriteRequest| panic!("boom"));
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();
    let mut ack = pool
        .submit_final_with_ack(&state, make_output("panico", 0, true))
        .expect("enqueue");
    assert_eq!(
        ack.wait(Duration::from_secs(5)).await.err(),
        Some(AckWait::Closed)
    );
    pool.drain_and_shutdown();
}

/// T-914-10: dois workers, ordem invertida — o final é escrito enquanto um
/// chunk do meio ainda está no `dds_write`, e esse chunk falha depois. O erro
/// só fica visível depois do dreno: é por isso que `DONE` exige dreno.
#[tokio::test]
async fn ordem_invertida_final_antes_do_chunk_do_meio_que_falha() {
    let hold = Hold::new();
    let (write_fn, _) = counting_write_fn({
        let (entrou, libera) = (Arc::clone(&hold.entrou), Arc::clone(&hold.libera));
        move |req| {
            if let WriteRequest::Output(_, o) = req {
                if o.seq_num == 0 {
                    entrou.wait();
                    libera.wait();
                    return Some(DataSpaceError::WriteFailed("falha tardia".into()));
                }
            }
            None
        }
    });
    let pool = WriterPool::new(2, 8, write_fn).expect("spawn do pool");
    let state = OutputWriteState::new();

    pool.submit_output(&state, make_output("invertida", 0, false))
        .expect("enqueue");
    hold.wait_entered().await;
    pool.submit_output(&state, make_output("invertida", 1, false))
        .expect("enqueue");
    let mut ack = pool
        .submit_final_with_ack(&state, make_output("invertida", 2, true))
        .expect("enqueue");
    let r = ack
        .wait(Duration::from_secs(5))
        .await
        .expect("ack dentro do prazo");
    assert!(
        matches!(r, Ok(WriteOutcome::Written)),
        "o final foi escrito antes de o chunk do meio terminar: {r:?}"
    );
    assert_eq!(state.pending(), 1, "o chunk do meio continua no dds_write");
    assert!(state.first_error().is_none(), "o erro ainda não aconteceu");

    hold.release();
    state
        .wait_drained(Duration::from_secs(5))
        .await
        .expect("fila drenada");
    assert!(
        state
            .first_error()
            .is_some_and(|e| e.contains("falha tardia")),
        "a falha tardia tem que ficar no estado da task"
    );
    pool.drain_and_shutdown();
}

/// Fase 919 A2 (Caminho D): `DisposeOutputs` bem-sucedido é contabilizado em
/// `dispose_submitted`, `dispose_accepted`, `dispose_processed` e `dispose_keys_total`.
#[tokio::test]
async fn dispose_outputs_counters_track_success() {
    let write_fn: dds_dataspace::writer_pool::WriteFn = Arc::new(|_req: &WriteRequest| Ok(()));
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");

    pool.submit(WriteRequest::DisposeOutputs("t-1".into(), vec![0, 1, 2]))
        .expect("dispose 1");
    pool.submit(WriteRequest::DisposeOutputs("t-2".into(), vec![0]))
        .expect("dispose 2");

    // Espera processamento antes de drenar
    let stats_pre = {
        let mut s = pool.stats();
        for _ in 0..100 {
            if s.dispose_processed == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
            s = pool.stats();
        }
        s
    };
    assert_eq!(stats_pre.dispose_submitted, 2);
    assert_eq!(stats_pre.dispose_accepted, 2);
    assert_eq!(stats_pre.dispose_rejected, 0);
    assert_eq!(stats_pre.dispose_processed, 2);
    assert_eq!(stats_pre.dispose_keys_total, 4);
    assert_eq!(stats_pre.dispose_failed, 0);
    pool.drain_and_shutdown();
}

/// Fase 919 A2 (Caminho D): erro nativo em `DisposeOutputs` não é engolido —
/// incrementa `dispose_failed` e `failed`.
#[tokio::test]
async fn dispose_outputs_counters_detect_native_error() {
    let write_fn: dds_dataspace::writer_pool::WriteFn = Arc::new(|req: &WriteRequest| match req {
        WriteRequest::DisposeOutputs(..) => Err(DataSpaceError::WriteFailed("erro nativo".into())),
        _ => Ok(()),
    });
    let pool = WriterPool::new(1, 8, write_fn).expect("spawn do pool");
    pool.submit(WriteRequest::DisposeOutputs("t-err".into(), vec![0, 1]))
        .expect("enfileirado");

    let mut s = pool.stats();
    for _ in 0..100 {
        if s.dispose_failed == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
        s = pool.stats();
    }
    assert_eq!(s.dispose_submitted, 1);
    assert_eq!(s.dispose_accepted, 1);
    assert_eq!(s.dispose_processed, 0);
    assert_eq!(s.dispose_failed, 1);
    assert_eq!(s.failed, 1);
    pool.drain_and_shutdown();
}

/// Fase 919 A2 (Caminho D): rejeição de `DisposeOutputs` por fila cheia é
/// contada em `dispose_rejected` e `failed`.
#[tokio::test]
async fn dispose_outputs_counters_detect_queue_full_rejection() {
    let slow: dds_dataspace::writer_pool::WriteFn = Arc::new(|_req: &WriteRequest| {
        std::thread::sleep(Duration::from_millis(40));
        Ok(())
    });
    let pool = WriterPool::new(1, 2, slow).expect("spawn do pool");
    let mut rejected = 0u64;
    for i in 0..12 {
        if pool
            .submit(WriteRequest::DisposeOutputs(format!("t-{i}"), vec![0]))
            .is_err()
        {
            rejected += 1;
        }
    }
    assert!(rejected > 0, "fila de capacidade 2 deveria rejeitar");
    let s = pool.stats();
    assert_eq!(s.dispose_submitted, 12);
    assert_eq!(s.dispose_rejected, rejected);
    assert_eq!(s.dispose_accepted + s.dispose_rejected, 12);
    pool.drain_and_shutdown();
}
