//! Teste de aceite da Fase 5 (T-617): WaitSet compartilhado.
//!
//! Antes desta mudança, cada `stream_*()` criava seu PRÓPRIO `WaitSet` (via
//! `take_aiter()`), ocupando uma thread do blocking-pool do tokio por toda a
//! vida da stream. O padrão real mais exigente do workspace é o `client`:
//! cada `submit()` concorrente abre 2 streams (`stream_tasks` +
//! `stream_task_outputs`) — com 50 clientes concorrentes (já validado em
//! `specs/300-control-plane`), isso eram até 100 WaitSets simultâneos.
//!
//! Este teste prova, com DDS real (não mock):
//! 1. N streams de `Task` + N de `TaskOutput` concorrentes compartilham o
//!    MESMO `SharedWaitSet` (2N registros num único WaitSet, não 2N WaitSets).
//! 2. Cada stream, apesar de compartilhar o mecanismo de espera, continua
//!    recebendo TODAS as amostras de forma independente (a semântica de
//!    N assinantes por tópico — cada um com seu próprio reader/`dds_take` —
//!    não foi alterada por compartilhar só o WaitSet).
//! 3. Ao dropar as streams, os registros são liberados (sem vazamento).
//!
//! Rode com: `CYCLONEDDS_STATIC=1 cargo test -p dds-dataspace --features dds -- --test-threads=1`
#![cfg(feature = "dds")]

use dds_contract::generated::dds_llm_orchestrator::Task;
use dds_dataspace::DataSpace;
use futures::StreamExt;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DOMAIN: u32 = 86;
const N: usize = 20;

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}

fn make_task(id: &str) -> Task {
    Task {
        task_id: id.into(),
        client_id: "shared-waitset-test".into(),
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
        created_at_ns: now_ns(),
        assigned_at_ns: 0,
        started_at_ns: 0,
        completed_at_ns: 0,
        deadline_ns: now_ns() + 60_000_000_000,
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

/// N streams de `Task` + N de `TaskOutput` concorrentes: 2N registros em UM
/// `SharedWaitSet` (não 2N WaitSets independentes), cada stream ainda vendo
/// todas as amostras, e limpeza correta ao dropar.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn n_concurrent_streams_share_one_waitset_and_still_see_everything() {
    let ds = Arc::new(DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap());

    assert_eq!(
        ds.shared_waitset().registration_count(),
        0,
        "sem streams abertas, 0 registros esperados"
    );

    // Abre N streams de Tasks + N de TaskOutput concorrentes, cada uma
    // consumida em sua própria task (mesmo padrão do client real: cada
    // submit() abre 1 de cada — client/src/lib.rs).
    let mut task_handles = Vec::new();
    let mut received_counts = Vec::new();
    for _ in 0..N {
        let ds = Arc::clone(&ds);
        let (tx, rx) = tokio::sync::oneshot::channel();
        received_counts.push(rx);
        task_handles.push(tokio::spawn(async move {
            let mut s = Box::pin(ds.stream_tasks());
            let mut count = 0usize;
            // Cada stream deve ver TODAS as N tasks publicadas (assinantes
            // independentes, não fan-out/broadcast).
            while count < N {
                match tokio::time::timeout(Duration::from_secs(15), s.next()).await {
                    Ok(Some(_)) => count += 1,
                    _ => break,
                }
            }
            let _ = tx.send(count);
        }));
    }

    // Também abre N streams de TaskOutput concorrentes (só para inflar a
    // contagem de registros no SharedWaitSet igual ao padrão real do client
    // — não avaliamos o conteúdo dessas aqui, só que coexistem no mesmo
    // WaitSet).
    let mut output_handles = Vec::new();
    for _ in 0..N {
        let ds = Arc::clone(&ds);
        output_handles.push(tokio::spawn(async move {
            let mut s = Box::pin(ds.stream_task_outputs());
            let _ = tokio::time::timeout(Duration::from_millis(500), s.next()).await;
        }));
    }

    // Settle: dá tempo de cada stream ser agendada e registrar no WaitSet
    // compartilhado (a 1ª poll de cada stream roda `waitset.register(..)`).
    tokio::time::sleep(Duration::from_millis(300)).await;

    assert_eq!(
        ds.shared_waitset().registration_count(),
        2 * N,
        "esperava {} registros (N streams de Tasks + N de TaskOutput) no MESMO SharedWaitSet",
        2 * N
    );

    // Publica N tasks reais via DDS — cada uma das N streams de stream_tasks
    // deve ver todas as N (assinantes independentes).
    for i in 0..N {
        ds.write_task_sync(&make_task(&format!("shared-waitset-{i}")))
            .expect("write_task_sync");
    }

    for rx in received_counts {
        let count = rx.await.expect("stream task não terminou");
        assert_eq!(
            count, N,
            "cada stream_tasks() deveria ver todas as {N} tasks publicadas (assinante independente)"
        );
    }
    for h in task_handles {
        h.await.unwrap();
    }
    for h in output_handles {
        h.await.unwrap();
    }

    println!(
        "[Fase 5] {} streams concorrentes (Tasks+TaskOutput) compartilharam 1 SharedWaitSet \
         ({} registros de pico); cada stream_tasks() viu as {N} tasks publicadas",
        2 * N,
        2 * N
    );

    // Todas as streams já terminaram (loop saiu ao ver N tasks, ou timeout) —
    // os `Registration` foram dropados: registros devem ter sido liberados.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        ds.shared_waitset().registration_count(),
        0,
        "registros deveriam ter sido liberados (RAII) ao dropar as streams"
    );

    let ds = Arc::try_unwrap(ds)
        .ok()
        .expect("DataSpace ainda tem outras referências Arc vivas");
    ds.shutdown().await.unwrap();
}

