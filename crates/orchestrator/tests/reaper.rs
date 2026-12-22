//! Teste do reaper (T-403): agente morre (heartbeat para) → suas tasks
//! ASSIGNED/RUNNING voltam para PENDING com retry_count+1.
//!
//! Rode com: `CYCLONEDDS_STATIC=1 cargo test -p orchestrator --features dds -- --test-threads=1`
#![cfg(feature = "dds")]

use dds_contract::generated::dds_llm_orchestrator::{AgentState, Task};
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::DataSpace;
use futures_util::StreamExt;
use orchestrator::dds::OrchestratorDds;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DOMAIN: u32 = 101;

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}

fn make_task(id: &str, agent: &str, status: i32) -> Task {
    Task {
        task_id: id.into(),
        client_id: "c".into(),
        assigned_agent: agent.into(),
        target_agent: String::new(),
        model_required: 0,
        model_name: "qwen".into(),
        messages_json: "[]".into(),
        temperature: 0.7,
        max_tokens: 8,
        stream: false,
        status,
        priority: 5,
        created_at_ns: now_ns(),
        assigned_at_ns: now_ns(),
        started_at_ns: 0,
        completed_at_ns: 0,
        deadline_ns: now_ns() + 60_000_000_000,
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

fn make_agent(id: &str) -> AgentState {
    AgentState {
        agent_id: id.into(),
        hostname: "h".into(),
        model: "qwen".into(),
        specialization: "TEXT".into(),
        slots_total: 4,
        slots_busy: 1,
        vram_total_mb: 0,
        vram_used_mb: 0,
        ema_latency_ms: 0.0,
        completed_total: 0,
        failed_total: 0,
        health: 2,
        last_update_ns: now_ns(),
        uptime_seconds: 1,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t403_agente_morto_reatribui_tasks() {
    let orch = Arc::new(
        OrchestratorDds::new(DOMAIN, Arc::new(qos_nfcm::Nfcm::qos_default()), None).unwrap(),
    );
    let _feeders = orch.spawn_cache_feeders();
    let _mon = orch.spawn_registry_monitor(Duration::from_secs(2), Duration::from_millis(500));

    // Agente moribundo: aparece no registry (heartbeat) e claima uma task
    let ds_agent = DataSpace::new(DOMAIN, DataSpace::STRENGTH_AGENT).unwrap();
    ds_agent
        .write_agent_state(make_agent("agent-moribundo"))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    ds_agent
        .write_task(make_task("reaper-task-1", "agent-moribundo", 1))
        .await
        .unwrap();

    tokio::time::sleep(Duration::from_millis(800)).await;
    drop(ds_agent); // morte real: o PARTICIPANTE é destruído (SIGKILL derruba o processo inteiro) → o writer do dono é removido e o RHC faz relinquish do ownership — sem isso o write de reatribuição (strength 10) é descartado para sempre

    // Reaper (stale_after=2s, check 500ms) deve reatribuir para PENDING, retry=1
    let mut stream = Box::pin(orch.dataspace().stream_tasks());
    let mut reassigned = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_secs(3), stream.next()).await {
            Ok(Some(t))
                if t.task_id == "reaper-task-1"
                    && t.status == 0
                    && t.retry_count == 1
                    && t.assigned_agent.is_empty() =>
            {
                reassigned = true;
                break;
            }
            Ok(Some(_)) => continue,
            _ => continue,
        }
    }

    assert!(
        reassigned,
        "reaper não reatribuiu a task do agente morto para PENDING"
    );
}

/// T-820-03 (P0-1/P0-2 do code review de 2026-10-04): cadeia de failover
/// COMPLETA — agente A claima, morre, o reaper reatribui (PENDING, retry=1,
/// `created_at_ns` renovado) e o agente B CONSEGUE claimar e concluir.
///
/// Com o defeito original, o write do reaper saía pelo pool do papel
/// ORQUESTRATOR (strength 200, `Ownership::Exclusive`): o orquestrador virava
/// dono da instância e o ASSIGNED do agente B (strength 100) era descartado
/// pelo RHC para sempre — a task congelava em PENDING. Aqui o claim de B
/// vence a arbitragem (reaper publica com strength de cliente) e o DONE de B
/// fecha o ciclo no mesh.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t820_failover_reatribuicao_e_reclaim_por_outro_agente() {
    const DOMAIN_C: u32 = 107; // domínio próprio — testes do arquivo rodam em paralelo
    let orch = Arc::new(
        OrchestratorDds::new(DOMAIN_C, Arc::new(qos_nfcm::Nfcm::qos_default()), None).unwrap(),
    );
    let _feeders = orch.spawn_cache_feeders();
    let _mon = orch.spawn_registry_monitor(Duration::from_secs(1), Duration::from_millis(300));

    let ds_a = DataSpace::new(DOMAIN_C, DataSpace::STRENGTH_AGENT).unwrap();
    ds_a.write_agent_state(make_agent("agent-a-t820"))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;

    let original_created = now_ns();
    ds_a.write_task(make_task("failover-task-1", "agent-a-t820", 1))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    drop(ds_a); // morte real: participante destruído → relinquish do ownership (ver T-820-03)

    // 1) Reaper reatribui: PENDING, retry=1, sem dono, created_at_ns renovado.
    let mut stream = Box::pin(orch.dataspace().stream_tasks());
    let mut reassigned: Option<dds_contract::generated::dds_llm_orchestrator::Task> = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while reassigned.is_none() && tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_secs(3), stream.next()).await {
            Ok(Some(t))
                if t.task_id == "failover-task-1"
                    && t.status == 0
                    && t.retry_count == 1
                    && t.assigned_agent.is_empty() =>
            {
                assert!(
                    t.created_at_ns > original_created,
                    "reaper deveria renovar created_at_ns (T-820-03/P0-2): {} <= {}",
                    t.created_at_ns,
                    original_created
                );
                reassigned = Some((*t).clone());
            }
            _ => continue,
        }
    }
    let pending = reassigned.expect("reaper não reatribuiu a task (PENDING, retry=1)");

    // 2) Agente B claima — prova que o write do reaper (strength de cliente)
    // NÃO tomou ownership da instância: com strength 200 o ASSIGNED de B
    // seria descartado pelo RHC e o readback devolveria PENDING eterno.
    let ds_b = DataSpace::new(DOMAIN_C, DataSpace::STRENGTH_AGENT).unwrap();
    let mut claimed = pending.clone();
    claimed.status = 1; // ASSIGNED
    claimed.assigned_agent = "agent-b-t820".into();
    claimed.assigned_at_ns = now_ns();
    ds_b.write_task(claimed).await.unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;

    let mesh = orch
        .dataspace()
        .read_task_mesh("failover-task-1")
        .expect("read_task_mesh")
        .expect("task deveria estar no mesh após o claim de B");
    assert_eq!(
        mesh.status, 1,
        "claim do agente B deveria vencer a arbitragem (reaper sem ownership)"
    );
    assert_eq!(mesh.assigned_agent, "agent-b-t820");

    // 3) B conclui: DONE fecha o ciclo de failover no mesh.
    let mut done = mesh.clone();
    done.status = 3; // DONE
    done.completed_at_ns = now_ns();
    done.finish_reason = "COMPLETION".into();
    ds_b.write_task(done).await.unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;

    let mesh = orch
        .dataspace()
        .read_task_mesh("failover-task-1")
        .expect("read_task_mesh")
        .expect("task deveria estar no mesh pós-DONE");
    assert_eq!(mesh.status, 3, "DONE do agente B deveria persistir no mesh");
    assert_eq!(mesh.finish_reason, "COMPLETION");
}

