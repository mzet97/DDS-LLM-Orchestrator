//! P1-7 (review de 2026-12-18): a leitura do estado arbitrado do mesh devolve a
//! versão mais recente da task e converte só essa amostra.
//!
//! Rode com: `CYCLONEDDS_STATIC=1 cargo test -p dds-dataspace --features dds -- --test-threads=1`
#![cfg(feature = "dds")]

use dds_contract::generated::dds_llm_orchestrator::Task;
use dds_dataspace::DataSpace;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Fora das faixas que os outros testes deste crate usam.
const DOMAIN: u32 = 88;

fn make_task(id: &str, status: i32, retry_count: u32) -> Task {
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    Task {
        task_id: id.into(),
        client_id: "mesh".into(),
        assigned_agent: String::new(),
        target_agent: String::new(),
        model_required: 0,
        model_name: "qwen3.5-0.8b".into(),
        messages_json: "[]".into(),
        temperature: 0.7,
        max_tokens: 32,
        stream: false,
        status,
        priority: 5,
        created_at_ns: now_ns,
        assigned_at_ns: 0,
        started_at_ns: 0,
        completed_at_ns: 0,
        deadline_ns: now_ns + 60_000_000_000,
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

/// Espera o match local assentar, como faz o `lifecycle`.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(1200)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mesh_read_returns_the_newest_version_of_the_task() {
    let ds = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).expect("DataSpace sobe");
    settle().await;

    for (status, retry_count) in [(0, 0), (1, 0), (2, 1)] {
        ds.write_task_sync(&make_task("mesh-newest", status, retry_count))
            .expect("write");
    }

    // Cada leitura devolve a versão mais recente que chegou. O que importa:
    // nenhuma volta devolve uma versão antiga, e a última volta devolve a
    // terceira.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    while seen.last() != Some(&(2, 1)) {
        if let Some(task) = ds.read_task_mesh("mesh-newest").expect("leitura do mesh") {
            seen.push((task.status, task.retry_count));
        }
        assert!(
            Instant::now() < deadline,
            "a terceira versão não chegou ao mesh: {seen:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let mut newest = 0;
    for (status, _) in &seen {
        assert!(
            *status >= newest,
            "uma versão antiga depois de uma nova: {seen:?}"
        );
        newest = *status;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mesh_read_returns_the_current_state_as_many_times_as_asked() {
    let ds = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).expect("DataSpace sobe");
    settle().await;
    ds.write_task_sync(&make_task("mesh-state", 3, 0))
        .expect("write");

    let deadline = Instant::now() + Duration::from_secs(10);
    let first = loop {
        if let Some(task) = ds.read_task_mesh("mesh-state").expect("leitura do mesh") {
            break (task.status, task.retry_count, task.created_at_ns);
        }
        assert!(Instant::now() < deadline, "a task não chegou ao mesh");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };

    // Sem amostra nova, a mesma leitura devolve a mesma task de novo, quantas
    // vezes for chamada: `read_instance` lê qualquer estado de amostra no
    // CycloneDDS, e a última do histórico da instância é o estado corrente. A
    // confirmação de ownership (T-203) depende disso -- a leitura não pode
    // virar "só o que ainda não foi lido".
    for _ in 0..3 {
        let task = ds
            .read_task_mesh("mesh-state")
            .expect("leitura do mesh")
            .expect("o estado corrente, de novo");
        assert_eq!((task.status, task.retry_count, task.created_at_ns), first);
    }

    // Uma versão nova toma o lugar da corrente, e também pode ser relida.
    ds.write_task_sync(&make_task("mesh-state", 4, 1))
        .expect("write");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match ds.read_task_mesh("mesh-state").expect("leitura do mesh") {
            Some(task) if task.status == 4 => {
                assert_eq!(task.retry_count, 1);
                break;
            }
            _ => {}
        }
        assert!(
            Instant::now() < deadline,
            "a segunda versão não chegou ao mesh"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let task = ds
        .read_task_mesh("mesh-state")
        .expect("leitura do mesh")
        .expect("a segunda versão, de novo");
    assert_eq!((task.status, task.retry_count), (4, 1));
}

#[test]
fn not_alive_mask_matches_cyclonedds_sys_constants() {
    let expected = cyclonedds_rust_sys::DDS_ANY_SAMPLE_STATE
        | cyclonedds_rust_sys::DDS_ANY_VIEW_STATE
        | cyclonedds_rust_sys::DDS_NOT_ALIVE_DISPOSED_INSTANCE_STATE
        | cyclonedds_rust_sys::DDS_NOT_ALIVE_NO_WRITERS_INSTANCE_STATE;
    assert_eq!(dds_dataspace::NOT_ALIVE_INSTANCE_MASK, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn purge_not_alive_frees_disposed_but_preserves_alive() {
    let ds = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).expect("DataSpace sobe");
    settle().await;
    ds.write_task_sync(&make_task("mesh-alive", 1, 0))
        .expect("write alive");
    ds.write_task_sync(&make_task("mesh-dead", 3, 0))
        .expect("write dead");

    let deadline = Instant::now() + Duration::from_secs(10);
    while ds.read_task_mesh("mesh-dead").unwrap().is_none()
        || ds.read_task_mesh("mesh-alive").unwrap().is_none()
    {
        assert!(Instant::now() < deadline, "amostras nao chegaram ao mesh");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    ds.dispose_task_sync("mesh-dead").expect("dispose dead");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut purged_total = 0usize;
    while purged_total == 0 && Instant::now() < deadline {
        let (t_purged, _) = ds.purge_not_alive_mesh_instances();
        purged_total += t_purged;
        if purged_total == 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    assert!(purged_total >= 1, "instancia morta deve ser purgada");
    assert!(
        ds.read_task_mesh("mesh-dead").unwrap().is_none(),
        "instancia morta purgada nao deve permanecer no tasks_reader"
    );
    let alive = ds
        .read_task_mesh("mesh-alive")
        .unwrap()
        .expect("instancia ALIVE jamais pode ser removida pelo purge NOT_ALIVE");
    assert_eq!(alive.status, 1);
}
