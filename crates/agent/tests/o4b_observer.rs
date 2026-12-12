//! O-4b — observador instrumentado + cenário de herança pós-morte (DDS real).
//!
//! Reproduz o cenário do README de O-4b com instrumentação que faltava:
//! um participant PRÓPRIO lê `Tasks` e `TaskOutput` com o mesmo QoS de
//! produção e registra cada amostra com `publication_handle` e
//! `source_timestamp` — isto é, quem venceu a arbitragem de Exclusive
//! Ownership **naquele reader**, a cada instante.
//!
//! O teste não afirma sucesso: ele imprime a linha do tempo e o veredito do
//! cliente (condição dupla: status DONE **e** chunk `is_final`). A evidência
//! vai para `specs/905-otimizacao/o4b/OBSERVER_2026-12-08.md`.
//!
//! Rode com:
//! `CYCLONEDDS_STATIC=1 cargo test -p agent --features dds --test o4b_observer -- --test-threads=1 --nocapture`
#![cfg(feature = "dds")]

use agent::claim::Specialization;
use agent::dds::AgentDds;
use agent::engine::{Chunk, Engine, EngineError, InferRequest};
use agent::AgentConfig;
use async_stream::stream;
use cyclonedds::{DataReader, DomainParticipant, Subscriber, Topic};
use dds_contract::generated::dds_llm_orchestrator::{Task, TaskOutput};
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::qos;
use dds_dataspace::DataSpace;
use futures_core::Stream;
use futures_util::StreamExt;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DOMAIN: u32 = 92;
const TASK_ID: &str = "o4b-task-1";

struct SlowEngine {
    label: String,
    chunks: u32,
    delay_ms: u64,
}

impl Engine for SlowEngine {
    fn infer_stream(
        &self,
        _req: InferRequest,
    ) -> Pin<Box<dyn Stream<Item = Result<Chunk, EngineError>> + Send>> {
        let label = self.label.clone();
        let n = self.chunks;
        let d = self.delay_ms;
        Box::pin(stream! {
            for i in 0..n {
                tokio::time::sleep(Duration::from_millis(d)).await;
                yield Ok(Chunk {
                    content: format!("{label}-{i}"),
                    seq_num: i,
                    is_final: i == n - 1,
                    tokens_prompt: 1,
                    tokens_completion: 1,
                });
            }
        })
    }
}

/// Engine que emite um chunk e depois NUNCA termina: emula o agente morto
/// cujo writer continua vivo e dono da instância (o DONE nunca é publicado).
struct HangEngine {
    label: String,
}

