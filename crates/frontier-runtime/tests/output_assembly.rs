#![cfg(feature = "dds")]

//! Regressão da montagem do artefato a partir dos chunks de `TaskOutput`
//! (defeito encontrado na paridade M6/G19).
//!
//! Os engines publicam DELTAS: `is_final` marca a COMPLETUDE do stream, não
//! carrega o conteúdo completo. O runtime concatenava apenas os chunks com
//! `is_final`, então toda resposta em streaming era truncada ao último
//! delta no artefato (e no prompt dos nós consumidores).

use dds_contract::generated::dds_llm_orchestrator::TaskOutput;
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::in_memory::InMemoryDataSpace;
use dds_dataspace::workflow_space::{InMemoryWorkflowSpace, WorkflowSpaceLimits};
use luna_planner::adapter::{AdapterConfig, LunaPlannerAdapter};
use luna_planner::backend::MockBackend;
use luna_planner::proposal::PlanProposal;
use luna_planner::request::{build_request, AdminPolicy};
use luna_planner::tags::parse;
use luna_planner::wire::{frontier_decision_policy, tag_decision, to_intent, workflow_id_for};
use std::sync::Arc;
use workflow_engine::journal::Journal;
use workflow_engine::runtime::{EngineRuntime, RuntimeConfig};

const PROPOSAL: &str = r#"{
  "schema_version": "plan-proposal.v1",
  "status": "ready",
  "summary": "auditar e consolidar",
  "questions": [],
  "nodes": [
    {"node_id":"audit","title":"Auditar","instruction":"Audite estaticamente.",
     "action":"llm","capability":"security_audit","tool_id":null,"depends_on":[],
     "input_refs":[{"name":"pedido","source":"user","node_id":null,"output_key":"intent"}],
     "outputs":[{"key":"findings","type":"json"}]},
    {"node_id":"report","title":"Relatorio","instruction":"Consolide em Markdown.",
     "action":"llm","capability":"summarization","tool_id":null,"depends_on":["audit"],
     "input_refs":[{"name":"achados","source":"node","node_id":"audit","output_key":"findings"}],
     "outputs":[{"key":"report","type":"text"}]}
  ],
  "final_node_id": "report"
}"#;

fn journal_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("frontier-out-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn chunk(task_id: &str, seq: u32, content: &str, is_final: bool, now: u64) -> TaskOutput {
    TaskOutput {
        task_id: task_id.to_string(),
        seq_num: seq,
        content: content.to_string(),
        is_final,
        finish_reason: if is_final { 1 } else { 0 },
        agent_id: "agent-01".to_string(),
        token_count: 1,
        emitted_at_ns: now,
    }
}

/// Monta o runtime com o workflow admitido e a primeira task materializada;
/// devolve (runtime, dataspace, workflow_id, task_id do nó "audit").
async fn admitted_runtime(
    tag: &str,
) -> (
    EngineRuntime<InMemoryDataSpace, InMemoryWorkflowSpace>,
    Arc<InMemoryDataSpace>,
    String,
    String,
    u64,
) {
    let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, format!("req-{tag}"), vec![], vec![]).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    let intent = to_intent(&request, &policy, now);
    let decision = tag_decision(&intent, request.directives.qos_profile, now);
    let workflow_id = workflow_id_for(&request.request_id);

    let ds = Arc::new(InMemoryDataSpace::new());
    let ws = Arc::new(InMemoryWorkflowSpace::new(WorkflowSpaceLimits::default()));
    let backend = Arc::new(MockBackend::new(
        PlanProposal::from_json_str(PROPOSAL).expect("proposta valida"),
    ));
    let adapter = LunaPlannerAdapter::new(backend, AdapterConfig::default());
    adapter
        .requests_handle()
        .lock()
        .unwrap()
        .insert(workflow_id.clone(), request.clone());

    let dir = journal_dir(tag);
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        ..Default::default()
    };
    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    assert!(rt.on_decision(&decision).await.expect("decisao"));
    assert_eq!(rt.tick_scheduler().await.expect("scheduler"), 1);

    let tasks = ds.all_tasks().await.expect("tasks");
    let audit_task_id = tasks[0].task_id.clone();
    let _ = std::fs::remove_dir_all(&dir);
    (rt, ds, workflow_id, audit_task_id, now)
}

async fn conclude_task(ds: &Arc<InMemoryDataSpace>, task_id: &str, now: u64) {
    let tasks = ds.all_tasks().await.expect("tasks");
    let mut done = (**tasks
        .iter()
        .find(|t| t.task_id == task_id)
        .expect("task do no audit"))
    .clone();
    done.status = 3; // DONE
    done.assigned_agent = "agent-01".to_string();
    done.started_at_ns = now + 1;
    done.completed_at_ns = now + 2;
    ds.write_task(done).await.expect("write_task");
}

