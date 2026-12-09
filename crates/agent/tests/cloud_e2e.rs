//! M4/M9 — smoke DDS real com OpenRouter **mockado em loopback**:
//! `Task` -> agente Rust (`CloudEngine`) -> servidor SSE local -> `TaskOutput`
//! -> `DONE`, com telemetria e custo conferidos.
//!
//! Zero rede externa, zero inferência paga, zero llama-server e zero Python.
//! Rode com:
//! `CYCLONEDDS_STATIC=1 cargo test -p agent --features dds --test cloud_e2e -- --test-threads=1`
#![cfg(feature = "dds")]

use agent::claim::Specialization;
use agent::dds::AgentDds;
use agent::engine_cloud::CloudEngine;
use agent::AgentConfig;
use dds_contract::generated::dds_llm_orchestrator::Task;
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::DataSpace;
use futures_util::StreamExt;
use openrouter::{Budget, OpenRouterClient, OpenRouterConfig};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Domínio isolado (≤232) — não colide com o e2e legado (90).
const DOMAIN: u32 = 91;
const MODEL: &str = "deepseek/deepseek-v4.1-flash-1017";

/// Servidor SSE local que finge ser o OpenRouter (loopback).
async fn fake_openrouter(body: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let body = body.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                let _ = socket.read(&mut buf).await;
                let head = format!(
                    "HTTP/1.1 200 X\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
                let _ = socket.flush().await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn make_task(id: &str) -> Task {
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    Task {
        task_id: id.into(),
        client_id: "cloud-e2e-client".into(),
        assigned_agent: String::new(),
        target_agent: String::new(),
        model_required: 0,
        model_name: MODEL.into(),
        messages_json: r#"[{"role":"user","content":"oi"}]"#.into(),
        temperature: 0.1,
        max_tokens: 64,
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

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn cloud_agent_completes_task_over_dds_with_mocked_openrouter() {
    // Stream SSE do "provedor": dois chunks, finish_reason e usage com custo.
    let body = concat!(
        "data: {\"id\":\"gen-cloud-1\",\"model\":\"deepseek/deepseek-v4.1-flash-1017\",\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\n",
        "data: {\"id\":\"gen-cloud-1\",\"model\":\"deepseek/deepseek-v4.1-flash-1017\",\"choices\":[{\"delta\":{\"content\":\"b\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":7,\"total_tokens\":18,\"cost\":0.0005}}\n\n",
        "data: [DONE]\n\n"
    )
    .to_string();
    let base = fake_openrouter(body).await;

    // "Cliente" que publica a task (strength de cliente; o agente claima com
    // strength maior).
    let orq = DataSpace::new(DOMAIN, DataSpace::STRENGTH_CLIENT).unwrap();
    let mut out_stream = Box::pin(orq.stream_task_outputs());
    let out_feeder = tokio::spawn(async move { while out_stream.next().await.is_some() {} });
    let mut agent_stream = Box::pin(orq.stream_agent_states());
    let agent_feeder = tokio::spawn(async move { while agent_stream.next().await.is_some() {} });

    let cfg = OpenRouterConfig {
        base_url: base,
        live_requests_enabled: true,
        max_retries: 0,
        reserve_microusd_per_call: 1_000,
        ..OpenRouterConfig::default()
    };
    let client = OpenRouterClient::with_key(cfg, Budget::new(1_000_000), "k".into()).unwrap();
    let engine = Arc::new(CloudEngine::new(client));

    let config = AgentConfig {
        agent_id: "agent-cloud-1".into(),
        hostname: "testhost".into(),
        model: MODEL.into(),
        specialization: Specialization::Text,
        slots: 2,
        dds_domain: DOMAIN,
        target_agent_prefix: String::new(),
    };
    let runtime = Arc::new(AgentDds::new(config).unwrap());
    let _hb = runtime.clone().spawn_heartbeat(Duration::from_secs(5));
    let engine_for_run = engine.clone();
    let runtime2 = Arc::clone(&runtime);
    let claim_loop = tokio::spawn(async move { runtime2.run(engine_for_run).await });

    // settle: o agente assina Tasks
    tokio::time::sleep(Duration::from_millis(2500)).await;
    orq.write_task(make_task("cloud-task-1")).await.unwrap();

    // espera DONE
    let mut stream = Box::pin(orq.stream_tasks());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
    let mut done = false;
    while !done && tokio::time::Instant::now() < deadline {
        if let Ok(Some(t)) = tokio::time::timeout(Duration::from_secs(5), stream.next()).await {
            if t.task_id == "cloud-task-1" && t.status == 3 {
                assert_eq!(t.assigned_agent, "agent-cloud-1", "claim por outro agente");
                // M8: auditoria dos campos t_* da Task. Os dois campos
                // LOCAIS ao agente sao preenchidos; os de transporte e
                // serializacao cruzam processos e ficam de fora por design
                // (ver agent/src/dds.rs: comparar relogios de maquinas
                // distintas e o que o protocolo de medicao evita).
                assert!(t.t_agent_queue_ns > 0, "t_agent_queue_ns nao preenchido");
                assert!(t.t_inference_ns > 0, "t_inference_ns nao preenchido");
                assert_eq!(t.t_serialization_ns, 0, "campo de outro processo");
                assert_eq!(t.t_transport_send_ns, 0, "campo de outro processo");
                assert_eq!(t.t_transport_return_ns, 0, "campo de outro processo");
                assert_eq!(t.t_deserialization_ns, 0, "campo de outro processo");
                done = true;
            }
        }
    }
    assert!(done, "a task não chegou a DONE");

    // TaskOutput: conteúdo publicado bate com o stream do provedor
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut outs = orq.read_task_outputs("cloud-task-1").await.unwrap();
    outs.sort_by_key(|o| o.seq_num);
    let content: String = outs.iter().map(|o| o.content.to_string()).collect();
    assert_eq!(content, "ab", "conteúdo publicado difere do stream");
    assert_eq!(
        outs.iter().filter(|o| o.is_final).count(),
        1,
        "exatamente um chunk final"
    );

    // telemetria correlacionada por request_id (task_id#retry_count)
    let mut tele = None;
    for _ in 0..50 {
        if let Some(t) = engine.take_telemetry("cloud-task-1#0") {
            tele = Some(t);
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let tele = tele.expect("telemetria da inferência");
    assert_eq!(tele.generation_id.as_deref(), Some("gen-cloud-1"));
    assert_eq!(tele.model_resolved.as_deref(), Some(MODEL));
    assert_eq!(tele.prompt_tokens, 11);
    assert_eq!(tele.completion_tokens, 7);
    assert_eq!(tele.cost_microusd, Some(500), "custo real reportado");
    assert!(tele.failure.is_none());

    claim_loop.abort();
    out_feeder.abort();
    agent_feeder.abort();
    drop(stream);
    orq.shutdown().await.unwrap();
}