/// Regressão (Rodada 5, 2026-07-22): achado em produção real — um agente
/// travado (heartbeat parado, processo ainda vivo) ficou re-detectado como
/// morto pelo reaper A CADA CICLO (a cada `check_every`) por MAIS DE 2 HORAS
/// contínuas, porque `reap_dead_agents` nunca removia o agente de
/// `last_seen` — o mesmo timestamp obsoleto continuava batendo no filtro
/// `duration_since(...) > stale_after` para sempre. Efeito observável:
/// `QoS.Violation("liveliness_lost")` republicado (e o warn de log) em todo
/// ciclo, não só uma vez. Este teste prova que, com o fix (`last_seen.remove`
/// após reap), o agente morto gera EXATAMENTE 1 violação, não N.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t403b_agente_morto_nao_republica_violacao_a_cada_ciclo() {
    const DOMAIN_B: u32 = 106; // distinto de DOMAIN=101 acima, mesmo arquivo de teste
    let orch = Arc::new(
        OrchestratorDds::new(DOMAIN_B, Arc::new(qos_nfcm::Nfcm::qos_default()), None).unwrap(),
    );
    let _feeders = orch.spawn_cache_feeders();
    // Ciclos rápidos (stale_after=1s, check a cada 300ms) para observar
    // várias oportunidades de re-detecção dentro de poucos segundos de
    // teste — sem isto, levaria minutos para provar "não repete".
    let _mon = orch.spawn_registry_monitor(Duration::from_secs(1), Duration::from_millis(300));

    let mut violations = Box::pin(orch.dataspace().stream_qos_violations());

    let ds_agent = DataSpace::new(DOMAIN_B, DataSpace::STRENGTH_AGENT).unwrap();
    ds_agent
        .write_agent_state(make_agent("agent-repeticao"))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    drop(ds_agent); // morte real: participante destruído → relinquish do ownership

    // stale_after=1s + ~4s de observação ⇒ ~13 ciclos de reap (300ms) depois
    // que o agente vira "morto" — sem o fix, esperaríamos ~10+ violações
    // republicadas; com o fix, exatamente 1.
    let mut count = 0u32;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, violations.next()).await {
            Ok(Some(v)) if v.affected_entity == "agent-repeticao" => count += 1,
            Ok(Some(_)) => continue,
            _ => break,
        }
    }

    assert_eq!(
        count, 1,
        "esperava exatamente 1 QoS.Violation(liveliness_lost) para o agente morto, \
         não {count} — reaper voltou a republicar a cada ciclo (regressão do fix de last_seen)"
    );
}

