//! O cache de `TaskOutput` num fluxo contínuo de IDs (fase 914, T-914-08b).
//!
//! O cache de saídas tinha o mesmo teto de chaves do cache de tasks e nenhuma
//! evicção: uma chave só saía quando a tarefa saía do mapa de tasks. Numa
//! corrida em que as saídas chegam depois de a tarefa já ter saído (o leitor de
//! saídas atrasado em relação ao de tasks), a chave nasce de novo e não sai
//! nunca; no teto, todo bloco de tarefa nova era recusado — inclusive o de
//! tarefa ativa, que é saída perdida em streaming (medido no E2 da T02:
//! `rejections_by_kind=Outputs=1209` no cliente, a 128 workers).
//!
//! Aqui a capacidade é pequena (64, por `DDS_MAX_TASKS_IN_CACHE`) e o fluxo tem
//! 5 000 tarefas, cada uma com a amostra da task (DONE) e um bloco: o bloco de
//! toda tarefa tem de ser entregue ao assinante, nada é recusado, o cache fica
//! no teto e a recusa é contada por estado da tarefa (terminal, ausente, ativa).
//!
//! Domínio 211 (livre no workspace e na lib); só uma execução com DDS por vez
//! na LAN. Rode com:
//! `CYCLONEDDS_STATIC=1 cargo test -p dds-dataspace --features dds --test output_cache_flow`
#![cfg(feature = "dds")]

use dds_contract::generated::dds_llm_orchestrator::{Task, TaskOutput};
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::cache::MAX_TASKS_IN_CACHE_ENV;
use dds_dataspace::DataSpace;
use futures::StreamExt;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DOMAIN: u32 = 211;
const CAP: usize = 64;
const DONE: i32 = 3;

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}

fn task(id: &str, completed_at_ns: u64) -> Task {
    Task {
        task_id: id.into(),
        client_id: "output-cache-flow".into(),
        assigned_agent: "agent-01".into(),
        target_agent: String::new(),
        model_required: 0,
        model_name: "qwen".into(),
        messages_json: "[]".into(),
        temperature: 0.7,
        max_tokens: 8,
        stream: false,
        status: DONE,
        priority: 5,
        created_at_ns: 1,
        assigned_at_ns: 2,
        started_at_ns: 3,
        completed_at_ns,
        deadline_ns: 0,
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

fn bloco(task_id: &str) -> TaskOutput {
    TaskOutput {
        task_id: task_id.into(),
        seq_num: 0,
        content: "b".into(),
        is_final: true,
        finish_reason: 0,
        agent_id: "agent-01".into(),
        token_count: 1,
        emitted_at_ns: 1,
    }
}

/// Fluxo contínuo: 5 000 tarefas, cada uma com a task e um bloco, com o cache
/// em 64 chaves. Todo bloco chega ao assinante e nada é recusado.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn blocos_de_fluxo_continuo_sao_entregues_com_o_cache_pequeno() {
    const N: u64 = 5_000;
    // A capacidade é lida na criação do `DataSpace`.
    std::env::set_var(MAX_TASKS_IN_CACHE_ENV, CAP.to_string());

    let ds_pub = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let ds_sub = DataSpace::new(DOMAIN, DataSpace::STRENGTH_ORCHESTRATOR).unwrap();
    let caches = Arc::new(ds_sub.caches());
    assert_eq!(
        caches.max_tasks(),
        CAP,
        "a capacidade do teste não foi aplicada"
    );

    // O assinante consome os dois streams, como um processo de verdade: as
    // tasks entram no cache (e saem dele sob pressão, levando os blocos) e os
    // blocos contam assim que são entregues.
    let entregues = Arc::new(Mutex::new(BTreeSet::new()));
    let mut outs = Box::pin(ds_sub.stream_task_outputs());
    let mut tasks = Box::pin(ds_sub.stream_tasks());
    let contador = Arc::clone(&entregues);
    let leitor_outs = tokio::spawn(async move {
        while let Some(o) = outs.next().await {
            contador.lock().unwrap().insert(o.task_id.clone());
        }
    });
    let leitor_tasks = tokio::spawn(async move { while tasks.next().await.is_some() {} });
    // Casamento dos participantes (como em `tests/streams.rs`).
    tokio::time::sleep(Duration::from_millis(2000)).await;

    let t0 = Instant::now();
    for i in 0..N {
        let id = format!("bloco-{i}");
        ds_pub.write_task_sync(&task(&id, now_ns() + i)).unwrap();
        ds_pub.write_task_output(bloco(&id)).await.unwrap();
    }
    let publicacao = t0.elapsed();

    // Espera o último bloco chegar (ou 120 s sem entrega nova).
    let mut ultimo_progresso = Instant::now();
    let mut vistos = 0usize;
    loop {
        let agora = entregues.lock().unwrap().len();
        if agora > vistos {
            vistos = agora;
            ultimo_progresso = Instant::now();
        }
        if vistos >= N as usize || ultimo_progresso.elapsed() > Duration::from_secs(120) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let stats = caches.output_cache_stats();
    let [terminal, ausente, ativa] = stats.keys_rejected;
    println!(
        "[914] fluxo de saídas: {} tarefas publicadas em {:.1?}; {} blocos entregues de {}; \
         outputs_len={} (teto {}); recusas por estado da tarefa: terminal={}, ausente={}, ativa={}; \
         tasks_len={}",
        N,
        publicacao,
        vistos,
        N,
        stats.outputs_len,
        CAP,
        terminal,
        ausente,
        ativa,
        caches.task_cache_stats().tasks_len,
    );

    leitor_outs.abort();
    leitor_tasks.abort();
    ds_sub.shutdown().await.unwrap();
    ds_pub.shutdown().await.unwrap();

    assert_eq!(
        vistos, N as usize,
        "bloco de tarefa não entregue ao assinante"
    );
    assert_eq!(
        stats.keys_rejected,
        [0, 0, 0],
        "fluxo contínuo não pode recusar bloco de tarefa nova"
    );
    assert!(
        stats.outputs_len <= CAP + 2,
        "o cache de saídas ficou no teto: {}",
        stats.outputs_len
    );
}
