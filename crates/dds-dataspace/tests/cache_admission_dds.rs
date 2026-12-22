//! Admissão sob pressão do cache de tasks com DDS de verdade (fase 914,
//! REQ-914-02; T-914-06).
//!
//! Complementa `tests/cache_admission.rs` (só o cache) e `tests/writer_pool.rs`
//! (proteção: 5.000 PENDING, o excedente é recusado e contado). Aqui o fluxo é
//! contínuo — cada task nasce PENDING e termina —, que é o caso da T01: antes
//! da 914, o cache cheio de terminais recentes recusava toda chave nova.
//!
//! Valida `stream → readback` (toda amostra entregue é legível no instante), o
//! leitor tardio (`TransientLocal`: quem entra depois recebe o histórico) e uma
//! tentativa nova publicada para uma task terminal enquanto o cache está sob
//! pressão. "O que fica no cache" é conferido contra um modelo de referência da
//! política aplicado à ordem em que o DDS EFETIVAMENTE entregou as amostras: a
//! ordem entre instâncias não é garantida pelo transporte, então o teste não
//! parte dela.
//!
//! Domínios 232 (reservado aos testes de integração novos da campanha 914) e
//! 210 (livre no workspace e na lib); só uma execução com DDS por vez na LAN.
//! Um domínio por teste: `cargo
//! test` roda os testes de um binário em paralelo e dois testes no mesmo
//! domínio se enxergam — na primeira rodada da crate inteira as amostras de um
//! entraram no leitor do outro. Rode com:
//! `CYCLONEDDS_STATIC=1 cargo test -p dds-dataspace --features dds --test cache_admission_dds`
#![cfg(feature = "dds")]

use dds_contract::generated::dds_llm_orchestrator::Task;
use dds_dataspace::cache::TopicCaches;
use dds_dataspace::DataSpace;
use futures::StreamExt;
use orch_common::TaskStatus;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Fluxo contínuo e leitor tardio.
const DOMAIN_FLUXO: u32 = 232;
/// Tentativa nova de terminal sob pressão. O maior domínio válido no mapeamento
/// de portas padrão do RTPS é o 232 (`7400 + 250 × 232 = 65 400`; o 233 pediria
/// a porta 65 650 e o participante não chega a ser criado) — por isso não é 233.
const DOMAIN_ALVO: u32 = 210;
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

/// O que a stream entregou, na ordem de entrega — o suficiente para replicar
/// a política de admissão sobre a sequência real.
#[derive(Clone)]
struct Amostra {
    task_id: String,
    status: i32,
    retry_count: u32,
    completed_at_ns: u64,
}

