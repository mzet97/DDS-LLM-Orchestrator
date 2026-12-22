//! Ciclo de vida do agente (P2 do review de 2026-12-18): `run_until` retorna
//! no sinal de desligamento, espera as tentativas em curso pela carência e
//! OBSERVA o pânico numa tentativa de claim (antes: `JoinHandle` descartado).
//!
//! Rode com: `CYCLONEDDS_STATIC=1 cargo test -p agent --features dds -- --test-threads=1`
#![cfg(feature = "dds")]

use agent::claim::Specialization;
use agent::dds::AgentDds;
use agent::engine::{Chunk, Engine, EngineError, InferRequest};
use agent::AgentConfig;
use dds_contract::generated::dds_llm_orchestrator::Task;
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::DataSpace;
use std::pin::Pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Domínio DDS isolado desta suíte.
const DOMAIN: u32 = 124;

/// Tempo para a descoberta entre o publisher e o agente (mesma ordem de
/// grandeza do "settle" dos outros testes E2E do crate).
const SETTLE: Duration = Duration::from_millis(1500);

type ChunkStream = Pin<Box<dyn futures_core::Stream<Item = Result<Chunk, EngineError>> + Send>>;

fn make_task(id: &str) -> Task {
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    Task {
        task_id: id.into(),
        client_id: "shutdown-client".into(),
        assigned_agent: String::new(),
        target_agent: String::new(),
        model_required: 0,
        model_name: "qwen".into(),
        messages_json: r#"[{"role":"user","content":"oi"}]"#.into(),
        temperature: 0.7,
        max_tokens: 16,
        stream: true,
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

fn agent_config(id: &str) -> AgentConfig {
    AgentConfig {
        agent_id: id.into(),
        hostname: "testhost".into(),
        model: "qwen".into(),
        specialization: Specialization::Text,
        slots: 2,
        dds_domain: DOMAIN,
        target_agent_prefix: String::new(),
    }
}

/// Engine que entra em pânico na primeira sondagem do stream.
struct PanicOnFirstPoll;

impl Engine for PanicOnFirstPoll {
    fn infer_stream(&self, _req: InferRequest) -> ChunkStream {
        Box::pin(futures_util::stream::poll_fn(
            |_| -> Poll<Option<Result<Chunk, EngineError>>> {
                panic!("pânico de teste no engine")
            },
        ))
    }
}

/// Engine que nunca produz nada (inferência que não termina).
struct HangForever;

impl Engine for HangForever {
    fn infer_stream(&self, _req: InferRequest) -> ChunkStream {
        Box::pin(futures_util::stream::poll_fn(
            |_| -> Poll<Option<Result<Chunk, EngineError>>> { Poll::Pending },
        ))
    }
}

/// Sobe o laço de claims com um sinal controlado pelo teste (`fired`).
fn spawn_run_until<E: Engine + 'static>(
    runtime: &Arc<AgentDds>,
    engine: E,
) -> (
    tokio::task::JoinHandle<anyhow::Result<agent::dds::ShutdownReport>>,
    tokio::sync::oneshot::Sender<()>,
) {
    let (signal, fired) = tokio::sync::oneshot::channel();
    let runtime = Arc::clone(runtime);
    let run = tokio::spawn(async move {
        runtime
            .run_until(Arc::new(engine), async move {
                let _ = fired.await;
            })
            .await
    });
    (run, signal)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_until_retorna_no_sinal_sem_nada_em_curso() {
    let runtime = Arc::new(AgentDds::new(agent_config("shutdown-idle")).unwrap());
    let started = std::time::Instant::now();
    let report = tokio::time::timeout(
        Duration::from_secs(10),
        Arc::clone(&runtime).run_until(
            Arc::new(agent::engine::MockEngine::new("chunk", 3, 10)),
            async {
                tokio::time::sleep(Duration::from_millis(300)).await;
            },
        ),
    )
    .await
    .expect("run_until não retornou no sinal")
    .unwrap();
    assert!(
        started.elapsed() >= Duration::from_millis(300),
        "retornou antes do sinal"
    );
    assert_eq!(
        (report.finished, report.panicked, report.aborted),
        (0, 0, 0)
    );
    drop(runtime);
}

/// Antes: o `JoinHandle` da tentativa era descartado e o pânico sumia.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn panico_na_tentativa_de_claim_e_observado() {
    let orq = DataSpace::new(DOMAIN, DataSpace::STRENGTH_CLIENT).unwrap();
    let runtime = Arc::new(AgentDds::new(agent_config("shutdown-panic")).unwrap());
    let (run, signal) = spawn_run_until(&runtime, PanicOnFirstPoll);
    tokio::time::sleep(SETTLE).await;

    orq.write_task(make_task("shutdown-task-panic"))
        .await
        .unwrap();
    // Claim + confirmação + primeira sondagem do engine (pânico).
    tokio::time::sleep(Duration::from_millis(4000)).await;

    signal.send(()).expect("o laço de claims ainda roda");
    let report = tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .expect("run_until não encerrou")
        .unwrap()
        .unwrap();
    assert_eq!(
        report.panicked, 1,
        "o pânico da tentativa não foi observado: {report:?}"
    );
    assert_eq!((report.finished, report.aborted), (0, 0), "{report:?}");
    orq.shutdown().await.unwrap();
    // O `DataSpace` do agente é do runtime; cai com o último `Arc`.
    drop(runtime);
}

/// Tentativa em curso no sinal: esperada até a carência, depois abortada — e
/// contada como abortada (não como terminada nem como pânico).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tentativa_em_curso_e_abortada_no_fim_da_carencia() {
    let orq = DataSpace::new(DOMAIN, DataSpace::STRENGTH_CLIENT).unwrap();
    let runtime = Arc::new(
        AgentDds::new(agent_config("shutdown-hang"))
            .unwrap()
            .with_shutdown_grace(Duration::from_millis(600)),
    );
    let (run, signal) = spawn_run_until(&runtime, HangForever);
    tokio::time::sleep(SETTLE).await;

    orq.write_task(make_task("shutdown-task-hang"))
        .await
        .unwrap();
    // Claim + confirmação; a inferência fica presa para sempre.
    tokio::time::sleep(Duration::from_millis(4000)).await;

    signal.send(()).expect("o laço de claims ainda roda");
    let wait_started = std::time::Instant::now();
    let report = tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .expect("run_until não encerrou")
        .unwrap()
        .unwrap();
    assert_eq!(
        (report.finished, report.panicked, report.aborted),
        (0, 0, 1),
        "{report:?}"
    );
    assert!(
        report.waited >= Duration::from_millis(500),
        "não esperou a carência antes de abortar: {report:?}"
    );
    assert!(
        wait_started.elapsed() < Duration::from_secs(5),
        "a carência não foi respeitada: {:?}",
        wait_started.elapsed()
    );
    orq.shutdown().await.unwrap();
    // O `DataSpace` do agente é do runtime; cai com o último `Arc`.
    drop(runtime);
}