/// T-914-11: PENDING sem dono com prazo vencido recebe FAILED(DEADLINE_EXCEEDED)
/// visível ao cliente; `deadline_ns == 0` continua isento. Antes o orquestrador
/// só publicava `QoS.Violation("requested_deadline_missed")` e a task ficava
/// PENDING para sempre — o cliente esperava até o próprio timeout.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t914_pending_com_deadline_vencido_expira_com_causa_visivel() {
    const DOMAIN_D: u32 = 232; // maior domínio válido; próprio deste teste
    let orch = Arc::new(
        OrchestratorDds::new(DOMAIN_D, Arc::new(qos_nfcm::Nfcm::qos_default()), None).unwrap(),
    );
    let _feeders = orch.spawn_cache_feeders();
    let _mon = orch.spawn_registry_monitor(Duration::from_secs(2), Duration::from_millis(300));

    // O cliente publica as duas tasks e é quem espera o terminal.
    let client = DataSpace::new(DOMAIN_D, DataSpace::STRENGTH_CLIENT).unwrap();
    let mut vencida = make_task("t914-expira", "", 0);
    vencida.created_at_ns = now_ns() - 2_000_000_000;
    vencida.deadline_ns = now_ns() - 1_000_000_000;
    client.write_task(vencida).await.unwrap();
    let mut isenta = make_task("t914-isenta", "", 0);
    isenta.deadline_ns = 0;
    client.write_task(isenta).await.unwrap();

    let mut stream = Box::pin(client.stream_tasks());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut terminal = None;
    while terminal.is_none() && tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_secs(2), stream.next()).await {
            Ok(Some(t)) if t.task_id == "t914-expira" && t.status == 4 => {
                terminal = Some((*t).clone())
            }
            _ => continue,
        }
    }
    let t = terminal.expect("PENDING vencido não chegou a FAILED em 20 s");
    assert_eq!(t.finish_reason, "DEADLINE_EXCEEDED");
    assert!(t.completed_at_ns > 0, "terminal sem instante de conclusão");

    let isenta = client
        .read_task("t914-isenta")
        .await
        .unwrap()
        .expect("task isenta continua no mesh");
    assert_eq!(isenta.status, 0, "deadline_ns == 0 não expira");
}

