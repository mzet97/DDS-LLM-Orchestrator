//! Testes sintéticos sem DDS do instrumento de medição (T06 / T-914-15 & T-914-16).
//!
//! Valida contadores separados sem dupla contagem, classificação mutuamente
//! exclusiva de desfechos, `instrument_version` com compatibilidade retroativa
//! de JSONL antigo, rastreamento de tempos/tentativas em streaming (E5) e
//! resolução de braços de QoS (E4).

use std::sync::Arc;
use std::time::{Duration, Instant};

use benchmarks::{
    classify_client_error, format_requested_qos, resolve_arm_decider, DeliveryOutcome, E2Observe,
    E4Arrival, QoSMetrics, RequestRecord, RequestStatus, StatusBusCounters, StreamTimingTracker,
    TaskEventBus, INSTRUMENT_VERSION,
};
use client::ClientError;
use dds_contract::attempt::seq_base;
use dds_contract::generated::dds_llm_orchestrator::Task;
use futures::StreamExt;

fn synthetic_task(id: &str, status: i32) -> Arc<Task> {
    Arc::new(Task {
        task_id: id.to_string(),
        status,
        ..Task::default()
    })
}

/// T-914-15: com eventos sintéticos de contagem conhecida, `TaskEventBus`
/// separa exatamente `read = routed + no_subscriber + box_full + box_closed`,
/// e consumir a caixa soma apenas `consumed` — zero dupla contagem em `read`.
#[tokio::test]
async fn task_event_bus_contadores_exatos_sem_dupla_contagem() {
    let counters = Arc::new(StatusBusCounters::default());
    let bus = TaskEventBus::new(2, Arc::clone(&counters));

    let mut rx_a = bus.subscribe("task-a");
    let rx_b = bus.subscribe("task-b");
    drop(rx_b); // receptor fechado, mas assinatura ainda no mapa -> BoxClosed

    // 1. Sem assinante (2 amostras)
    assert_eq!(
        bus.deliver(&synthetic_task("task-unknown", 0)),
        DeliveryOutcome::NoSubscriber
    );
    assert_eq!(
        bus.deliver(&synthetic_task("task-unknown", 3)),
        DeliveryOutcome::NoSubscriber
    );

    // 2. Caixa de task-a (cap = 2): 2 roteadas + 1 cheia
    assert_eq!(
        bus.deliver(&synthetic_task("task-a", 1)),
        DeliveryOutcome::Routed
    );
    assert_eq!(
        bus.deliver(&synthetic_task("task-a", 2)),
        DeliveryOutcome::Routed
    );
    assert_eq!(
        bus.deliver(&synthetic_task("task-a", 3)),
        DeliveryOutcome::BoxFull
    );

    // 3. Caixa fechada de task-b (1 amostra)
    assert_eq!(
        bus.deliver(&synthetic_task("task-b", 3)),
        DeliveryOutcome::BoxClosed
    );

    // Consumir as 2 amostras roteadas de task-a (simula submit_observed_shared em RoutedBus).
    for _ in 0..2 {
        let item = rx_a.next().await.expect("amostra roteada");
        assert_eq!(item.task_id, "task-a");
        counters.record_bus_consumed();
    }

    bus.unsubscribe("task-a");
    bus.unsubscribe("task-b");

    // Após unsubscribe, outra amostra de task-a é NoSubscriber (não BoxClosed).
    assert_eq!(
        bus.deliver(&synthetic_task("task-a", 3)),
        DeliveryOutcome::NoSubscriber
    );

    let snap = bus.snapshot();
    assert_eq!(snap.read, 7, "exatamente 7 amostras entregues ao bus");
    assert_eq!(snap.routed, 2);
    assert_eq!(snap.consumed, 2, "consumo nao pode inflar read");
    assert_eq!(snap.no_subscriber, 3);
    assert_eq!(snap.box_full, 1);
    assert_eq!(snap.box_closed, 1);
    assert_eq!(
        snap.read,
        snap.routed + snap.no_subscriber + snap.box_full + snap.box_closed,
        "particao exata dos eventos lidos"
    );
}

/// T-914-15: modo DirectReader (`per-worker`) conta 1 leitura + 1 consumo por
/// amostra sem passar pelo barramento (`routed == 0`).
#[test]
fn direct_reader_conta_uma_vez_sem_roteamento() {
    let counters = StatusBusCounters::default();
    for _ in 0..10 {
        counters.record_direct_sample();
    }
    let snap = counters.snapshot();
    assert_eq!(snap.read, 10);
    assert_eq!(snap.consumed, 10);
    assert_eq!(snap.routed, 0);
    assert_eq!(snap.no_subscriber, 0);
    assert_eq!(snap.box_full, 0);
    assert_eq!(snap.box_closed, 0);
}