/// Todas as vagas ocupadas por tentativas que não terminam e um claim na fila
/// esperando vaga: o sinal precisa mesmo assim chegar ao dreno. Esperar a
/// vaga dentro do ramo do `recv` (onde o sinal não é sondado) prendia o
/// desligamento até um 2º sinal — a carência nunca era aplicada.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claim_esperando_vaga_nao_segura_o_desligamento() {
    let orq = DataSpace::new(DOMAIN, DataSpace::STRENGTH_CLIENT).unwrap();
    let mut cfg = agent_config("shutdown-queued");
    cfg.slots = 1;
    let runtime = Arc::new(
        AgentDds::new(cfg)
            .unwrap()
            .with_shutdown_grace(Duration::from_millis(600)),
    );
    let (run, signal) = spawn_run_until(&runtime, HangForever);
    tokio::time::sleep(SETTLE).await;

    // 1ª task fica com a única vaga — e não termina nunca.
    orq.write_task(make_task("shutdown-task-occupy"))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(4000)).await;
    // 2ª task: sem vaga, fica com o despachante.
    orq.write_task(make_task("shutdown-task-queued"))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(4000)).await;

    signal.send(()).expect("o laço de claims ainda roda");
    let wait_started = std::time::Instant::now();
    let report = tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .expect("run_until não encerrou: o despachante ficou preso esperando vaga")
        .unwrap()
        .unwrap();
    assert_eq!(
        (report.finished, report.panicked, report.aborted),
        (0, 0, 1),
        "{report:?}"
    );
    assert!(
        wait_started.elapsed() < Duration::from_secs(5),
        "a carência não foi respeitada: {:?}",
        wait_started.elapsed()
    );
    // A task que esperava a vaga não foi reivindicada depois do sinal. Lida
    // do mesh (RHC do reader), não do cache local do `DataSpace` de teste.
    let queued = orq
        .read_task_mesh("shutdown-task-queued")
        .expect("falha ao ler o mesh")
        .expect("a task que esperava a vaga sumiu do mesh");
    assert_eq!(
        queued.status, 0,
        "a task da fila foi reivindicada: {queued:?}"
    );
    orq.shutdown().await.unwrap();
    // O `DataSpace` do agente é do runtime; cai com o último `Arc`.
    drop(runtime);
}
