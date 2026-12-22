//! Teste de integração DDS (loopback): driver publica tasks, agente real
//! (com `MockEngine`) processa, e o driver grava o JSONL por cenário.
//!
//! Cobre os três padrões de carga: Open (E4), Closed (OP1) e Priority (E3).
//!
//! Rode com:
//! `CYCLONEDDS_STATIC=1 cargo test -p benchmarks --features dds -- --test-threads=1`
#![cfg(feature = "dds")]

use agent::claim::Specialization;
use agent::dds::AgentDds;
use agent::engine::MockEngine;
use agent::AgentConfig;
use benchmarks::{
    get_scenario, BenchmarkDriver, DriverConfig, E2Observe, E4Arrival, TasksReader,
    INSTRUMENT_VERSION,
};
use std::sync::Arc;
use std::time::Duration;

const DOMAIN: u32 = 103;

async fn spawn_agent(id: &str) -> Arc<AgentDds> {
    spawn_agent_on(id, DOMAIN, 2, 5).await
}

async fn spawn_agent_on(id: &str, domain: u32, chunks: u32, delay_ms: u64) -> Arc<AgentDds> {
    let config = AgentConfig {
        agent_id: id.into(),
        hostname: "testhost".into(),
        model: "qwen".into(),
        specialization: Specialization::Text,
        slots: 8,
        dds_domain: domain,
        target_agent_prefix: String::new(),
    };
    let runtime = Arc::new(AgentDds::new(config).unwrap());
    let engine = Arc::new(MockEngine::new("chunk", chunks, delay_ms));
    let r = Arc::clone(&runtime);
    tokio::spawn(async move { r.run(engine).await });
    runtime
}

fn cfg(out_dir: std::path::PathBuf, duration_s: f64, seed: u64) -> DriverConfig {
    DriverConfig {
        domain: DOMAIN,
        duration_s,
        seed,
        out_dir,
        model_name: "qwen".into(),
        qos_arm: "nfcm".into(),
        workers: 2,
        timeout_ms: 15_000,
        tasks_reader: TasksReader::PerWorker,
        ..DriverConfig::default()
    }
}

fn count_jsonl(path: &std::path::Path) -> (usize, usize) {
    let content = std::fs::read_to_string(path).unwrap();
    let mut total = 0;
    let mut ok = 0;
    for line in content.trim().lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        total += 1;
        if v["status"] == "ok" {
            ok += 1;
        }
    }
    (total, ok)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn driver_open_loop_publica_e_coleta() {
    let _agent = spawn_agent("bench-agent-open").await;
    tokio::time::sleep(Duration::from_millis(2500)).await; // settle

    let dir = tempfile::tempdir().unwrap();
    let scenario = get_scenario("E4").unwrap().clone();
    let driver = BenchmarkDriver::new(cfg(dir.path().to_path_buf(), 4.0, 42), scenario).unwrap();
    let summary = driver.run().await.unwrap();

    assert!(summary.submitted >= 3, "submitted={}", summary.submitted);
    assert!(
        summary.ok >= 3,
        "ok={} errors={} timeouts={}",
        summary.ok,
        summary.errors,
        summary.timeouts
    );
    let (total, ok) = count_jsonl(&summary.out_file);
    assert_eq!(total as u64, summary.ok + summary.errors + summary.timeouts);
    assert_eq!(ok as u64, summary.ok);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn driver_closed_loop_workers_concorrentes() {
    let _agent = spawn_agent("bench-agent-closed").await;
    tokio::time::sleep(Duration::from_millis(2500)).await;

    let dir = tempfile::tempdir().unwrap();
    let scenario = get_scenario("OP1").unwrap().clone();
    // workers=2 (>0) sobrescreve a grade do cenário com um único nível —
    // sem override, o driver itera a grade declarada (REQ/T-820-13).
    let driver = BenchmarkDriver::new(cfg(dir.path().to_path_buf(), 3.0, 7), scenario).unwrap();
    let summary = driver.run().await.unwrap();

    // 2 workers × 3 s: throughput do MockEngine é alto — esperamos dezenas.
    assert!(
        summary.submitted >= 10,
        "submitted={} ok={} errors={} timeouts={}",
        summary.submitted,
        summary.ok,
        summary.errors,
        summary.timeouts
    );
    assert!(summary.ok >= 10, "ok={}", summary.ok);

    // Override de workers vira um único nível, taggeado em todos os registros.
    assert_eq!(summary.concurrency_levels, [2]);
    let content = std::fs::read_to_string(&summary.out_file).unwrap();
    for line in content.trim().lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(v["concurrency"], 2, "registro sem tag de concorrência");
    }
}