/// Regressão: o driver do `SharedWaitSet` não pode morrer quando o waitset
/// fica momentaneamente sem nenhuma entidade anexada — o cenário real sob
/// carga é várias streams sendo registradas e liberadas concorrentemente
/// (ex.: várias requisições `/sync` terminando e outras começando ao mesmo
/// tempo), o que pode fazer `wait_async` observar zero entidades por um
/// instante e retornar `PRECONDITION_NOT_MET`. Antes da correção, isso
/// matava o driver PARA SEMPRE (silenciosamente) e nenhum `stream_*()`
/// futuro jamais recebia notificação de novo — exatamente os sintomas de
/// "cache que às vezes para de atualizar" e "/sync que trava" observados em
/// produção. Este teste marreta abre/fecha de streams concorrentes por um
/// tempo e depois prova que o sistema ainda está vivo (uma nova stream
/// publicada/consumida depois da martelada ainda funciona).
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn driver_sobrevive_a_registro_e_liberacao_concorrentes() {
    const DOMAIN_STRESS: u32 = 87;
    let ds = Arc::new(DataSpace::new(DOMAIN_STRESS, DataSpace::STRENGTH_ORCHESTRATOR).unwrap());

    // Martela: abre e fecha (drop imediato) muitas streams concorrentes,
    // repetidamente, tentando forçar o waitset a passar por momentos de
    // zero entidades anexadas.
    let hammer_rounds = 40;
    for _ in 0..hammer_rounds {
        let mut handles = Vec::new();
        for _ in 0..10 {
            let ds = Arc::clone(&ds);
            handles.push(tokio::spawn(async move {
                let mut s = Box::pin(ds.stream_tasks());
                // Consome no máximo por um instante e dropa — força
                // register() + (logo depois) detach() concorrentes com as
                // outras 9 tasks deste round e com o round seguinte.
                let _ = tokio::time::timeout(Duration::from_millis(2), s.next()).await;
            }));
        }
        for h in handles {
            h.await.unwrap();
        }
    }

    let restarts = ds.shared_waitset().driver_restarts();
    println!(
        "[regressão] {hammer_rounds} rounds de 10 streams concorrentes; driver_restarts()={restarts}"
    );
    // T-914-14: com o próprio WaitSet anexado a si mesmo, o waitset nunca
    // fica sem entidades — a corrida que devolvia `PRECONDITION_NOT_MET` (ou
    // um retorno imediato) não tem mais onde acontecer, e o driver não
    // recupera de nada.
    assert_eq!(
        restarts, 0,
        "o driver se recuperou de {restarts} erros de wait_async: o waitset ficou sem entidades"
    );

    // A prova real: depois da martelada, o mecanismo de notificação ainda
    // tem que funcionar — uma nova stream publicada/consumida normalmente.
    let ds2 = Arc::clone(&ds);
    let consumer = tokio::spawn(async move {
        let mut s = Box::pin(ds2.stream_tasks());
        tokio::time::timeout(Duration::from_secs(10), s.next())
            .await
            .expect("driver deveria continuar notificando após a martelada")
            .expect("stream não deveria ter terminado")
    });

    tokio::time::sleep(Duration::from_millis(200)).await;
    ds.write_task_sync(&make_task("post-hammer"))
        .expect("write_task_sync");

    let received = consumer.await.expect("consumer não terminou");
    assert_eq!(received.task_id, "post-hammer");

    let ds = Arc::try_unwrap(ds)
        .ok()
        .expect("DataSpace ainda tem outras referências Arc vivas");
    ds.shutdown().await.unwrap();
}

