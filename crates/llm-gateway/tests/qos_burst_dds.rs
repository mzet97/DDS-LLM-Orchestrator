//! T08 (T-914-18): Validação real de QoS do `llm-gateway` sobre CycloneDDS com
//! provedor HTTP falso local (zero chamadas pagas).
//!
//! Exercita:
//! 1. `LlmGatewayDds` + `OpenRouterCloudProvider` reais apontados para servidor
//!    HTTP loopback (`127.0.0.1:0`) com o perfil atual (`profiles::llm()` =
//!    KeepLast(10) em Request/Error; `profiles::llm_result()` = KeepLast(256)),
//!    varrendo rajadas de 10, 32, 64 e 128 requisições;
//! 2. Varredura controlada recriando entidades DDS por política imutável
//!    (`atual_kl10_tl`, `cand_kl64_volatile`, `cand_kl128_volatile`,
//!    `cand_kl128_tl_ds128`) para leitor rápido, leitor atrasado (200 ms) e
//!    ingresso tardio (replay / risco de reexecução indevida), medindo IDs
//!    recebidos, respostas, erros, hits HTTP, replay e VmRSS.
//!
//! Rode com:
//! `CYCLONEDDS_STATIC=1 cargo test -p llm-gateway --features dds --test qos_burst_dds -- --test-threads=1 --nocapture`
#![cfg(feature = "dds")]

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cyclonedds::{
    DataReader, DataWriter, DomainParticipant, Durability, History, Publisher, Qos, QosBuilder,
    Reliability, Subscriber, Topic,
};
use dds_contract::cloud_inference::dds_llm_cloud_v2::{
    CloudInferenceError, CloudInferenceRequest, CloudInferenceResult,
};
use dds_contract::cloud_inference_topics;
use dds_contract::generated::dds_llm_orchestrator::SecurityPolicySnapshot;
use dds_contract::topics;
use dds_dataspace::qos::profiles;
use llm_gateway::cloud_service::{CloudGatewayConfig, CloudGatewayService};
use llm_gateway::dds::LlmGatewayDds;
use llm_gateway::failover::CircuitBreakerConfig;
use llm_gateway::providers::OpenRouterCloudProvider;
use openrouter::{Budget, OpenRouterClient, OpenRouterConfig};
use policy_engine::DistributedPolicy;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}

fn current_rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse::<u64>().ok())
        })
        .unwrap_or(0)
}

/// Servidor HTTP loopback mínimo que responde `POST /v1/chat/completions` com
/// payload JSON compatível com OpenRouter, contando cada hit recebido.
struct MockHttpServer {
    base_url: String,
    hits: Arc<AtomicU64>,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for MockHttpServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl MockHttpServer {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicU64::new(0));
        let hits_srv = Arc::clone(&hits);

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let hits_req = Arc::clone(&hits_srv);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let mut read_total = 0usize;
                    // Lê cabeçalhos + corpo até Content-Length ou pausa curta.
                    let deadline = Instant::now() + Duration::from_secs(2);
                    loop {
                        let Ok(Ok(n)) = tokio::time::timeout(
                            Duration::from_millis(200),
                            sock.read(&mut buf[read_total..]),
                        )
                        .await
                        else {
                            break;
                        };
                        if n == 0 {
                            break;
                        }
                        read_total += n;
                        if let Some(pos) =
                            buf[..read_total].windows(4).position(|w| w == b"\r\n\r\n")
                        {
                            let hdr = String::from_utf8_lossy(&buf[..pos]);
                            let content_len = hdr
                                .lines()
                                .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
                                .and_then(|l| l.split(':').nth(1))
                                .and_then(|v| v.trim().parse::<usize>().ok())
                                .unwrap_or(0);
                            if read_total >= pos + 4 + content_len {
                                break;
                            }
                        }
                        if read_total == buf.len() || Instant::now() >= deadline {
                            break;
                        }
                    }
                    let seq = hits_req.fetch_add(1, Ordering::Relaxed) + 1;
                    let body = serde_json::json!({
                        "id": format!("gen-mock-{seq}"),
                        "model": "mock/local-loopback",
                        "choices": [{
                            "index": 0,
                            "message": {"role": "assistant", "content": format!("ok-{seq}")},
                            "finish_reason": "stop"
                        }],
                        "usage": {
                            "prompt_tokens": 8,
                            "completion_tokens": 4,
                            "total_tokens": 12,
                            "cost": 0.0
                        }
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });

        Self {
            base_url: format!("http://127.0.0.1:{port}/v1"),
            hits,
            handle,
        }
    }
}

fn allow_all_policy_snapshot() -> SecurityPolicySnapshot {
    let policy_json = serde_json::json!({
        "version": 1,
        "rules": {
            "llm_inference": {
                "allowed_agents": ["t08"],
                "agent_policies": {
                    "t08": {
                        "allowed_security_levels": ["PUBLIC"],
                        "allowed_providers": ["openrouter"],
                        "max_tokens_per_request": 4096,
                        "max_temperature": 1.0
                    }
                },
                "default_action": "DENY"
            },
            "security_routing": {
                "PUBLIC": { "allowed_providers": ["openrouter"] }
            }
        }
    })
    .to_string();

    SecurityPolicySnapshot {
        policy_id: "default".into(),
        version: 1,
        policy_json,
        published_by: "t08-test".into(),
        timestamp_ns: now_ns(),
    }
}

fn make_cloud_req(id: &str) -> CloudInferenceRequest {
    CloudInferenceRequest {
        request_id: id.to_string(),
        task_id: id.to_string(),
        workflow_id: "t08-wf".into(),
        agent_id: "t08-agent".into(),
        model_name: "mock/local-loopback".into(),
        messages_json: r#"[{"role":"user","content":"ping"}]"#.into(),
        tools_json: String::new(),
        tool_choice: String::new(),
        temperature: 0.1, // > 0 desliga cache do gateway para medir transporte real
        max_tokens: 32,
        stream: false,
        lenient_truncation: true,
        security_level: 0,
        provider_constraint: "CLOUD_ONLY".into(),
        created_at_ns: now_ns(),
    }
}

fn make_service(base_url: &str) -> Arc<CloudGatewayService> {
    let or_cfg = OpenRouterConfig {
        base_url: base_url.to_string(),
        live_requests_enabled: true,
        max_concurrent: 128,
        max_retries: 0,
        reserve_microusd_per_call: 0,
        ..OpenRouterConfig::default().with_timeout(Duration::from_secs(10))
    };
    let client =
        OpenRouterClient::with_key(or_cfg, Budget::new(1_000_000), "mock-loopback-key".into())
            .expect("OpenRouterClient loopback");
    let provider = Arc::new(OpenRouterCloudProvider::new(client));
    let policy = Arc::new(DistributedPolicy::default());
    let gw_cfg = CloudGatewayConfig {
        gateway_id: "t08-gw".into(),
        num_workers: 128,
        rate_limit_rps: 10_000,
        cache_size: 0,
        circuit_breaker: CircuitBreakerConfig::default(),
    };
    Arc::new(CloudGatewayService::new(gw_cfg, provider, policy))
}

fn build_request_qos(depth: i32, transient_local: bool, with_durability_service: bool) -> Qos {
    let mut b = QosBuilder::new()
        .reliability(Reliability::Reliable, 10_000_000_000)
        .durability(if transient_local {
            Durability::TransientLocal
        } else {
            Durability::Volatile
        })
        .history(History::KeepLast(depth))
        .resource_limits(depth, 1, depth);
    if with_durability_service {
        b = b.durability_service(History::KeepLast(depth), depth, 1, depth);
    }
    b.build().expect("request QoS")
}