/// P1-13 (review de 2026-12-18): `--tasks-reader shared` — UM stream de
/// status para a corrida, com demux por `task_id`. O desfecho tem que ser o
/// mesmo do modo por worker: nenhum terminal se perde no demux.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn driver_closed_loop_tasks_reader_shared() {
    let _agent = spawn_agent("bench-agent-shared").await;
    tokio::time::sleep(Duration::from_millis(2500)).await;

    let dir = tempfile::tempdir().unwrap();
    let scenario = get_scenario("OP1").unwrap().clone();
    let mut config = cfg(dir.path().to_path_buf(), 3.0, 7);
    config.workers = 4;
    config.tasks_reader = TasksReader::Shared;
    let driver = BenchmarkDriver::new(config, scenario).unwrap();
    let summary = driver.run().await.unwrap();

    assert!(
        summary.submitted >= 10,
        "submitted={} ok={} errors={} timeouts={}",
        summary.submitted,
        summary.ok,
        summary.errors,
        summary.timeouts
    );
    assert_eq!(
        summary.timeouts, 0,
        "terminal perdido no demux vira timeout falso"
    );
    assert!(
        summary.errors < summary.submitted / 10,
        "errors={} de {}",
        summary.errors,
        summary.submitted
    );
    assert_eq!(summary.concurrency_levels, [4]);
    assert!(
        summary.status_samples > 0,
        "o driver não leu nenhuma amostra de status"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn driver_priority_marca_background_e_injecoes() {
    let _agent = spawn_agent("bench-agent-prio").await;
    tokio::time::sleep(Duration::from_millis(2500)).await;

    let dir = tempfile::tempdir().unwrap();
    let scenario = get_scenario("E3").unwrap().clone();
    let driver = BenchmarkDriver::new(cfg(dir.path().to_path_buf(), 4.0, 11), scenario).unwrap();
    let summary = driver.run().await.unwrap();

    assert!(summary.submitted >= 5, "submitted={}", summary.submitted);
    let content = std::fs::read_to_string(&summary.out_file).unwrap();
    let mut bg = 0;
    let mut high = 0;
    for line in content.trim().lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        match v["load_level"].as_str().unwrap() {
            "background_normal" => bg += 1,
            "injection_high" => high += 1,
            other => panic!("load_level inesperado: {other}"),
        }
    }
    assert!(bg >= 3, "background={bg}");
    assert!(high >= 3, "injeções HIGH={high}");
}

/// T-914-15: modo `shared` sem dupla contagem em `status_samples`, partição
/// exata do barramento e exposição dos pumps internos do cliente.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t06_shared_sem_dupla_contagem_e_particao_exata() {
    let domain = 224;
    let _agent = spawn_agent_on("t06-shared-agent", domain, 2, 5).await;
    tokio::time::sleep(Duration::from_millis(2000)).await;

    let dir = tempfile::tempdir().unwrap();
    let scenario = get_scenario("OP1").unwrap().clone();
    let mut config = cfg(dir.path().to_path_buf(), 2.0, 7);
    config.domain = domain;
    config.workers = 2;
    config.tasks_reader = TasksReader::Shared;

    let driver = BenchmarkDriver::new(config, scenario).unwrap();
    let summary = driver.run().await.unwrap();

    assert!(summary.ok >= 10, "ok={}", summary.ok);
    assert_eq!(summary.status_samples, summary.status_samples_read);
    assert_eq!(
        summary.status_samples_read,
        summary.status_samples_routed
            + summary.status_no_subscriber
            + summary.status_box_full
            + summary.status_box_closed,
        "particao exata do barramento de status"
    );
    assert!(
        summary.status_samples_consumed <= summary.status_samples_routed,
        "consumed={} > routed={}",
        summary.status_samples_consumed,
        summary.status_samples_routed
    );
    let per_task = summary.status_samples_read as f64 / summary.submitted as f64;
    assert!(
        per_task <= 5.0,
        "dupla contagem em shared: read={} submitted={} ({per_task:.2}/task)",
        summary.status_samples_read,
        summary.submitted
    );
    assert!(summary.client_internal_tasks_pumped > 0);
    assert!(summary.client_internal_outputs_pumped > 0);
}