/// T-820-05/P1-7: derrubar o DataSpace termina as streams graciosamente —
/// o `Drop` do `SharedWaitSet` marca a flag de shutdown e acorda os
/// registros (`notify_waiters`); o loop do gerador observa
/// `Registration::is_shutdown()` e encerra o stream (`None`) em vez de
/// pendurar para sempre num `Notified` que nunca mais dispararia (o driver
/// do waitset é abortado no mesmo Drop).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn drop_do_dataspace_encerra_streams_graciosamente() {
    use dds_contract::generated::dds_llm_orchestrator::AgentState;
    use dds_dataspace::api::DataSpaceApi;

    const DOMAIN_SHUTDOWN: u32 = 89;
    let ds = DataSpace::new(DOMAIN_SHUTDOWN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();

    let mut stream = Box::pin(ds.stream_agent_states());
    // Registro EAGER (T-820-05): o reader já está anexado ao WaitSet quando
    // a stream é devolvida — sem depender do primeiro poll.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        ds.shared_waitset().registration_count(),
        1,
        "registro eager esperado na criação da stream"
    );

    // Prova que a stream está viva antes do teardown: publica um AgentState
    // e o recebe.
    ds.write_agent_state(AgentState {
        agent_id: "a-shutdown".into(),
        ..AgentState::default()
    })
    .await
    .expect("write_agent_state");
    let first = tokio::time::timeout(Duration::from_secs(15), stream.next())
        .await
        .expect("stream vivo antes do shutdown")
        .expect("stream não deveria terminar antes do shutdown");
    assert_eq!(first.agent_id, "a-shutdown");

    // Shutdown: o Drop marca a flag e acorda os registros pendentes.
    ds.shutdown().await.expect("shutdown");

    // O stream termina (None) em prazo finito, em vez de pendurar para
    // sempre no `Notified` que nunca mais dispararia.
    let ended = tokio::time::timeout(Duration::from_secs(5), stream.next()).await;
    assert!(
        ended.is_ok(),
        "stream deveria terminar após o shutdown do DataSpace (não pendurar)"
    );
    assert!(
        ended.expect("timeout na verificação de fim").is_none(),
        "fim gracioso do stream após shutdown deve ser None"
    );
}

/// P1-5 (review de 2026-12-18), causa raiz: um reader anexado cru ao WaitSet
/// fica "disparado" por qualquer status habilitado que esteja seteado — e
/// `SUBSCRIPTION_MATCHED` fica seteado desde o primeiro match com um writer,
/// sem ninguém para consumi-lo. Medido: ~55 mil wakeups/s e 1,3 núcleo de CPU
/// em qualquer processo com uma `stream_*` aberta e um writer na malha, sem
/// dado novo. O registro agora anexa uma condição de leitura: sem amostra
/// não lida, o driver não acorda.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_ociosa_nao_faz_o_driver_girar() {
    const DOMAIN_IDLE: u32 = 110;
    let ds = DataSpace::new(DOMAIN_IDLE, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();

    // Registrada e nunca sondada; os writers do próprio `DataSpace` já dão o
    // match de subscription que antes disparava o reader cru.
    let hold = Box::pin(ds.stream_tasks());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(ds.shared_waitset().registration_count(), 1);

    let wakeups0 = ds.shared_waitset().driver_wakeups();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let wakeups = ds.shared_waitset().driver_wakeups() - wakeups0;
    assert_eq!(wakeups, 0, "driver acordou sem nenhum dado publicado");

    drop(hold);
    ds.shutdown().await.unwrap();
}

