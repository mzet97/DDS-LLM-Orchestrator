//! Admissão sob pressão do cache de tasks com DDS de verdade (fase 914,
//! REQ-914-02; T-914-06).
//!
//! Complementa `tests/cache_admission.rs` (só o cache) e `tests/writer_pool.rs`
//! (proteção: 5.000 PENDING, o excedente é recusado e contado). Aqui o fluxo é
//! contínuo — cada task nasce PENDING e termina —, que é o caso da T01: antes
//! da 914, o cache cheio de terminais recentes recusava toda chave nova.
//!
//! Valida `stream → readback` (toda amostra entregue é legível no instante), o
//! leitor tardio (`TransientLocal`: quem entra depois recebe o histórico e
//! mantém as terminais mais recentes) e uma tentativa nova publicada para uma
//! task terminal enquanto o cache está sob pressão.
//!
//! Domínio 232 (reservado aos testes de integração novos da campanha 914; só
//! uma execução com DDS por vez na LAN). Rode com:
//! `CYCLONEDDS_STATIC=1 cargo test -p dds-dataspace --features dds --test cache_admission_dds -- --test-threads=1`
#![cfg(feature = "dds")]

use dds_contract::generated::dds_llm_orchestrator::Task;
use dds_dataspace::DataSpace;
use futures::StreamExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DOMAIN: u32 = 232;
/// `MAX_TASKS_IN_CACHE` (cache.rs), espelhado como nos outros testes.
const CAP: usize = 2048;
const PENDING: i32 = 0;
const DONE: i32 = 3;

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}