/// T-914-16: E2 com `--e2-observe stream` observa todos os chunks de saída.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t06_e2_observe_stream_coleta_saida_completa() {
    let domain = 225;
    let _agent = spawn_agent_on("t06-e2-stream-agent", domain, 3, 10).await;
    tokio::time::sleep(Duration::from_millis(2000)).await;

    let dir = tempfile::tempdir().unwrap();
    let scenario = get_scenario("OP1").unwrap().clone();
    let mut config = cfg(dir.path().to_path_buf(), 2.0, 7);
    config.domain = domain;
    config.workers = 2;
    config.e2_observe = E2Observe::Stream;

    let driver = BenchmarkDriver::new(config, scenario).unwrap();
    let summary = driver.run().await.unwrap();
    assert!(summary.ok >= 4, "ok={}", summary.ok);

    let content = std::fs::read_to_string(&summary.out_file).unwrap();
    let mut checked = 0usize;
    for line in content.trim().lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(v["instrument_version"], INSTRUMENT_VERSION);
        if v["status"] == "ok" {
            assert_eq!(v["n_chunks"], 3);
            assert!(v["ttfc_ms"].as_f64().unwrap_or(0.0) > 0.0);
            assert!(v["icl_mean_ms"].as_f64().unwrap_or(0.0) >= 0.0);
            assert_eq!(v["terminal_retry_count"], 0);
            checked += 1;
        }
    }
    assert!(checked >= 4);
}

/// T-914-16: E4 aplica `--arm` ao writer de `Tasks`, preserva `strength=10`,
/// registra QoS solicitada/aplicada/efetiva e executa chegadas abertas.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t06_e4_arm_aplica_qos_efetiva_e_chegadas_abertas() {
    let domain = 226;
    let _agent = spawn_agent_on("t06-e4-open-agent", domain, 2, 5).await;
    tokio::time::sleep(Duration::from_millis(2000)).await;

    let dir = tempfile::tempdir().unwrap();
    let scenario = get_scenario("E4").unwrap().clone();
    let mut config = cfg(dir.path().to_path_buf(), 2.0, 7);
    config.domain = domain;
    config.qos_arm = "QoS_Critical".into();
    config.e4_arrival = E4Arrival::Open;
    config.e4_max_inflight = 8;

    let driver = BenchmarkDriver::new(config, scenario).unwrap();
    let summary = driver.run().await.unwrap();
    assert!(summary.ok >= 3, "ok={}", summary.ok);
    assert_eq!(summary.qos_set_failures, 0);

    let content = std::fs::read_to_string(&summary.out_file).unwrap();
    let first: serde_json::Value = serde_json::from_str(content.lines().next().unwrap()).unwrap();
    assert_eq!(first["instrument_version"], INSTRUMENT_VERSION);
    assert!(first["qos_requested"]
        .as_str()
        .unwrap()
        .contains("profile=QoS_Critical"));
    assert!(first["qos_applied"]
        .as_str()
        .unwrap()
        .contains("online_tprio=2"));
    let eff = first["qos_effective"].as_str().unwrap();
    assert!(eff.contains("tprio=2"), "tprio nao chegou ao writer: {eff}");
    assert!(
        eff.contains("strength=10"),
        "ownership nao preservado: {eff}"
    );
    assert!(first["arrival_lag_ms"].as_f64().is_some());
    assert!(first["queue_depth"].as_u64().unwrap_or(0) >= 1);
}

/// T-914-16: E5 atribui `finished_at_ns` ao evento terminal real (não ao
/// instante de submissão) e grava `instrument_version`.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t06_e5_finished_at_ns_reflete_evento_terminal() {
    let domain = 227;
    let _agent = spawn_agent_on("t06-e5-agent", domain, 3, 25).await;
    tokio::time::sleep(Duration::from_millis(2000)).await;

    let dir = tempfile::tempdir().unwrap();
    let scenario = get_scenario("E5").unwrap().clone();
    let mut config = cfg(dir.path().to_path_buf(), 2.0, 7);
    config.domain = domain;

    let driver = BenchmarkDriver::new(config, scenario).unwrap();
    let summary = driver.run().await.unwrap();
    assert!(summary.ok >= 1, "ok={}", summary.ok);

    let content = std::fs::read_to_string(&summary.out_file).unwrap();
    let first: serde_json::Value = serde_json::from_str(content.lines().next().unwrap()).unwrap();
    assert_eq!(first["instrument_version"], INSTRUMENT_VERSION);
    let started = first["started_at_ns"].as_u64().unwrap();
    let finished = first["finished_at_ns"].as_u64().unwrap();
    let wall_ms = finished.saturating_sub(started) as f64 / 1_000_000.0;
    let lat_ms = first["latency_ms"].as_f64().unwrap();
    assert!(
        wall_ms >= lat_ms * 0.5,
        "finished_at_ns incoerente: wall_ms={wall_ms:.3}ms vs latency_ms={lat_ms:.3}ms"
    );
    assert_eq!(first["n_chunks"], 3);
    assert!(first["ttfc_ms"].as_f64().unwrap() > 0.0);
    assert!(first["icl_mean_ms"].as_f64().unwrap() > 0.0);
}