/// T-914-15: cada variante de `ClientError` mapeia para uma categoria
/// mutuamente exclusiva de `RequestStatus`.
#[test]
fn classificacao_mutuamente_exclusiva_de_desfechos() {
    assert_eq!(
        classify_client_error(&ClientError::Timeout("t1".into())),
        RequestStatus::Timeout
    );
    assert_eq!(
        classify_client_error(&ClientError::EventChannelClosed("Tasks")),
        RequestStatus::StreamEnded
    );
    assert_eq!(
        classify_client_error(&ClientError::IncompleteStream {
            task_id: "t1".into(),
            expected: 1,
            got: 2,
        }),
        RequestStatus::StreamEnded
    );
    assert_eq!(
        classify_client_error(&ClientError::DdsError("boom".into())),
        RequestStatus::DdsError
    );
    assert_eq!(
        classify_client_error(&ClientError::EventPumpInit("Tasks")),
        RequestStatus::DdsError
    );
    assert_eq!(
        classify_client_error(&ClientError::RuntimeUnavailable),
        RequestStatus::DdsError
    );
    assert_eq!(
        classify_client_error(&ClientError::EventLagged {
            topic: "Tasks",
            skipped: 12,
        }),
        RequestStatus::Rejected
    );
    assert_eq!(
        classify_client_error(&ClientError::TaskFailed("DEADLINE_EXCEEDED".into())),
        RequestStatus::Error
    );
    assert_eq!(
        classify_client_error(&ClientError::HttpStatus {
            status: 503,
            body: "busy".into(),
        }),
        RequestStatus::Error
    );
}

/// T-914-15: JSONL legado (sem `instrument_version`, sem `qos_*`, sem
/// `arrival_lag_ms`, com `ttft_ms`/`itl_mean_ms`) continua legível com
/// `instrument_version == 0`, e os novos status serializam em snake_case.
#[test]
fn jsonl_antigo_legivel_e_instrument_version_presente() {
    let legacy_line = r#"{"trace_id":"old-1","experiment_id":"e2_rust","run_id":"r0","test_id":"e2","protocol":"dds","agent_id":"a1","model_name":"qwen","qos_arm":"nfcm","prompt_input_tokens_estimated":12,"max_output_tokens":50,"started_at_ns":1000,"finished_at_ns":5000,"status":"ok","load_level":"closed","target_rps":0.0,"replication_idx":0,"warmup":false,"latency_ms":4.0,"ttft_ms":1.5,"itl_mean_ms":0.5,"n_chunks":3}"#;
    let parsed: RequestRecord = serde_json::from_str(legacy_line).expect("JSONL antigo legivel");
    assert_eq!(parsed.instrument_version, 0);
    assert_eq!(parsed.status, RequestStatus::Ok);
    assert_eq!(parsed.qos_requested, None);
    assert_eq!(parsed.qos_applied, None);
    assert_eq!(parsed.qos_effective, None);
    assert_eq!(parsed.arrival_lag_ms, None);
    assert_eq!(parsed.queue_depth, None);
    assert_eq!(parsed.terminal_retry_count, None);
    assert_eq!(parsed.ttfc_ms, Some(1.5));
    assert_eq!(parsed.icl_mean_ms, Some(0.5));

    // Novos status mutuamente exclusivos fazem roundtrip.
    for st in [
        RequestStatus::Ok,
        RequestStatus::Error,
        RequestStatus::Timeout,
        RequestStatus::StreamEnded,
        RequestStatus::DdsError,
        RequestStatus::Rejected,
        RequestStatus::Cancelled,
        RequestStatus::NotRun,
    ] {
        let mut rec = parsed.clone();
        rec.instrument_version = INSTRUMENT_VERSION;
        rec.status = st;
        let line = serde_json::to_string(&rec).unwrap();
        assert!(line.contains(&format!("\"instrument_version\":{INSTRUMENT_VERSION}")));
        let back: RequestRecord = serde_json::from_str(&line).unwrap();
        assert_eq!(back.status, st);
        assert_eq!(back.instrument_version, INSTRUMENT_VERSION);
    }
}