fn task(id: &str, status: i32, completed_at_ns: u64, retry_count: u32) -> Task {
    Task {
        task_id: id.into(),
        client_id: "cache-admission-dds".into(),
        assigned_agent: if status >= 1 {
            "agent-01".into()
        } else {
            String::new()
        },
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
        assigned_at_ns: if status >= 1 { 2 } else { 0 },
        started_at_ns: if status >= 2 { 3 } else { 0 },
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

/// Consome o stream até entregar `target` amostras (ou 60 s sem amostra). Para
/// cada amostra entregue confere o readback: o que o stream entrega tem de
/// estar legível no cache naquele instante — a evicção só acontece dentro do
/// próprio `upsert_task` desta stream, então nada mais pode tirá-la no meio.
/// Devolve (entregues, entregues mas ilegíveis, amostras vistas por `on_task`).
async fn collect<S>(
    stream: &mut std::pin::Pin<Box<S>>,
    caches: &Arc<dds_dataspace::cache::TopicCaches>,
    target: usize,
    mut on_task: impl FnMut(&Task),
) -> (usize, usize)
where
    S: futures::Stream<Item = Arc<Task>>,
{
    let mut delivered = 0usize;
    let mut unreadable = 0usize;
    let deadline = Instant::now() + Duration::from_secs(240);
    while delivered < target && Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_secs(60), stream.as_mut().next()).await {
            Ok(Some(t)) => {
                // A amostra entregue é o próprio `Arc` que está no cache; o
                // readback tem de devolver o mesmo conteúdo.
                let back = caches.read_task(&t.task_id);
                match back {
                    Some(cur) if cur.status == t.status && cur.retry_count == t.retry_count => {}
                    _ => unreadable += 1,
                }
                on_task(t.as_ref());
                delivered += 1;
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    (delivered, unreadable)
}

async fn settle() {
    // Casamento dos participantes (como em `tests/streams.rs`).
    tokio::time::sleep(Duration::from_millis(2000)).await;
}

/// Fluxo contínuo de 5.000 IDs por DDS (10.000 amostras): tudo é entregue e
/// legível, nada é recusado, o cache fica no teto com as mais recentes, e um
/// leitor que entra depois recebe o histórico e mantém a última task.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_entrega_fluxo_continuo_de_5000_ids_sem_recusa() {
    const N: u64 = 5_000;
    let ds_pub = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let ds_sub = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let caches = Arc::new(ds_sub.caches());
    let mut stream = Box::pin(ds_sub.stream_tasks());
    settle().await;

    let t0 = Instant::now();
    for i in 0..N {
        let id = format!("fluxo-{i}");
        ds_pub.write_task_sync(&task(&id, PENDING, 0, 0)).unwrap();
        ds_pub
            .write_task_sync(&task(&id, DONE, now_ns() + i, 0))
            .unwrap();
    }
    let publish = t0.elapsed();

    let (delivered, unreadable) = collect(&mut stream, &caches, 2 * N as usize, |_| {}).await;
    assert_eq!(
        delivered,
        2 * N as usize,
        "amostras entregues != publicadas"
    );
    assert_eq!(
        unreadable, 0,
        "amostra entregue e não legível (stream → readback)"
    );
    let stats = caches.task_cache_stats();
    assert_eq!(stats.tasks_rejected, 0, "fluxo contínuo não pode recusar");
    assert_eq!(caches.cache_rejections(), 0);
    assert_eq!(caches.output_bytes_rejected(), 0);
    assert_eq!(stats.tasks_len, CAP, "o teto de memória continua valendo");
    assert!(stats.tasks_evicted as usize >= N as usize - CAP);
    assert!(caches.read_task("fluxo-0").is_none(), "a mais antiga saiu");
    let last = caches
        .read_task(&format!("fluxo-{}", N - 1))
        .expect("a última fica");
    assert_eq!(last.status, DONE);
    println!(
        "[914] fluxo contínuo: {} amostras publicadas em {:.1?} ({:.0}/s), {} entregues, {} evictadas",
        2 * N,
        publish,
        (2 * N) as f64 / publish.as_secs_f64(),
        delivered,
        stats.tasks_evicted
    );

    // Leitor tardio: entra depois de tudo publicado e recebe o histórico
    // (TransientLocal). Fica com as terminais mais recentes, não com as antigas.
    let ds_late = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let caches_late = Arc::new(ds_late.caches());
    let mut stream_late = Box::pin(ds_late.stream_tasks());
    let (late_delivered, late_unreadable) =
        collect(&mut stream_late, &caches_late, usize::MAX, |_| {}).await;
    assert!(late_delivered > 0, "leitor tardio não recebeu o histórico");
    assert!(
        late_delivered <= 2 * N as usize,
        "leitor tardio recebeu mais do que foi publicado: {late_delivered}"
    );
    assert_eq!(late_unreadable, 0);
    assert_eq!(
        caches_late.task_cache_stats().tasks_rejected,
        0,
        "leitor tardio também não recusa"
    );
    assert!(caches_late.task_cache_stats().tasks_len <= CAP);
    let last_late = caches_late
        .read_task(&format!("fluxo-{}", N - 1))
        .expect("a última task fica no leitor tardio");
    assert_eq!(last_late.status, DONE);
    println!(
        "[914] leitor tardio: {late_delivered} amostras históricas, {} tasks no cache",
        caches_late.task_cache_stats().tasks_len
    );

    drop(stream);
    drop(stream_late);
    ds_sub.shutdown().await.unwrap();
    ds_late.shutdown().await.unwrap();
    ds_pub.shutdown().await.unwrap();
}

/// Uma tentativa nova (retry 1, PENDING) é publicada para uma task terminal e,
/// em seguida, chega pressão de 3.000 tasks novas. A tentativa ativa não sai
/// com a evicção e o assinante a entrega.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tentativa_nova_de_terminal_sob_pressao_fica_ativa() {
    const A: u64 = 2_040;
    const B: u64 = 3_000;
    // 2 amostras por task + a reativação do alvo.
    const PUBLISHED: usize = (2 * (A + B) + 1 + 2) as usize;
    let ds_pub = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let ds_sub = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let caches = Arc::new(ds_sub.caches());
    let mut stream = Box::pin(ds_sub.stream_tasks());
    settle().await;

    for i in 0..A {
        let id = format!("a-{i}");
        ds_pub.write_task_sync(&task(&id, PENDING, 0, 0)).unwrap();
        ds_pub
            .write_task_sync(&task(&id, DONE, now_ns() + i, 0))
            .unwrap();
    }
    ds_pub
        .write_task_sync(&task("alvo", PENDING, 0, 0))
        .unwrap();
    ds_pub
        .write_task_sync(&task("alvo", DONE, now_ns(), 0))
        .unwrap();
    ds_pub
        .write_task_sync(&task("alvo", PENDING, 0, 1))
        .unwrap();
    for i in 0..B {
        let id = format!("b-{i}");
        ds_pub.write_task_sync(&task(&id, PENDING, 0, 0)).unwrap();
        ds_pub
            .write_task_sync(&task(&id, DONE, now_ns() + 10_000 + i, 0))
            .unwrap();
    }

    let seen_retry1 = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&seen_retry1);
    let (delivered, unreadable) = collect(&mut stream, &caches, PUBLISHED, move |t| {
        if t.task_id == "alvo" && t.retry_count == 1 {
            seen.fetch_add(1, Ordering::SeqCst);
        }
    })
    .await;
    assert_eq!(delivered, PUBLISHED, "amostras entregues != publicadas");
    assert_eq!(unreadable, 0);
    assert_eq!(
        seen_retry1.load(Ordering::SeqCst),
        1,
        "a tentativa nova do alvo tem de ser entregue uma vez"
    );
    let stats = caches.task_cache_stats();
    assert_eq!(stats.tasks_rejected, 0);
    assert!(stats.tasks_len <= CAP);
    let alvo = caches
        .read_task("alvo")
        .expect("a tentativa ativa do alvo não pode ser evictada");
    assert_eq!((alvo.status, alvo.retry_count), (PENDING, 1));

    drop(stream);
    ds_sub.shutdown().await.unwrap();
    ds_pub.shutdown().await.unwrap();
}
