//! Sonda do busy-spin do driver do `SharedWaitSet` (P1-5 do review de
//! 2026-12-18).
//!
//! A condição de dados disponíveis do DDS é *level-triggered*: enquanto algum
//! reader anexado ao WaitSet compartilhado tiver amostra não lida,
//! `wait_async` volta imediatamente e o driver gira — um `spawn_blocking` por
//! volta — mesmo que o consumidor daquele reader esteja apenas processando.
//!
//! Mede os wakeups/s do driver em quatro regimes:
//! - `ocioso`: uma stream de `Tasks` registrada e nunca sondada, **nada
//!   publicado** — deveria dar 0 wakeups (é o que revelou a causa real: um
//!   reader anexado cru fica "disparado" pelo status `SUBSCRIPTION_MATCHED`
//!   enquanto houver um writer na malha);
//! - `vazio`: nenhuma stream — o caso do `studio-node`, que só faz presença
//!   (T-914-13): com zero entidades o wait não espera e o driver gira;
//! - `drenado`: uma stream de `Tasks` consumida continuamente, 200 tasks
//!   publicadas ao longo da janela (o regime saudável);
//! - `backlog`: a stream nunca sondada com 50 tasks não lidas (o consumidor
//!   ficou atrás).
//!
//! O tempo de CPU do processo é medido fora daqui (quem lança a sonda).
//! Depois da janela a sonda publica uma task, mede a latência até a primeira
//! entrega numa stream nova e o tempo de desligamento (T-914-13).
//!
//! Rode com:
//! `CYCLONEDDS_STATIC=1 cargo run -p dds-dataspace --features dds --example waitset_backlog_probe -- [domínio] [janela_ms] [vazio|ocioso|drenado|backlog]`
use dds_contract::generated::dds_llm_orchestrator::Task;
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::DataSpace;
use futures::StreamExt;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}

fn make_task(id: &str) -> Task {
    Task {
        task_id: id.into(),
        client_id: "waitset-backlog-probe".into(),
        assigned_agent: String::new(),
        target_agent: String::new(),
        model_required: 0,
        model_name: "qwen3.5-0.8b".into(),
        messages_json: "[]".into(),
        temperature: 0.7,
        max_tokens: 16,
        stream: false,
        status: 0,
        priority: 5,
        created_at_ns: now_ns(),
        assigned_at_ns: 0,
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

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    let domain: u32 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(113);
    let window_ms: u64 = std::env::args()
        .nth(2)
        .and_then(|a| a.parse().ok())
        .unwrap_or(1000);
    let mode = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "drenado".to_string());
    let window = Duration::from_millis(window_ms);
    let backlog = mode == "backlog";
    let idle = mode == "ocioso";
    let empty = mode == "vazio";

    let ds = Arc::new(DataSpace::new(domain, DataSpace::STRENGTH_ORCHESTRATOR)?);

    // Vive até o fim da medição: dropar a stream desanexa o reader.
    let _hold: Option<Pin<Box<dyn futures::Stream<Item = Arc<Task>>>>> = if backlog || idle {
        Some(Box::pin(ds.stream_tasks()) as Pin<Box<dyn futures::Stream<Item = Arc<Task>>>>)
    } else {
        None
    };
    let drain = if backlog || idle || empty {
        None
    } else {
        // Consumidor saudável: drena a stream continuamente em task própria.
        let ds = Arc::clone(&ds);
        Some(tokio::spawn(async move {
            let mut stream = Box::pin(ds.stream_tasks());
            let deadline = tokio::time::Instant::now() + window + Duration::from_secs(5);
            loop {
                let left = deadline.saturating_duration_since(tokio::time::Instant::now());
                if left.is_zero() {
                    return;
                }
                match tokio::time::timeout(left, stream.next()).await {
                    Ok(Some(_)) => {}
                    _ => return,
                }
            }
        }))
    };

    // Registro eager, mas o discovery local leva um instante: settle curto.
    tokio::time::sleep(Duration::from_millis(300)).await;

    if backlog {
        // 50 tasks ficam no RHC do reader nunca sondado: a condição do
        // WaitSet permanece disparada durante toda a janela.
        for i in 0..50 {
            ds.write_task_sync(&make_task(&format!("backlog-{i}")))?;
        }
    }

    let wakeups0 = ds.shared_waitset().driver_wakeups();
    let pauses0 = ds.shared_waitset().driver_hot_pauses();
    let restarts0 = ds.shared_waitset().driver_restarts();
    let registros = ds.shared_waitset().registration_count();
    // Marcadores para quem mede o tempo de CPU do processo por fora.
    eprintln!("WINDOW_START");
    let started = std::time::Instant::now();

    if !backlog && !idle && !empty {
        // 200 tasks espalhadas pela janela, no MESMO processo do driver
        // medido: é o waitset deste DataSpace que recebe as amostras.
        for i in 0..200 {
            ds.write_task_sync(&make_task(&format!("drain-{i}")))?;
            tokio::time::sleep(window / 200).await;
        }
    } else {
        tokio::time::sleep(window).await;
    }

    eprintln!("WINDOW_END");
    let elapsed = started.elapsed().as_secs_f64();
    let wakeups = ds.shared_waitset().driver_wakeups() - wakeups0;
    let restarts = ds.shared_waitset().driver_restarts() - restarts0;
    let pauses = ds.shared_waitset().driver_hot_pauses() - pauses0;
    if let Some(drain) = drain {
        drain.abort();
    }
    drop(_hold);

    // Primeira entrega depois do repouso: uma stream nova, o settle do match
    // e uma task publicada. Loop até a task certa — se o tópico for
    // transient-local, a stream nova pode receber as amostras anteriores.
    let mut stream = Box::pin(ds.stream_tasks());
    tokio::time::sleep(Duration::from_millis(300)).await;
    let t0 = std::time::Instant::now();
    ds.write_task_sync(&make_task("pos-repouso"))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut primeira_us = None;
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout_at(deadline, stream.next()).await {
            Ok(Some(t)) if t.task_id == "pos-repouso" => {
                primeira_us = Some(t0.elapsed().as_micros() as u64);
                break;
            }
            Ok(Some(_)) => {}
            _ => break,
        }
    }
    drop(stream);

    // O método inerente consome `self`; pelo trait dá para desligar via `Arc`.
    let t1 = std::time::Instant::now();
    DataSpaceApi::shutdown(&*ds).await?;
    let desligamento_us = t1.elapsed().as_micros() as u64;

    println!(
        "[waitset_backlog_probe] modo={mode} dominio={domain} janela_ms={window_ms} \
         wakeups={wakeups} wakeups_por_s={:.0} pausas_quentes={pauses} restarts={restarts} \
         registros={registros} primeira_entrega_us={} desligamento_us={desligamento_us}",
        wakeups as f64 / elapsed,
        primeira_us.map_or("sem_entrega".to_string(), |us| us.to_string())
    );
    Ok(())
}