/// O artefato é a concatenação de TODOS os chunks, em ordem de `seq_num` —
/// mesmo quando o cache os entrega fora de ordem (pool de writers).
#[tokio::test]
async fn artifact_content_concatenates_every_streamed_chunk() {
    let (mut rt, ds, _wf, audit_task_id, now) = admitted_runtime("concat").await;
    conclude_task(&ds, &audit_task_id, now).await;
    // fora de ordem de propósito: seq 1 (final) antes de seq 0
    ds.write_task_output(chunk(&audit_task_id, 1, "CRITICOS", true, now + 2))
        .await
        .expect("write_task_output");
    ds.write_task_output(chunk(&audit_task_id, 0, "ACHADOS-", false, now + 1))
        .await
        .expect("write_task_output");

    assert_eq!(rt.tick_watch_tasks().await.expect("watch"), 1);
    assert_eq!(rt.tick_scheduler().await.expect("scheduler"), 1);

    let tasks = ds.all_tasks().await.expect("tasks");
    let report = tasks
        .iter()
        .find(|t| t.task_id != audit_task_id)
        .expect("task do no report");
    assert!(
        report.messages_json.contains("ACHADOS-CRITICOS"),
        "artefato truncado no prompt do consumidor: {}",
        report.messages_json
    );
}

/// Stream incompleto (buraco em `seq_num`, T-820-11) NUNCA vira artefato
/// truncado: depois do orçamento de ticks o nó falha de forma tipada.
#[tokio::test]
async fn incomplete_stream_fails_the_node_instead_of_storing_truncated_content() {
    let (mut rt, ds, _wf, audit_task_id, now) = admitted_runtime("gap").await;
    conclude_task(&ds, &audit_task_id, now).await;
    // só o chunk final chegou: falta o seq 0
    ds.write_task_output(chunk(&audit_task_id, 1, "CRITICOS", true, now + 2))
        .await
        .expect("write_task_output");

    for _ in 0..40 {
        rt.tick_watch_tasks().await.expect("watch");
    }
    // nada foi materializado para o consumidor com conteúdo parcial
    assert_eq!(
        rt.tick_scheduler().await.expect("scheduler"),
        0,
        "no falho nao pode materializar o consumidor"
    );
    let summary = rt.workflows_summary();
    assert!(
        summary
            .iter()
            .any(|(_, terminal, failed)| *terminal && failed.is_some()),
        "stream incompleto deveria falhar o workflow: {summary:?}"
    );
}

/// Com `output_wait_min_elapsed > 0`, uma rajada rápida de 40 ticks em <1 ms
/// (ex.: replay TransientLocal de outras tasks) NÃO falha o nó prematuramente
/// se o chunk final chegar dentro da janela mínima de relógio.
#[tokio::test]
async fn rapid_tick_burst_does_not_fail_node_before_min_elapsed_window() {
    let parsed = parse("---\n#qos:critical\n---\nAudite o projeto.\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-out-burst".into(), vec![], vec![]).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    let intent = to_intent(&request, &policy, now);
    let decision = tag_decision(&intent, request.directives.qos_profile, now);
    let workflow_id = workflow_id_for(&request.request_id);

    let ds = Arc::new(InMemoryDataSpace::new());
    let ws = Arc::new(InMemoryWorkflowSpace::new(WorkflowSpaceLimits::default()));
    let backend = Arc::new(MockBackend::new(
        PlanProposal::from_json_str(PROPOSAL).expect("proposta"),
    ));
    let adapter = LunaPlannerAdapter::new(backend, AdapterConfig::default());
    adapter
        .requests_handle()
        .lock()
        .unwrap()
        .insert(workflow_id.clone(), request);

    let dir = std::env::temp_dir().join(format!("frontier-out-burst-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        output_wait_min_elapsed: std::time::Duration::from_secs(5),
        ..Default::default()
    };
    let mut rt = EngineRuntime::new(ds.clone(), ws, journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    assert!(rt.on_decision(&decision).await.expect("decision"));
    assert_eq!(rt.tick_scheduler().await.expect("scheduler"), 1);
    let audit_task_id = ds.all_tasks().await.expect("tasks")[0].task_id.clone();

    conclude_task(&ds, &audit_task_id, now).await;
    // Rajada de 40 ticks sem o chunk final ainda no cache (< 5 s): não deve falhar.
    for _ in 0..40 {
        assert_eq!(rt.tick_watch_tasks().await.expect("watch"), 0);
    }
    assert!(
        rt.workflows_summary()
            .iter()
            .all(|(_, terminal, failed)| !*terminal && failed.is_none()),
        "rajada rapida nao deve falhar workflow antes da janela minima"
    );

    // Chunk final chega em seguida -> conclui imediatamente.
    ds.write_task_output(chunk(&audit_task_id, 0, "OK-POS-RAJADA", true, now + 2))
        .await
        .expect("write_task_output");
    assert_eq!(rt.tick_watch_tasks().await.expect("watch"), 1);
    assert_eq!(rt.tick_scheduler().await.expect("scheduler"), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