impl Engine for HangEngine {
    fn infer_stream(
        &self,
        _req: InferRequest,
    ) -> Pin<Box<dyn Stream<Item = Result<Chunk, EngineError>> + Send>> {
        let label = self.label.clone();
        Box::pin(stream! {
            yield Ok(Chunk {
                content: format!("{label}-0"),
                seq_num: 0,
                is_final: false,
                tokens_prompt: 1,
                tokens_completion: 1,
            });
            // pendurado para sempre
            loop {
                tokio::time::sleep(Duration::from_secs(3600)).await;
            }
        })
    }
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
        model_name: "deepseek/deepseek-v4.1-flash-1017".into(),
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
        deadline_ns: now_ns + 120_000_000_000,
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

fn agent_cfg(id: &str) -> AgentConfig {
    AgentConfig {
        agent_id: id.into(),
        hostname: "o4b-host".into(),
        model: "deepseek/deepseek-v4.1-flash-1017".into(),
        specialization: Specialization::Text,
        slots: 1,
        dds_domain: DOMAIN,
        target_agent_prefix: String::new(),
    }
}

/// Observador instrumentado (participant próprio).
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
                "t={ms:>6}ms TASKS   task={} status={} assigned={} retry={} pub={} src_ts={}",
                s.data.task_id,
                s.data.status,
                s.data.assigned_agent,
                s.data.retry_count,
                s.publication_handle(),
                s.source_timestamp()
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
async fn o4b_observer_reports_owner_per_reader_on_survivor_inheritance() {
    let observer = Observer::new();

    // Variante do requeue (reprodutível por O4B_VARIANT):
    //   none                      -> sem requeue
    //   requeue200_ephemeral      -> write_task (strength 200), writer morto logo após
    //   requeue200_persistent     -> write_task (strength 200), writer vivo ate o fim
    //   requeue_client_persistent -> write_task_without_ownership (strength 10), writer vivo
    //   terminal_after_liveliness_expiry
    //                             -> A perde o liveliness (heartbeat abortado) e o
    //                                requeue é efêmero (strength 200, writer
    //                                descartado). Esta variante AFIRMA o desfecho
    //                                (DONE + chunk final no cliente).
    //                                ATENÇÃO: ela NÃO isola o republisher — com
    //                                AGENT_ENSURE_TERMINAL=0 (republisher desligado)
    //                                o mesmo cenário também passa (controle negativo
    //                                medido em 2026-12-09), porque o requeue em
    //                                strength 200 transfere o ownership para B.
    let variant = std::env::var("O4B_VARIANT").unwrap_or_else(|_| "none".into());
    println!("--- variante: {variant} ---");

    // "Cliente": publica a task e mantém o cache (visão do cliente).
    let orq = DataSpace::new(DOMAIN, DataSpace::STRENGTH_CLIENT).unwrap();
    let mut out_stream = Box::pin(orq.stream_task_outputs());
    let out_feeder = tokio::spawn(async move { while out_stream.next().await.is_some() {} });
    let mut agent_stream = Box::pin(orq.stream_agent_states());
    let agent_feeder = tokio::spawn(async move { while agent_stream.next().await.is_some() {} });
    let mut task_stream = Box::pin(orq.stream_tasks());
    let task_feeder = tokio::spawn(async move { while task_stream.next().await.is_some() {} });

    // Agente A: inferência lenta (40 chunks x 400 ms).
    let a = Arc::new(AgentDds::new(agent_cfg("o4b-a")).unwrap());
    let hb_a = a.clone().spawn_heartbeat(Duration::from_secs(5));
    let a2 = a.clone();
    let loop_a =
        tokio::spawn(async move { a2.run(Arc::new(HangEngine { label: "A".into() })).await });

    wait_ms(&observer, 2_500).await;
    orq.write_task(make_task(TASK_ID)).await.unwrap();

    // espera A claimar
    let claim_deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < claim_deadline {
        observer.drain();
        if let Ok(tasks) = orq.all_tasks().await {
            if let Some(t) = tasks.iter().find(|t| t.task_id == TASK_ID) {
                if t.status == 1 || t.status == 2 {
                    break;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // espera o primeiro chunk de A (inferência em voo) e então "mata" A:
    // o loop de claim é abortado, mas o participant/writer de A continua vivo
    // e dono da instância (o DONE nunca será publicado por A).
    let first_chunk_deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < first_chunk_deadline {
        observer.drain();
        if observer
            .log
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("OUTPUT") && l.contains("agent=o4b-a"))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!("--- A morto (writer vivo e dono; inferência pendurada) ---");
    loop_a.abort();
    if variant == "republish_isolated" {
        // Remove A do mesh de vez (participant descartado): assim, quando o
        // writer forte for descartado, B é o único writer apto a vencer.
        hb_a.abort();
        drop(a);
        println!("--- A removido do mesh (participant descartado) ---");
    }
    if variant == "terminal_after_liveliness_expiry" {
        // Sem heartbeat, o liveliness de A expira (~10 s) e o writer
        // dele deixa de ser dono da instância — é a condição que o
        // republisher precisa para vencer a arbitragem.
        hb_a.abort();
        println!("--- heartbeat de A abortado (liveliness expira) ---");
    }

    // Agente B entra só após a morte de A.
    let b = Arc::new(AgentDds::new(agent_cfg("o4b-b")).unwrap());
    let _hb_b = b.clone().spawn_heartbeat(Duration::from_secs(5));
    let b2 = b.clone();
    // `republish_isolated`: inferência lenta dá tempo para o writer forte
    // tomar o ownership DEPOIS do claim de B e ANTES do terminal.
    let b_delay = if variant == "republish_isolated" {
        2_000
    } else {
        10
    };
    let loop_b = tokio::spawn(async move {
        b2.run(Arc::new(SlowEngine {
            label: "B".into(),
            chunks: 3,
            delay_ms: b_delay,
        }))
        .await
    });

    wait_ms(&observer, 3_000).await;
    let mut requeued = false;
    let orch = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    if variant != "none" {
        if let Ok(tasks) = orq.all_tasks().await {
            if let Some(t) = tasks.iter().find(|t| t.task_id == TASK_ID) {
                let mut requeue = t.as_ref().clone();
                requeue.status = 0; // PENDING
                requeue.assigned_agent = String::new();
                requeue.retry_count = t.retry_count + 1;
                let r = if variant == "requeue_client_persistent" {
                    orch.write_task_without_ownership(requeue).await
                } else {
                    orch.write_task(requeue).await
                };
                requeued = r.is_ok();
            }
        }
    }
    if variant == "requeue200_ephemeral"
        || variant == "terminal_after_liveliness_expiry"
        || variant == "republish_isolated"
    {
        drop(orch);
    }

    if variant == "republish_isolated" {
        // FIX08: cenário que ISOLA o republisher.
        // 1) o writer do requeue já foi descartado acima (B pode claimar);
        // 2) espera B claimar;
        let claim_deadline = Instant::now() + Duration::from_secs(25);
        while Instant::now() < claim_deadline {
            observer.drain();
            if let Ok(tasks) = orq.all_tasks().await {
                if let Some(t) = tasks.iter().find(|t| t.task_id == TASK_ID) {
                    if (t.status == 1 || t.status == 2) && t.assigned_agent == "o4b-b" {
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        // 3) um writer MAIS FORTE (strength 200) toma o ownership da
        //    instância SEM mudar o status: o terminal de B vai perder;
        let strong = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
        if let Ok(tasks) = orq.all_tasks().await {
            if let Some(t) = tasks.iter().find(|t| t.task_id == TASK_ID) {
                let _ = strong.write_task(t.as_ref().clone()).await;
                println!("--- ownership tomado por writer strength 200 ---");
            }
        }
        // 4) espera o chunk final de B (B publica o terminal e perde);
        let fin_deadline = Instant::now() + Duration::from_secs(40);
        while Instant::now() < fin_deadline {
            observer.drain();
            if observer.log.lock().unwrap().iter().any(|l| {
                l.contains("OUTPUT") && l.contains("agent=o4b-b") && l.contains("final=true")
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        // 5) descarta o writer forte: a partir daqui só o REPUBLISHER de B
        //    pode tornar o terminal visível ao cliente.
        // `shutdown` consome o DataSpace (ownership), o que já descarta o writer.
        let _ = strong.shutdown().await;
        println!("--- writer forte descartado; so o republisher pode vencer ---");
    }

    // janela para B claimar e concluir
    let b_deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < b_deadline {
        observer.drain();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // janela final de observação
    wait_ms(&observer, 15_000).await;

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
        "VEREDITO cliente: DONE={client_done} chunk_final={client_final_chunk} requeue_injetado={requeued}"
    );

    // O teste não afirma o resultado do cenário (o O-4b está em investigação);
    // afirma apenas que o observador instrumentou a malha.
    assert!(
        !observer.log.lock().unwrap().is_empty(),
        "observador não registrou nenhuma amostra"
    );

    // Variante com desfecho AFIRMADO: o terminal de B tem de chegar ao
    // cliente, com o chunk final. Não é a regressão do republisher (ver
    // comentário da variante: o controle negativo com o republisher
    // desligado também passa).
    if variant == "republish_isolated" {
        // Cenário que isola o republisher: o terminal de B perdeu a
        // arbitragem para um writer mais forte, que depois saiu do mesh.
        // Controle negativo: `AGENT_ENSURE_TERMINAL=0`.
        assert!(
            client_done,
            "republisher: o cliente NAO recebeu DONE (terminal perdido na arbitragem)"
        );
        assert!(
            client_final_chunk,
            "republisher: o cliente NAO recebeu o chunk final"
        );
        println!("REGRESSAO republisher (isolado): PASS (DONE + chunk final)");
    }

    if variant == "terminal_after_liveliness_expiry" {
        assert!(
            client_done,
            "cliente NAO recebeu DONE (terminal preso na arbitragem)"
        );
        assert!(client_final_chunk, "cliente NAO recebeu o chunk final");
        println!("terminal apos expiracao do liveliness: PASS (DONE + chunk final)");
    }

    loop_b.abort();
    out_feeder.abort();
    agent_feeder.abort();
    task_feeder.abort();
    orq.shutdown().await.unwrap();
}

/// FIX08 — a "task travada" (dono **stale** com writer vivo): o reaper real
/// tenta o requeue sem ownership (strength 10), que perde a arbitragem;
/// passado o TTL de 60 s, o orquestrador publica `FAILED(REASSIGN_NOT_VISIBLE)`
/// **com ownership** e o cliente tem de sair do hang.
///
/// A observação é por **stream** (`stream_tasks`), nunca por `all_tasks()` em
/// laço: as duas tentativas anteriores travaram exatamente aí. A limpeza
/// (kill do orquestrador + shutdown) acontece ANTES das asserções.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn o4b_stuck_task_gets_a_terminal_instead_of_hanging() {
    const STUCK_TASK: &str = "o4b-stuck-2";

    let observer = Observer::new();
    let orq = DataSpace::new(DOMAIN, DataSpace::STRENGTH_CLIENT).unwrap();
    let mut task_stream = Box::pin(orq.stream_tasks());
    let task_feeder =
        tokio::spawn(async move { while task_stream.next().await.is_some() {} });
    let mut agent_stream = Box::pin(orq.stream_agent_states());
    let agent_feeder =
        tokio::spawn(async move { while agent_stream.next().await.is_some() {} });
    let mut out_stream = Box::pin(orq.stream_task_outputs());
    let out_feeder = tokio::spawn(async move { while out_stream.next().await.is_some() {} });
    // segunda assinatura, só para OBSERVAR o terminal (não bloqueia)
    let mut watch = Box::pin(orq.stream_tasks());

    let a = Arc::new(AgentDds::new(agent_cfg("o4b-stuck-a")).unwrap());
    let hb_a = a.clone().spawn_heartbeat(Duration::from_secs(5));
    let a2 = a.clone();
    let loop_a =
        tokio::spawn(async move { a2.run(Arc::new(HangEngine { label: "A".into() })).await });

    wait_ms(&observer, 2_500).await;
    orq.write_task(make_task(STUCK_TASK)).await.unwrap();

    // espera A claimar (via observador, que é não bloqueante)
    let claim_deadline = Instant::now() + Duration::from_secs(25);
    while Instant::now() < claim_deadline {
        observer.drain();
        if observer
            .log
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("TASKS") && l.contains(STUCK_TASK) && l.contains("status=1"))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // dono fica STALE (heartbeat parado) com o writer vivo
    hb_a.abort();
    loop_a.abort();
    println!("--- A pendurado: heartbeat abortado, writer vivo e dono ---");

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
    let mut orch_child = std::process::Command::new(&orch_bin)
        .args([
            "--dds-domain",
            &DOMAIN.to_string(),
            "--agents-stale-after-ms",
            "3000",
            "--registry-interval-ms",
            "500",
            "--port",
            "18092",
            "--qos-manager",
            "static",
        ])
        // saída herdada: sem ela não dá para saber se o reaper subiu ou por
        // que não reatribuiu (diagnóstico da task travada)
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit())
        .spawn()
        .expect("spawn do orquestrador");
    println!("--- reaper real em processo separado ---");

    // staleness 3 s + TTL de visibilidade 60 s + margem
    let terminal_deadline = Instant::now() + Duration::from_secs(120);
    let mut terminal: Option<Arc<Task>> = None;
    while Instant::now() < terminal_deadline && terminal.is_none() {
        observer.drain();
        match tokio::time::timeout(Duration::from_millis(500), watch.next()).await {
            Ok(Some(t)) => {
                if t.task_id == STUCK_TASK && (t.status == 3 || t.status == 4) {
                    terminal = Some(t);
                }
            }
            Ok(None) => break,
            Err(_) => {}
        }
    }

    // LIMPEZA ANTES DAS ASSERÇÕES
    let _ = orch_child.kill();
    let _ = orch_child.wait();
    out_feeder.abort();
    agent_feeder.abort();
    task_feeder.abort();
    let _ = orq.shutdown().await;

    println!("=== linha do tempo ===");
    for line in observer.log.lock().unwrap().iter() {
        println!("{line}");
    }
    let terminal = terminal.expect(
        "cliente ficou em HANG: nenhum terminal chegou para a task travada",
    );
    println!(
        "TERMINAL: status={} finish_reason={}",
        terminal.status, terminal.finish_reason
    );
    assert_eq!(terminal.status, 4, "esperava FAILED");
    assert!(
        terminal.finish_reason.contains("REASSIGN_NOT_VISIBLE")
            || terminal.finish_reason.contains("MAX_RETRIES_EXCEEDED"),
        "razão tipada inesperada: {}",
        terminal.finish_reason
    );
}