/// T-914-12: a nova tentativa foi tomada pelo MESMO agente que o reaper
/// considerou morto (o writer dele nunca deixou de existir — por isso a
/// reatribuição não ganhou a arbitragem). O republisher tem que tirar a
/// entrada sem publicar terminal por cima: antes, aos 60 s, saía
/// FAILED(REASSIGN_NOT_VISIBLE) com ownership e matava a tentativa viva.
///
/// O agente que voltou mantém o heartbeat. A observação cobre as duas
/// entradas que o reaper cria: a da reatribuição por agente morto (que vira
/// `Taken`) e a da reatribuição por progresso estagnado, 60 s depois do
/// RUNNING (que estoura o TTL com o dono vivo — o terminal não pode sair).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t914_tentativa_tomada_nao_vira_terminal() {
    const DOMAIN_E: u32 = 231;
    const TASK: &str = "t914-tomada";
    let orch = Arc::new(
        OrchestratorDds::new(DOMAIN_E, Arc::new(qos_nfcm::Nfcm::qos_default()), None).unwrap(),
    );
    let _feeders = orch.spawn_cache_feeders();
    let _mon = orch.spawn_registry_monitor(Duration::from_millis(500), Duration::from_millis(200));

    let agent = Arc::new(DataSpace::new(DOMAIN_E, DataSpace::STRENGTH_AGENT).unwrap());
    agent
        .write_agent_state(make_agent("agent-t914"))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    agent
        .write_task(make_task(TASK, "agent-t914", 1))
        .await
        .unwrap();

    // Heartbeat para: depois de `stale_after` (500 ms) o reaper considera o
    // agente morto e reatribui (PENDING, retry 1) em strength 10 — descartado
    // pelo RHC, porque o writer do agente (strength 100) continua vivo. A
    // entrada fica no republisher.
    tokio::time::sleep(Duration::from_millis(1500)).await;

    // O agente reaparece e mantém o heartbeat: claim da NOVA tentativa (retry
    // 1), que o RHC aceita por ser o mesmo writer, e depois RUNNING.
    let hb_agent = Arc::clone(&agent);
    let heartbeat = tokio::spawn(async move {
        loop {
            let _ = hb_agent.write_agent_state(make_agent("agent-t914")).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
    let mut claimed = make_task(TASK, "agent-t914", 1);
    claimed.retry_count = 1;
    claimed.assigned_at_ns = now_ns();
    agent.write_task(claimed).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut running = make_task(TASK, "agent-t914", 2);
    running.retry_count = 1;
    running.started_at_ns = now_ns();
    agent.write_task(running).await.unwrap();

    // Observa 124 s: o TTL da primeira entrada estoura aos ~60 s; a segunda
    // (progresso estagnado aos 60 s de RUNNING) estoura aos ~120 s.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(124);
    let mut terminal = None;
    while tokio::time::Instant::now() < deadline && terminal.is_none() {
        tokio::time::sleep(Duration::from_millis(200)).await;
        if let Ok(Some(t)) = orch.dataspace().read_task_mesh(TASK) {
            if t.status == 3 || t.status == 4 {
                terminal = Some(t);
            }
        }
    }
    heartbeat.abort();

    assert!(
        terminal.is_none(),
        "tentativa tomada não pode virar terminal: {:?}",
        terminal.map(|t| (t.status, t.finish_reason))
    );
    let mesh = orch
        .dataspace()
        .read_task_mesh(TASK)
        .unwrap()
        .expect("task no mesh");
    assert_eq!(mesh.status, 2, "a tentativa viva continua RUNNING");
    assert_eq!(mesh.retry_count, 1);
    assert_eq!(mesh.assigned_agent, "agent-t914");
}

/// T-914-12: duração de um ciclo de reaper com 5 000 tasks no cache. Não é um
/// gate de desempenho: imprime o tempo e só barra um valor que indique
/// travamento. O ciclo é o do monitor: agentes mortos, progresso estagnado,
/// republicação das reatribuições e expiração.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t914_ciclo_de_reaper_com_5000_tasks_medido() {
    const DOMAIN_F: u32 = 228;
    const N: usize = 5000;
    std::env::set_var("DDS_MAX_TASKS_IN_CACHE", "8192");
    let orch = Arc::new(
        OrchestratorDds::new(DOMAIN_F, Arc::new(qos_nfcm::Nfcm::qos_default()), None).unwrap(),
    );
    let _feeders = orch.spawn_cache_feeders();
    let client = DataSpace::new(DOMAIN_F, DataSpace::STRENGTH_CLIENT).unwrap();

    for i in 0..N {
        let mut t = make_task(&format!("t914-carga-{i}"), "agent-carga", 1);
        t.assigned_at_ns = now_ns() - 120_000_000_000; // estagnada há 120 s
        client.write_task(t).await.unwrap();
    }
    // O cache do orquestrador é alimentado pelas streams.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        let len = orch.dataspace().caches().task_cache_stats().tasks_len;
        if len >= N || tokio::time::Instant::now() >= deadline {
            assert_eq!(len, N, "o cache do orquestrador deveria ter as {N} tasks");
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let t0 = std::time::Instant::now();
    orch.run_reaper_cycle(Duration::from_secs(2)).await;
    let elapsed = t0.elapsed();
    let stats = orch.dataspace().caches().task_cache_stats();
    println!(
        "[T-914-12] ciclo de reaper com {N} tasks estagnadas: {elapsed:?} (tasks_len={} evictadas={})",
        stats.tasks_len, stats.tasks_evicted
    );
    assert!(
        elapsed < Duration::from_secs(60),
        "ciclo de reaper travou: {elapsed:?}"
    );
}