/// T-914-13: sem NENHUM stream registrado, o waitset fica com zero entidades e
/// `dds_waitset_wait` não espera (`dds_waitset.c`: "Only wait/keep waiting when
/// we have something to observe"). O driver entra em regime quente e gira a
/// ~440 wakeups/s parado (em debug) — o CPU ocioso de todo processo que só faz
/// presença (o `studio-node`: 9% de um núcleo na medição de 2026-12-20, 11,7%
/// na instância de teste desta fase). Com o próprio WaitSet anexado a si mesmo
/// (cookie reservado, gatilho inativo), a espera bloqueia e o processo parado
/// não acorda.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sem_nenhum_stream_o_driver_nao_gira() {
    const DOMAIN_EMPTY: u32 = 209;
    let ds = DataSpace::new(DOMAIN_EMPTY, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    assert_eq!(ds.shared_waitset().registration_count(), 0);

    let wakeups0 = ds.shared_waitset().driver_wakeups();
    let pauses0 = ds.shared_waitset().driver_hot_pauses();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let wakeups = ds.shared_waitset().driver_wakeups() - wakeups0;
    let pauses = ds.shared_waitset().driver_hot_pauses() - pauses0;
    assert_eq!(
        wakeups, 0,
        "driver girou sem nenhuma entidade anexada: {wakeups} wakeups em 500 ms ({pauses} pausas)"
    );

    ds.shutdown().await.unwrap();
}

/// T-914-13: depois da ociosidade, um registro novo recebe a primeira amostra
/// sem atraso, e a remoção do último reader devolve o driver à ociosidade.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn registro_apos_ociosidade_entrega_e_remocao_volta_a_ociosidade() {
    const DOMAIN_LATE: u32 = 208;
    let ds = DataSpace::new(DOMAIN_LATE, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await; // ocioso, sem stream

    let mut stream = Box::pin(ds.stream_tasks());
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = Instant::now();
    ds.write_task_sync(&make_task("tarde-1"))
        .expect("write_task_sync");
    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("primeira amostra em 5 s")
        .expect("stream não terminou");
    assert_eq!(first.task_id, "tarde-1");
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "primeira amostra depois da ociosidade levou {:?}",
        started.elapsed()
    );

    drop(stream);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(ds.shared_waitset().registration_count(), 0);
    let wakeups0 = ds.shared_waitset().driver_wakeups();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        ds.shared_waitset().driver_wakeups() - wakeups0,
        0,
        "driver voltou a girar depois da remoção do último reader"
    );

    ds.shutdown().await.unwrap();
}

/// T-914-13: mais registros disparados do que o buffer de resultados do wait
/// (64 em `wait_async`): os que sobram continuam disparados (a condição é
/// level-triggered) e vêm na volta seguinte. 70 streams recebem a mesma
/// amostra.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn rajada_acima_de_64_registros_entrega_a_todos() {
    const DOMAIN_BURST: u32 = 207;
    const STREAMS: usize = 70;
    let ds = DataSpace::new(DOMAIN_BURST, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let mut streams: Vec<_> = (0..STREAMS).map(|_| Box::pin(ds.stream_tasks())).collect();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(ds.shared_waitset().registration_count(), STREAMS);

    ds.write_task_sync(&make_task("rajada-64"))
        .expect("write_task_sync");
    for (i, s) in streams.iter_mut().enumerate() {
        let t = tokio::time::timeout(Duration::from_secs(10), s.next())
            .await
            .unwrap_or_else(|_| panic!("stream {i} não recebeu em 10 s"))
            .expect("stream não terminou");
        assert_eq!(t.task_id, "rajada-64");
    }

    drop(streams);
    ds.shutdown().await.unwrap();
}