/// T-914-16 (E5): `StreamTimingTracker` atribui `finished_at_ns` ao chunk final
/// da tentativa vencedora, e descarta parciais/finais de tentativas superadas
/// por retry para não contaminar `ttfc_ms`, `icl_mean_ms` nem `n_chunks`.
#[test]
fn e5_stream_timing_tracker_isola_tentativa_vencedora_e_finished_at_ns() {
    let t0 = Instant::now();
    let start_ns = 1_000_000_000u64;
    let mut tracker = StreamTimingTracker::new(t0);

    // Tentativa 0 emite 2 chunks (incluindo um is_final prematuro/superado) aos 10 ms e 20 ms.
    let base0 = seq_base(0);
    tracker.observe_chunk(
        base0,
        false,
        t0 + Duration::from_millis(10),
        start_ns + 10_000_000,
    );
    tracker.observe_chunk(
        base0 + 1,
        true,
        t0 + Duration::from_millis(20),
        start_ns + 20_000_000,
    );

    // Tentativa 1 (retry) assume aos 100 ms, emite 3 chunks com passo de 25 ms (100, 125, 150).
    let base1 = seq_base(1);
    tracker.observe_chunk(
        base1,
        false,
        t0 + Duration::from_millis(100),
        start_ns + 100_000_000,
    );
    // Chunk atrasado da tentativa 0 chegando fora de ordem deve ser ignorado.
    tracker.observe_chunk(
        base0 + 2,
        false,
        t0 + Duration::from_millis(110),
        start_ns + 110_000_000,
    );
    tracker.observe_chunk(
        base1 + 1,
        false,
        t0 + Duration::from_millis(125),
        start_ns + 125_000_000,
    );
    tracker.observe_chunk(
        base1 + 2,
        true,
        t0 + Duration::from_millis(150),
        start_ns + 150_000_000,
    );

    // O stream encerra depois da validação terminal aos 165 ms.
    let summary = tracker.finish(
        false,
        t0 + Duration::from_millis(165),
        start_ns + 165_000_000,
    );

    assert!(summary.ended_final);
    assert_eq!(summary.terminal_retry_count, Some(1));
    assert_eq!(summary.n_chunks, 3, "so os 3 chunks da tentativa 1");
    assert_eq!(
        summary.superseded_chunks, 3,
        "2 chunks antigos + 1 atrasado"
    );
    assert_eq!(
        summary.finished_at_ns,
        start_ns + 150_000_000,
        "finished_at_ns deve apontar para o chunk is_final da tentativa 1"
    );
    assert!((summary.latency_ms - 150.0).abs() < 1e-6);
    assert!((summary.ttfc_ms.unwrap() - 100.0).abs() < 1e-6);
    assert!(
        (summary.icl_mean_ms.unwrap() - 25.0).abs() < 1e-6,
        "ICL medio puro da tentativa 1 = 25 ms, sem gap de 80 ms do retry"
    );

    // Em caso de erro terminal (ex.: IncompleteStream aos 165 ms), finished_at_ns usa o evento de erro.
    let err_summary = tracker.finish(
        true,
        t0 + Duration::from_millis(165),
        start_ns + 165_000_000,
    );
    assert_eq!(err_summary.finished_at_ns, start_ns + 165_000_000);
    assert!((err_summary.latency_ms - 165.0).abs() < 1e-6);
}

/// T-914-16: defaults do driver inalterados + todos os braços de E4 resolvem
/// para decisores reais e produzem QoS solicitada bem formada.
#[test]
fn defaults_e_resolucao_de_bracos_e4() {
    assert_eq!(E2Observe::default(), E2Observe::Status);
    assert_eq!(E4Arrival::default(), E4Arrival::Serialized);
    assert_eq!(E2Observe::parse("status"), Some(E2Observe::Status));
    assert_eq!(E2Observe::parse("stream"), Some(E2Observe::Stream));
    assert_eq!(E2Observe::parse("invalido"), None);
    assert_eq!(E4Arrival::parse("serialized"), Some(E4Arrival::Serialized));
    assert_eq!(E4Arrival::parse("open"), Some(E4Arrival::Open));
    assert_eq!(E4Arrival::parse("invalido"), None);

    for arm in [
        "static",
        "zadeh",
        "fcm",
        "fcm-dhl",
        "nfcm",
        "fixed_rules",
        "mamdani",
        "ucb1",
        "sw_ucb",
        "QoS_LowCost",
        "QoS_Balanced",
        "QoS_Critical",
        "QoS_Failover",
        "QoS_StreamLike",
    ] {
        let decider = resolve_arm_decider(arm).unwrap_or_else(|e| panic!("arm {arm}: {e}"));
        let decision = decider.decide(&QoSMetrics::default());
        let name = benchmarks::profile_name_of(&decision.profile);
        let req = format_requested_qos(name).unwrap();
        assert!(req.contains(&format!("profile={name}")));
        assert!(req.contains("tprio="));
    }

    assert!(resolve_arm_decider("braco-inexistente").is_err());
}