/// Consome o stream até entregar `target` amostras (ou `silencio` sem amostra,
/// ou 240 s no total). Para cada amostra entregue confere o readback: o que o
/// stream entrega tem de estar legível no cache naquele instante — a evicção só
/// acontece dentro do próprio `upsert_task` desta stream, então nada mais pode
/// tirá-la no meio. Devolve (entregues na ordem, entregues mas ilegíveis).
async fn collect<S>(
    stream: &mut std::pin::Pin<Box<S>>,
    caches: &Arc<TopicCaches>,
    target: usize,
    silencio: Duration,
) -> (Vec<Amostra>, usize)
where
    S: futures::Stream<Item = Arc<Task>>,
{
    let mut entregues = Vec::new();
    let mut unreadable = 0usize;
    let deadline = Instant::now() + Duration::from_secs(240);
    while entregues.len() < target && Instant::now() < deadline {
        match tokio::time::timeout(silencio, stream.as_mut().next()).await {
            Ok(Some(t)) => {
                // A amostra entregue é o próprio `Arc` que está no cache; o
                // readback tem de devolver o mesmo conteúdo.
                let back = caches.read_task(&t.task_id);
                match back {
                    Some(cur) if cur.status == t.status && cur.retry_count == t.retry_count => {}
                    _ => unreadable += 1,
                }
                entregues.push(Amostra {
                    task_id: t.task_id.clone(),
                    status: t.status,
                    retry_count: t.retry_count,
                    completed_at_ns: t.completed_at_ns,
                });
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    (entregues, unreadable)
}

/// Modelo de referência da política (REQ-914-02) sobre a sequência entregue:
/// chave que já existe só atualiza o estado; chave nova com o cache no teto tira
/// a terminal mais antiga (`completed_at_ns`, depois `retry_count`) e, sem
/// terminal no cache, é recusada. Devolve (task → estado final, recusadas).
fn politica(cap: usize, entregues: &[Amostra]) -> (BTreeSet<(String, i32)>, usize) {
    let mut cache: Vec<Amostra> = Vec::new();
    let mut recusadas = 0usize;
    for a in entregues {
        if let Some(e) = cache.iter_mut().find(|e| e.task_id == a.task_id) {
            *e = a.clone();
            continue;
        }
        if cache.len() >= cap {
            let mais_antiga = cache
                .iter()
                .enumerate()
                .filter(|(_, e)| TaskStatus::is_terminal_i32(e.status))
                .min_by_key(|(_, e)| (e.completed_at_ns, e.retry_count))
                .map(|(i, _)| i);
            match mais_antiga {
                Some(i) => {
                    cache.swap_remove(i);
                }
                None => {
                    recusadas += 1;
                    continue;
                }
            }
        }
        cache.push(a.clone());
    }
    (
        cache.into_iter().map(|e| (e.task_id, e.status)).collect(),
        recusadas,
    )
}

/// Confere o cache de `caches` contra o modelo aplicado à ordem de entrega
/// real, entre as tasks publicadas (`ids`). Falha listando as primeiras
/// diferenças. Devolve quantas o modelo recusou.
fn conferir_politica(
    caches: &TopicCaches,
    entregues: &[Amostra],
    ids: impl Iterator<Item = String>,
    quem: &str,
) -> usize {
    let (esperado, recusadas) = politica(CAP, entregues);
    let real: BTreeSet<(String, i32)> = ids
        .filter_map(|id| caches.read_task(&id).map(|t| (id, t.status)))
        .collect();
    let a_mais: Vec<_> = real.difference(&esperado).take(8).collect();
    let a_menos: Vec<_> = esperado.difference(&real).take(8).collect();
    assert!(
        a_mais.is_empty() && a_menos.is_empty(),
        "{quem}: o cache não é o que a política dita para a ordem de entrega \
         ({} a mais, {:?}; {} a menos, {:?})",
        real.difference(&esperado).count(),
        a_mais,
        esperado.difference(&real).count(),
        a_menos,
    );
    recusadas
}

/// Posição (0-based) da primeira amostra de `id` na sequência entregue.
fn posicao_primeira(entregues: &[Amostra], id: &str) -> Option<usize> {
    entregues.iter().position(|a| a.task_id == id)
}

async fn settle() {
    // Casamento dos participantes (como em `tests/streams.rs`).
    tokio::time::sleep(Duration::from_millis(2000)).await;
}

/// Fluxo contínuo de 5.000 IDs por DDS (10.000 amostras): tudo é entregue e
/// legível, nada é recusado, o cache fica no teto e o conjunto que fica é
/// exatamente o da política — ativa nunca sai, sai a terminal mais antiga —,
/// qualquer que seja a ordem de entrega. Um leitor que entra depois recebe o
/// histórico (`TransientLocal`) e obedece à mesma política.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_entrega_fluxo_continuo_de_5000_ids_sem_recusa() {
    const N: u64 = 5_000;
    let ids = |n: u64| (0..n).map(|i| format!("fluxo-{i}"));
    let ds_pub = DataSpace::new(DOMAIN_FLUXO, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let ds_sub = DataSpace::new(DOMAIN_FLUXO, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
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

    let (entregues, unreadable) = collect(
        &mut stream,
        &caches,
        2 * N as usize,
        Duration::from_secs(60),
    )
    .await;
    assert_eq!(
        entregues.len(),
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
    let recusadas = conferir_politica(&caches, &entregues, ids(N), "assinante");
    assert_eq!(recusadas, 0, "o modelo também não recusa nada neste fluxo");
    println!(
        "[914] fluxo contínuo: {} amostras publicadas em {:.1?} ({:.0}/s), {} entregues, {} evictadas; \
         ordem de entrega: a primeira amostra de fluxo-0 veio na posição {:?} e a de fluxo-{} na {:?} (de {})",
        2 * N,
        publish,
        (2 * N) as f64 / publish.as_secs_f64(),
        entregues.len(),
        stats.tasks_evicted,
        posicao_primeira(&entregues, "fluxo-0"),
        N - 1,
        posicao_primeira(&entregues, &format!("fluxo-{}", N - 1)),
        entregues.len(),
    );

    // Leitor tardio: entra depois de tudo publicado e recebe o histórico
    // (TransientLocal). A política é a mesma, sobre a ordem de entrega dele.
    let ds_late = DataSpace::new(DOMAIN_FLUXO, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let caches_late = Arc::new(ds_late.caches());
    let mut stream_late = Box::pin(ds_late.stream_tasks());
    let (tarde, tarde_unreadable) = collect(
        &mut stream_late,
        &caches_late,
        usize::MAX,
        Duration::from_secs(10),
    )
    .await;
    assert!(!tarde.is_empty(), "leitor tardio não recebeu o histórico");
    assert!(
        tarde.len() <= 2 * N as usize,
        "leitor tardio recebeu mais do que foi publicado: {}",
        tarde.len()
    );
    assert_eq!(tarde_unreadable, 0);
    assert_eq!(
        caches_late.task_cache_stats().tasks_rejected,
        0,
        "leitor tardio também não recusa"
    );
    assert!(caches_late.task_cache_stats().tasks_len <= CAP);
    conferir_politica(&caches_late, &tarde, ids(N), "leitor tardio");
    println!(
        "[914] leitor tardio: {} amostras históricas, {} tasks no cache",
        tarde.len(),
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
    let ids = || {
        (0..A)
            .map(|i| format!("a-{i}"))
            .chain(std::iter::once("alvo".to_string()))
            .chain((0..B).map(|i| format!("b-{i}")))
    };
    let ds_pub = DataSpace::new(DOMAIN_ALVO, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let ds_sub = DataSpace::new(DOMAIN_ALVO, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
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

    let (entregues, unreadable) =
        collect(&mut stream, &caches, PUBLISHED, Duration::from_secs(60)).await;
    assert_eq!(
        entregues.len(),
        PUBLISHED,
        "amostras entregues != publicadas"
    );
    assert_eq!(unreadable, 0);
    let seen_retry1 = entregues
        .iter()
        .filter(|a| a.task_id == "alvo" && a.status == PENDING && a.retry_count == 1)
        .count();
    assert_eq!(
        seen_retry1, 1,
        "a tentativa nova do alvo tem de ser entregue uma vez"
    );
    let stats = caches.task_cache_stats();
    assert_eq!(stats.tasks_rejected, 0);
    assert!(stats.tasks_len <= CAP);
    conferir_politica(&caches, &entregues, ids(), "assinante");
    let alvo = caches
        .read_task("alvo")
        .expect("a tentativa ativa do alvo não pode ser evictada");
    assert_eq!((alvo.status, alvo.retry_count), (PENDING, 1));

    drop(stream);
    ds_sub.shutdown().await.unwrap();
    ds_pub.shutdown().await.unwrap();
}