/// Ensaio 1: `LlmGatewayDds` real + `OpenRouterCloudProvider` real apontado para
/// servidor HTTP loopback (`127.0.0.1`), sob a QoS atual (`profiles::llm()` =
/// KeepLast(10) para Request/Error e `profiles::llm_result()` = KeepLast(256)).
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t08_gateway_real_com_http_falso_e_qos_atual() {
    let domain = 216u32;
    let mock_http = MockHttpServer::start().await;
    let svc = make_service(&mock_http.base_url);
    let gw = LlmGatewayDds::new(domain, Arc::clone(&svc)).expect("LlmGatewayDds");
    let gw_handle = tokio::spawn(async move {
        let _ = gw.run(Duration::from_secs(60)).await;
    });

    let p = DomainParticipant::new(domain).unwrap();
    let pub_ = Publisher::new(&p).unwrap();
    let sub_ = Subscriber::new(&p).unwrap();

    let q_pol = profiles::security_snapshot().unwrap();
    let q_llm = profiles::cloud_request().unwrap();
    let q_res = profiles::llm_result().unwrap();

    let pol_topic = Topic::<SecurityPolicySnapshot>::with_qos(
        &p,
        topics::SECURITY_POLICY_SNAPSHOT,
        Some(&q_pol),
    )
    .unwrap();
    let req_topic = Topic::<CloudInferenceRequest>::with_qos(
        &p,
        cloud_inference_topics::CLOUD_REQUEST,
        Some(&q_llm),
    )
    .unwrap();
    let res_topic = Topic::<CloudInferenceResult>::with_qos(
        &p,
        cloud_inference_topics::CLOUD_RESULT,
        Some(&q_res),
    )
    .unwrap();
    let err_topic = Topic::<CloudInferenceError>::with_qos(
        &p,
        cloud_inference_topics::CLOUD_ERROR,
        Some(&q_llm),
    )
    .unwrap();

    let pol_writer = DataWriter::with_qos(&pub_, &pol_topic, Some(&q_pol)).unwrap();
    let req_writer = DataWriter::with_qos(&pub_, &req_topic, Some(&q_llm)).unwrap();
    let res_reader = DataReader::with_qos(&sub_, &res_topic, Some(&q_res)).unwrap();
    let err_reader = DataReader::with_qos(&sub_, &err_topic, Some(&q_llm)).unwrap();

    tokio::time::sleep(Duration::from_millis(1200)).await;
    pol_writer.write(&allow_all_policy_snapshot()).unwrap();

    let ready_deadline = Instant::now() + Duration::from_secs(5);
    while !svc.status().ready {
        assert!(Instant::now() < ready_deadline, "gateway nao ficou ready");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    println!("\n[T08-REAL-GW] LlmGatewayDds + OpenRouterCloudProvider -> HTTP loopback (profiles::cloud_request KeepLast=256 Volatile, llm_result KeepLast=256)");
    println!("| burst | sent | http_hits | res_ok | errs | missing | rss_kb |");
    println!("|---:|---:|---:|---:|---:|---:|---:|");

    for burst in [10usize, 32, 64, 128, 256] {
        let hits_before = mock_http.hits.load(Ordering::Relaxed);
        let prefix = format!("gw-b{burst}");
        for i in 0..burst {
            req_writer
                .write(&make_cloud_req(&format!("{prefix}-{i}")))
                .unwrap();
        }

        let mut ok_ids: HashSet<String> = HashSet::new();
        let mut err_ids: HashSet<String> = HashSet::new();
        let wait_deadline = Instant::now() + Duration::from_secs(4);
        while ok_ids.len() + err_ids.len() < burst && Instant::now() < wait_deadline {
            if let Ok(samples) = res_reader.take() {
                for s in samples {
                    if s.request_id.starts_with(&prefix) && s.is_final {
                        ok_ids.insert(s.request_id);
                    }
                }
            }
            if let Ok(errs) = err_reader.take() {
                for e in errs {
                    if e.request_id.starts_with(&prefix) {
                        err_ids.insert(e.request_id);
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        let hits_delta = mock_http.hits.load(Ordering::Relaxed) - hits_before;
        let missing = burst.saturating_sub(ok_ids.len() + err_ids.len());
        println!(
            "| {burst} | {burst} | {hits_delta} | {} | {} | {missing} | {} |",
            ok_ids.len(),
            err_ids.len(),
            current_rss_kb()
        );
        assert_eq!(
            ok_ids.len(),
            burst,
            "rajada de {burst} deve entregar {burst}/{burst} no perfil cloud_request KeepLast(256)+Volatile"
        );
        assert_eq!(err_ids.len(), 0);
    }

    gw_handle.abort();
}

/// Ensaio 2: varredura controlada de políticas QoS imutáveis (recriando entidades
/// DDS por política em domínio próprio), cobrindo leitor rápido, leitor atrasado
/// (200 ms) e ingresso tardio (replay / risco de reexecução indevida).
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn t08_varredura_qos_rajadas_leitor_atrasado_e_ingresso_tardio() {
    struct Candidate {
        name: &'static str,
        domain: u32,
        depth: i32,
        transient_local: bool,
        durability_service: bool,
    }

    let candidates = [
        Candidate {
            name: "atual_kl10_tl",
            domain: 217,
            depth: 10,
            transient_local: true,
            durability_service: false,
        },
        Candidate {
            name: "cand_kl64_volatile",
            domain: 218,
            depth: 64,
            transient_local: false,
            durability_service: false,
        },
        Candidate {
            name: "cand_kl128_volatile",
            domain: 219,
            depth: 128,
            transient_local: false,
            durability_service: false,
        },
        Candidate {
            name: "cand_kl128_tl_ds128",
            domain: 220,
            depth: 128,
            transient_local: true,
            durability_service: true,
        },
    ];

    let mock_http = MockHttpServer::start().await;
    let svc = make_service(&mock_http.base_url);
    svc.policy()
        .ingest_snapshot(&allow_all_policy_snapshot())
        .unwrap();

    println!("\n[T08-SWEEP] Varredura QoS de LLM.CloudRequest (entidades recriadas por politica)");
    println!("| candidato | modo | burst | sent | req_rx | res_ok | errs | http_hits | late_replay | rss_kb |");
    println!("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|");

    for cand in &candidates {
        let q_req = build_request_qos(cand.depth, cand.transient_local, cand.durability_service);
        let q_res = profiles::llm_result().unwrap();

        let p_client = DomainParticipant::new(cand.domain).unwrap();
        let pub_c = Publisher::new(&p_client).unwrap();
        let sub_c = Subscriber::new(&p_client).unwrap();
        let t_req_c = Topic::<CloudInferenceRequest>::with_qos(
            &p_client,
            cloud_inference_topics::CLOUD_REQUEST,
            Some(&q_req),
        )
        .unwrap();
        let t_res_c = Topic::<CloudInferenceResult>::with_qos(
            &p_client,
            cloud_inference_topics::CLOUD_RESULT,
            Some(&q_res),
        )
        .unwrap();
        let req_writer = DataWriter::with_qos(&pub_c, &t_req_c, Some(&q_req)).unwrap();
        let res_reader = DataReader::with_qos(&sub_c, &t_res_c, Some(&q_res)).unwrap();

        let p_gw = DomainParticipant::new(cand.domain).unwrap();
        let pub_g = Publisher::new(&p_gw).unwrap();
        let sub_g = Subscriber::new(&p_gw).unwrap();
        let t_req_g = Topic::<CloudInferenceRequest>::with_qos(
            &p_gw,
            cloud_inference_topics::CLOUD_REQUEST,
            Some(&q_req),
        )
        .unwrap();
        let t_res_g = Topic::<CloudInferenceResult>::with_qos(
            &p_gw,
            cloud_inference_topics::CLOUD_RESULT,
            Some(&q_res),
        )
        .unwrap();
        let req_reader = DataReader::with_qos(&sub_g, &t_req_g, Some(&q_req)).unwrap();
        let res_writer = Arc::new(DataWriter::with_qos(&pub_g, &t_res_g, Some(&q_res)).unwrap());

        tokio::time::sleep(Duration::from_millis(1200)).await;

        for (mode, pause_ms) in [("fast", 0u64), ("delayed_200ms", 200u64)] {
            for burst in [10usize, 32, 64, 128] {
                let hits_before = mock_http.hits.load(Ordering::Relaxed);
                let prefix = format!("{}-{mode}-b{burst}", cand.name);
                for i in 0..burst {
                    req_writer
                        .write(&make_cloud_req(&format!("{prefix}-{i}")))
                        .unwrap();
                }
                if pause_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(pause_ms)).await;
                }

                // Drena o reader do gateway e executa no CloudGatewayService -> HTTP loopback.
                let mut rx_ids: HashSet<String> = HashSet::new();
                let mut rx_reqs: Vec<CloudInferenceRequest> = Vec::new();
                let drain_deadline = Instant::now() + Duration::from_millis(800);
                while rx_ids.len() < burst && Instant::now() < drain_deadline {
                    if let Ok(samples) = req_reader.take() {
                        for s in samples {
                            if s.request_id.starts_with(&prefix)
                                && rx_ids.insert(s.request_id.clone())
                            {
                                rx_reqs.push(s);
                            }
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }

                let mut errs = 0usize;
                let mut futs = Vec::with_capacity(rx_reqs.len());
                for req in rx_reqs {
                    let s = Arc::clone(&svc);
                    let rw = Arc::clone(&res_writer);
                    futs.push(tokio::spawn(async move {
                        s.handle_request(&req, &mut |chunk| {
                            rw.write(&chunk).map_err(|e| e.to_string())
                        })
                        .await
                        .is_err()
                    }));
                }
                for f in futs {
                    if f.await.unwrap_or(true) {
                        errs += 1;
                    }
                }

                let mut ok_ids: HashSet<String> = HashSet::new();
                let res_deadline = Instant::now() + Duration::from_secs(2);
                while ok_ids.len() < rx_ids.len() && Instant::now() < res_deadline {
                    if let Ok(samples) = res_reader.take() {
                        for s in samples {
                            if s.request_id.starts_with(&prefix) && s.is_final {
                                ok_ids.insert(s.request_id);
                            }
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }

                let hits_delta = mock_http.hits.load(Ordering::Relaxed) - hits_before;
                println!(
                    "| {} | {} | {burst} | {burst} | {} | {} | {errs} | {hits_delta} | - | {} |",
                    cand.name,
                    mode,
                    rx_ids.len(),
                    ok_ids.len(),
                    current_rss_kb()
                );

                // Asserções-chave da prova:
                if cand.name == "atual_kl10_tl" && mode == "delayed_200ms" && burst == 128 {
                    assert!(
                        rx_ids.len() <= 10,
                        "KeepLast(10) com leitor atrasado nao deveria reter mais que 10: {}",
                        rx_ids.len()
                    );
                }
                if cand.name == "cand_kl128_volatile" {
                    assert_eq!(
                        rx_ids.len(),
                        burst,
                        "cand_kl128_volatile ({mode}) perdeu pedidos em burst={burst}"
                    );
                    assert_eq!(ok_ids.len(), burst);
                    assert_eq!(errs, 0);
                }
            }
        }

        // Ingresso tardio (simula restart de gateway enquanto writer ainda existe):
        let late_prefix = format!("{}-late", cand.name);
        for i in 0..16usize {
            req_writer
                .write(&make_cloud_req(&format!("{late_prefix}-{i}")))
                .unwrap();
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        // Drena pelo reader antigo (já consumido).
        let _ = req_reader.take();

        // Novo reader entra DEPOIS dos 16 pedidos terem sido publicados e consumidos.
        let p_late = DomainParticipant::new(cand.domain).unwrap();
        let sub_late = Subscriber::new(&p_late).unwrap();
        let t_req_late = Topic::<CloudInferenceRequest>::with_qos(
            &p_late,
            cloud_inference_topics::CLOUD_REQUEST,
            Some(&q_req),
        )
        .unwrap();
        let late_reader = DataReader::with_qos(&sub_late, &t_req_late, Some(&q_req)).unwrap();
        tokio::time::sleep(Duration::from_millis(800)).await;

        let mut replayed: HashSet<String> = HashSet::new();
        if let Ok(samples) = late_reader.take() {
            for s in samples {
                if s.request_id.starts_with(&late_prefix) {
                    replayed.insert(s.request_id);
                }
            }
        }
        println!(
            "| {} | late_joiner | 16 | 16 | - | - | 0 | 0 | {} | {} |",
            cand.name,
            replayed.len(),
            current_rss_kb()
        );
        if !cand.transient_local {
            assert_eq!(
                replayed.len(),
                0,
                "Volatile nao deve causar replay/reexecucao em ingresso tardio"
            );
        } else if cand.durability_service {
            assert_eq!(
                replayed.len(),
                16,
                "TransientLocal+DS(128) reenvia os 16 pedidos a um gateway tardio"
            );
        }
    }
}
