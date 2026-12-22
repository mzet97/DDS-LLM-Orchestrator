//! O-4b — harness com **processo real**: o agente A é um processo separado
//! que é MORTO (`kill`) no meio da inferência; o agente B entra depois.
//!
//! É a medição que faltava: com o writer de A removido de verdade (e não um
//! participant vivo), a instância perde o dono após o lease de liveliness e
//! pode ser reclaimada por B via histórico TransientLocal.
//!
//! Provedor mockado em loopback (zero rede externa, zero gasto): o primeiro
//! request pendura (inferência de A) e os seguintes respondem (inferência de B).
//!
//! Rode com:
//! `CYCLONEDDS_STATIC=1 cargo test -p agent --features dds --test o4b_process -- --test-threads=1 --nocapture`
#![cfg(feature = "dds")]

use cyclonedds::{DataReader, DomainParticipant, Subscriber, Topic};
use dds_contract::generated::dds_llm_orchestrator::{Task, TaskOutput};
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::qos;
use dds_dataspace::DataSpace;
use futures_util::StreamExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const DOMAIN: u32 = 93;
const TASK_ID: &str = "o4b-proc-1";
const MODEL: &str = "deepseek/deepseek-v4.1-flash-1017";

/// Servidor SSE local: o 1º request pendura para sempre; os demais respondem
/// ecoando o modelo pedido (o guard de fallback do cliente exige isso).
async fn fake_openrouter() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits2 = hits.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let n = hits2.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16 * 1024];
                let read = socket.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    // inferência de A: pendura para sempre (processo será morto)
                    loop {
                        tokio::time::sleep(Duration::from_secs(3600)).await;
                    }
                }
                let body_req = String::from_utf8_lossy(&buf[..read]).to_string();
                let model = body_req
                    .split(r#""model":""#)
                    .nth(1)
                    .and_then(|s| s.split('"').next())
                    .unwrap_or(MODEL)
                    .to_string();
                let sse = format!(
                    "data: {{\"id\":\"gen-proc\",\"model\":\"{model}\",\"choices\":[{{\"delta\":{{\"content\":\"b\"}}}}]}}\n\n                     data: {{\"id\":\"gen-proc\",\"model\":\"{model}\",\"choices\":[{{\"delta\":{{\"content\":\"c\"}},\"finish_reason\":\"stop\"}}],\"usage\":{{\"prompt_tokens\":9,\"completion_tokens\":4,\"total_tokens\":13,\"cost\":0.0004}}}}\n\n                     data: [DONE]\n\n"
                );
                let head = format!(
                    "HTTP/1.1 200 X\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    sse.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(sse.as_bytes()).await;
                let _ = socket.flush().await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), hits)
}