/// P1-5, regime quente: com amostra não lida no reader (consumidor atrás), a
/// condição de leitura fica disparada e `wait_async` volta na hora. O driver
/// pausa em vez de girar — sem a pausa eram ~55 mil wakeups/s (medido).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn backlog_nao_drenado_nao_faz_o_driver_girar() {
    const DOMAIN_BACKLOG: u32 = 111;
    let ds = DataSpace::new(DOMAIN_BACKLOG, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();

    let hold = Box::pin(ds.stream_tasks()); // nunca sondada
    tokio::time::sleep(Duration::from_millis(300)).await;
    for i in 0..50 {
        ds.write_task_sync(&make_task(&format!("spin-{i}")))
            .expect("write_task_sync");
    }
    // Deixa o regime quente instalar (voltas imediatas consecutivas).
    tokio::time::sleep(Duration::from_millis(100)).await;

    let wakeups0 = ds.shared_waitset().driver_wakeups();
    let pauses0 = ds.shared_waitset().driver_hot_pauses();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let wakeups = ds.shared_waitset().driver_wakeups() - wakeups0;
    let pauses = ds.shared_waitset().driver_hot_pauses() - pauses0;

    assert!(pauses > 0, "o regime quente deveria ter sido detectado");
    assert!(
        wakeups < 2_000,
        "driver girou com backlog não drenado: {wakeups} wakeups em 500 ms"
    );

    drop(hold);
    ds.shutdown().await.unwrap();
}

/// P1-5: a pausa do regime quente não pode atrasar um consumidor saudável —
/// enquanto um reader mantém backlog, uma stream drenada recebe a próxima
/// amostra em poucos milissegundos.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_ativa_recebe_enquanto_outra_tem_backlog() {
    const DOMAIN_MIX: u32 = 112;
    let ds = DataSpace::new(DOMAIN_MIX, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();

    let hold = Box::pin(ds.stream_tasks()); // backlog
    let mut active = Box::pin(ds.stream_tasks());
    tokio::time::sleep(Duration::from_millis(300)).await;
    for i in 0..50 {
        ds.write_task_sync(&make_task(&format!("mix-{i}")))
            .expect("write_task_sync");
    }
    // Regime quente instalado por causa do backlog do `hold`.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(ds.shared_waitset().driver_hot_pauses() > 0);

    let started = Instant::now();
    ds.write_task_sync(&make_task("mix-late"))
        .expect("write_task_sync");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut got_late = false;
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout_at(deadline, active.next()).await {
            Ok(Some(t)) if t.task_id == "mix-late" => {
                got_late = true;
                break;
            }
            Ok(Some(_)) => {}
            _ => break,
        }
    }
    let latency = started.elapsed();

    assert!(
        got_late,
        "stream ativa não recebeu a amostra nova com backlog na outra"
    );
    assert!(
        latency < Duration::from_millis(50),
        "atraso na stream ativa com o driver em regime quente: {latency:?}"
    );

    drop(active);
    drop(hold);
    ds.shutdown().await.unwrap();
}

/// T-914-14: um `DataSpace` sem nenhuma `stream_*` que é esquecido
/// (`std::mem::forget`, simulando SIGKILL como em `tests/monitor.rs` e
/// `orchestrator/tests/qos_monitor.rs`) não pode deixar uma thread de
/// `spawn_blocking` presa em `dds_waitset_wait(i64::MAX)` travando o
/// encerramento do runtime Tokio.
#[test]
fn dataspace_esquecido_sem_stream_nao_trava_shutdown_do_runtime() {
    const DOMAIN_FORGET: u32 = 206;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(async {
            let ds = DataSpace::new(DOMAIN_FORGET, DataSpace::STRENGTH_AGENT).unwrap();
            std::mem::forget(ds);
        });
        drop(rt);
        let _ = tx.send(());
    });
    rx.recv_timeout(Duration::from_secs(5))
        .expect("runtime Tokio travou no shutdown por DataSpace sem stream esquecido");
}