fn make_task(id: &str) -> Task {
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    Task {
        task_id: id.into(),
        client_id: "o4b-client".into(),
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
        deadline_ns: now_ns + 180_000_000_000,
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

fn spawn_agent(id: &str, base_url: &str) -> Child {
    Command::new(env!("CARGO_BIN_EXE_agent"))
        .args([
            "--dds-domain",
            &DOMAIN.to_string(),
            "--agent-id",
            id,
            "--engine",
            "cloud",
            "--allow-paid-api",
            "--cloud-budget-microusd",
            "1000000",
            "--openrouter-base-url",
            base_url,
            "--env-file",
            "nao-existe.env",
            "--catalog-revision",
            "2",
            "--slots",
            "1",
            "--heartbeat-ms",
            "1000",
        ])
        .env("OPENROUTER_API_KEY", "k")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn do agente")
}

struct Observer {
    tasks: DataReader<Task>,
    outputs: DataReader<TaskOutput>,
    log: Arc<Mutex<Vec<String>>>,
    started: Instant,
}

impl Observer {
    fn new() -> Self {
        let participant = DomainParticipant::new(DOMAIN).unwrap();
        let subscriber = Subscriber::new(&participant).unwrap();
        let q_tasks = qos::profiles::tasks(None).unwrap();
        let q_out = qos::profiles::task_output(None).unwrap();
        let t_topic =
            Topic::<Task>::with_qos(&participant, dds_contract::topics::TASKS, Some(&q_tasks))
                .unwrap();
        let o_topic = Topic::<TaskOutput>::with_qos(
            &participant,
            dds_contract::topics::TASK_OUTPUT,
            Some(&q_out),
        )
        .unwrap();
        let tasks = DataReader::<Task>::with_qos(&subscriber, &t_topic, Some(&q_tasks)).unwrap();
        let outputs =
            DataReader::<TaskOutput>::with_qos(&subscriber, &o_topic, Some(&q_out)).unwrap();
        Self {
            tasks,
            outputs,
            log: Arc::new(Mutex::new(Vec::new())),
            started: Instant::now(),
        }
    }

    fn drain(&self) {
        while let Ok(Some(s)) = self.tasks.take_next() {
            let ms = self.started.elapsed().as_millis();
            self.log.lock().unwrap().push(format!(
                "t={ms:>6}ms TASKS   task={} status={} assigned={} retry={} pub={}",
                s.data.task_id,
                s.data.status,
                s.data.assigned_agent,
                s.data.retry_count,
                s.publication_handle()
            ));
        }
        while let Ok(Some(s)) = self.outputs.take_next() {
            let ms = self.started.elapsed().as_millis();
            self.log.lock().unwrap().push(format!(
                "t={ms:>6}ms OUTPUT  task={} seq={} final={} agent={} pub={}",
                s.data.task_id,
                s.data.seq_num,
                s.data.is_final,
                s.data.agent_id,
                s.publication_handle()
            ));
        }
    }
}

async fn wait_ms(obs: &Observer, ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        obs.drain();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn o4b_real_process_kill_and_survivor() {
    let variant = std::env::var("O4B_VARIANT").unwrap_or_else(|_| "none".into());
    println!("--- variante: {variant} ---");

    let (base_url, hits) = fake_openrouter().await;
    let observer = Observer::new();

    let orq = DataSpace::new(DOMAIN, DataSpace::STRENGTH_CLIENT).unwrap();
    let mut out_stream = Box::pin(orq.stream_task_outputs());
    let out_feeder = tokio::spawn(async move { while out_stream.next().await.is_some() {} });
    let mut agent_stream = Box::pin(orq.stream_agent_states());
    let agent_feeder = tokio::spawn(async move { while agent_stream.next().await.is_some() {} });
    let mut task_stream = Box::pin(orq.stream_tasks());
    let task_feeder = tokio::spawn(async move { while task_stream.next().await.is_some() {} });

    // Agente A (processo real)
    let mut child_a = spawn_agent("o4b-a", &base_url);
    wait_ms(&observer, 3_000).await;
    orq.write_task(make_task(TASK_ID)).await.unwrap();

    // espera a inferência de A começar (1º request no servidor mock)
    let infer_deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < infer_deadline && hits.load(Ordering::SeqCst) == 0 {
        observer.drain();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!(
        "--- kill do processo A (requests no mock: {}) ---",
        hits.load(Ordering::SeqCst)
    );
    let _ = child_a.kill();
    let _ = child_a.wait();

    // Agente B entra só após a morte de A
    let mut child_b = spawn_agent("o4b-b", &base_url);

    // Variante `reaper`: o REAPER REAL (binário do orquestrador) roda em
    // processo separado e decide a reatribuição com `decide_requeue`.
    let mut orch_child: Option<Child> = None;
    if variant == "reaper" || variant == "reaper_asserted" {
        let bin_dir = std::path::Path::new(env!("CARGO_BIN_EXE_agent"))
            .parent()
            .expect("dir do bin")
            .to_path_buf();
        let orch_bin = bin_dir.join(if cfg!(windows) {
            "orchestrator.exe"
        } else {
            "orchestrator"
        });
        assert!(
            orch_bin.exists(),
            "binário do orquestrador ausente em {orch_bin:?} — rode `cargo build -p orchestrator --features dds`"
        );
        orch_child = Some(
            Command::new(&orch_bin)
                .args([
                    "--dds-domain",
                    &DOMAIN.to_string(),
                    "--agents-stale-after-ms",
                    "3000",
                    "--registry-interval-ms",
                    "500",
                    "--port",
                    "18093",
                    "--qos-manager",
                    "static",
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn do orquestrador"),
        );
        println!("--- reaper real (orquestrador) em processo separado ---");
    }

    // requeue opcional (após staleness), com o writer do orquestrador vivo
    let orch = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    if variant != "none" && variant != "reaper" && variant != "reaper_asserted" {
        wait_ms(&observer, 5_000).await;
        if let Ok(tasks) = orq.all_tasks().await {
            if let Some(t) = tasks.iter().find(|t| t.task_id == TASK_ID) {
                let mut requeue = t.as_ref().clone();
                requeue.status = 0;
                requeue.assigned_agent = String::new();
                requeue.retry_count = t.retry_count + 1;
                let r = if variant == "requeue_client" {
                    orch.write_task_without_ownership(requeue).await
                } else {
                    orch.write_task(requeue).await
                };
                println!("--- requeue injetado ({variant}): ok={} ---", r.is_ok());
            }
        }
    }

    // janela de observação (cobre o lease de liveliness de ~10 s)
    wait_ms(&observer, 40_000).await;

    let client_done = orq
        .all_tasks()
        .await
        .ok()
        .and_then(|ts| {
            ts.iter()
                .find(|t| t.task_id == TASK_ID)
                .map(|t| t.status == 3)
        })
        .unwrap_or(false);
    let client_final_chunk = orq
        .read_task_outputs(TASK_ID)
        .await
        .map(|outs| outs.iter().any(|o| o.is_final))
        .unwrap_or(false);

    println!("=== linha do tempo do observador ===");
    for line in observer.log.lock().unwrap().iter() {
        println!("{line}");
    }
    println!(
        "VEREDITO cliente: DONE={client_done} chunk_final={client_final_chunk} requests_mock={}",
        hits.load(Ordering::SeqCst)
    );

    assert!(
        !observer.log.lock().unwrap().is_empty(),
        "observador não registrou nenhuma amostra"
    );

    // `reaper_asserted` usa o REAPER REAL (orquestrador em processo
    // separado) e AFIRMA o desfecho: o cliente tem de receber DONE e o
    // chunk final depois que A morre como processo.
    //
    // ATENÇÃO: isto NÃO é a regressão do republisher. Medido em 2026-12-09,
    // a mesma variante com `AGENT_ENSURE_TERMINAL=0` (republisher
    // desligado; o filho herda a variável) TAMBÉM passa — o terminal vence
    // sem republicação. O que a variante comprova é que o caminho real do
    // orquestrador (requeue COM ownership, strength 200) destrava a task.
    if variant == "reaper_asserted" {
        assert!(
            client_done,
            "cliente NAO recebeu DONE (task travada apos a morte de A)"
        );
        assert!(client_final_chunk, "cliente NAO recebeu o chunk final");
        println!("reaper real + desfecho afirmado: PASS (DONE + chunk final)");
    }

    if let Some(mut c) = orch_child {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = child_b.kill();
    let _ = child_b.wait();
    out_feeder.abort();
    agent_feeder.abort();
    task_feeder.abort();
    orq.shutdown().await.unwrap();
}
