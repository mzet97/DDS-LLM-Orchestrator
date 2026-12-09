#![cfg(feature = "dds")]

//! Caminho de fronteira offline (B3): intencao + decisao deterministica ->
//! adaptador Luna (mock) -> compilador -> dag::validate_candidate -> plano
//! publicado -> materializacao da primeira task.
//!
//! Backends in-memory; nenhum agente, nenhuma chamada de rede.

use dds_contract::generated::dds_llm_orchestrator::TaskOutput;
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::in_memory::InMemoryDataSpace;
use dds_dataspace::workflow_space::{InMemoryWorkflowSpace, WorkflowSpaceApi, WorkflowSpaceLimits};
use luna_planner::adapter::{AdapterConfig, LunaPlannerAdapter};
use luna_planner::backend::MockBackend;
use luna_planner::proposal::PlanProposal;
use luna_planner::request::{build_request, AdminPolicy};
use luna_planner::tags::parse;
use luna_planner::wire::{
    frontier_decision_policy, tag_decision, to_intent, workflow_id_for, CALIBRATION_REVISION,
};
use std::sync::atomic::Ordering;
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
    let dir = std::env::temp_dir().join(format!("frontier-rt-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[tokio::test]
async fn frontier_path_admits_plans_and_materializes() {
    let parsed = parse("---\n#qos:critical\n---\nAudite o projeto.\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-0001".into(), vec![], vec![]).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("epoch")
        .as_nanos() as u64;
    let intent = to_intent(&request, &policy, now);
    let decision = tag_decision(&intent, request.directives.qos_profile, now);
    let workflow_id = workflow_id_for(&request.request_id);

    let ds = Arc::new(InMemoryDataSpace::new());
    let ws = Arc::new(InMemoryWorkflowSpace::new(WorkflowSpaceLimits::default()));

    let backend = Arc::new(MockBackend::new(
        PlanProposal::from_json_str(PROPOSAL).expect("proposta valida"),
    ));
    let calls = backend.calls.clone();
    let adapter = LunaPlannerAdapter::new(backend, AdapterConfig::default());
    adapter
        .requests_handle()
        .lock()
        .unwrap()
        .insert(workflow_id.clone(), request.clone());

    let dir = journal_dir("admit");
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        ..Default::default()
    };

    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);

    rt.on_intent(&intent).await.expect("intent");
    let admitted = rt.on_decision(&decision).await.expect("decisao");
    assert!(admitted, "decisao deterministica com pin deve ser admitida");

    // O planejador foi chamado exatamente uma vez (nunca em recovery).
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let published = rt.tick_scheduler().await.expect("scheduler");
    assert_eq!(published, 1, "so o no sem dependencias materializa");

    let tasks = ds.all_tasks().await.expect("tasks");
    assert_eq!(tasks.len(), 1);
    assert!(tasks[0].task_id.starts_with("laya1-"));
    assert_eq!(tasks[0].priority, 10, "critical => prioridade 10");
    assert!(
        !tasks[0].messages_json.is_empty(),
        "prompt nao pode estar vazio"
    );

    let plan = ws
        .read_plan(&workflow_id, 1)
        .await
        .expect("read_plan")
        .expect("plano publicado");
    assert_eq!(plan.nodes.len(), 2);
    let first = plan.nodes.iter().next().expect("primeiro no");
    assert_eq!(first.node_id.to_string(), "audit");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn without_pin_nothing_is_materialized() {
    let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-0002".into(), vec![], vec![]).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("epoch")
        .as_nanos() as u64;
    let intent = to_intent(&request, &policy, now);
    let decision = tag_decision(&intent, request.directives.qos_profile, now);
    let workflow_id = workflow_id_for(&request.request_id);

    let ds = Arc::new(InMemoryDataSpace::new());
    let ws = Arc::new(InMemoryWorkflowSpace::new(WorkflowSpaceLimits::default()));
    let backend = Arc::new(MockBackend::new(
        PlanProposal::from_json_str(PROPOSAL).expect("proposta valida"),
    ));
    let calls = backend.calls.clone();
    let adapter = LunaPlannerAdapter::new(backend, AdapterConfig::default());
    adapter
        .requests_handle()
        .lock()
        .unwrap()
        .insert(workflow_id.clone(), request.clone());

    let dir = journal_dir("shadow");
    let journal = Journal::open(&dir).expect("journal");
    // sem pin: shadow
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(false),
        ..Default::default()
    };

    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    let admitted = rt.on_decision(&decision).await.expect("decisao");
    assert!(!admitted, "sem pin nada e admitido");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "planner nao e chamado em shadow"
    );
    assert!(ds.all_tasks().await.expect("tasks").is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn missing_canonical_request_is_fail_closed() {
    let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-0003".into(), vec![], vec![]).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("epoch")
        .as_nanos() as u64;
    let intent = to_intent(&request, &policy, now);
    let decision = tag_decision(&intent, request.directives.qos_profile, now);

    let ds = Arc::new(InMemoryDataSpace::new());
    let ws = Arc::new(InMemoryWorkflowSpace::new(WorkflowSpaceLimits::default()));
    let backend = Arc::new(MockBackend::new(
        PlanProposal::from_json_str(PROPOSAL).expect("proposta valida"),
    ));
    let adapter = LunaPlannerAdapter::new(backend, AdapterConfig::default());
    // NENHUM request canonico no mapa: o adaptador deve falhar.

    let dir = journal_dir("norequest");
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        ..Default::default()
    };

    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    let err = rt.on_decision(&decision).await.expect_err("deve falhar");
    assert!(
        err.to_string().contains("Workflow.Request"),
        "erro inesperado: {err}"
    );
    assert!(ds.all_tasks().await.expect("tasks").is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn calibration_pin_constant_is_stable() {
    assert_eq!(CALIBRATION_REVISION, "frontier:dag:qos-tag:v1");
}

const TWO_INDEPENDENT: &str = r#"{
  "schema_version": "plan-proposal.v1",
  "status": "ready",
  "summary": "dois nos independentes",
  "questions": [],
  "nodes": [
    {"node_id":"audit","title":"Auditar","instruction":"Audite.",
     "action":"llm","capability":"security_audit","tool_id":null,"depends_on":[],
     "input_refs":[{"name":"p","source":"user","node_id":null,"output_key":"intent"}],
     "outputs":[{"key":"findings","type":"json"}]},
    {"node_id":"tests","title":"Testes","instruction":"Revise.",
     "action":"llm","capability":"unit_testing","tool_id":null,"depends_on":[],
     "input_refs":[{"name":"p","source":"user","node_id":null,"output_key":"intent"}],
     "outputs":[{"key":"gaps","type":"json"}]}
  ],
  "final_node_id": "audit"
}"#;

/// B3.8: o teto de paralelismo limita a materializacao por tick.
#[tokio::test]
async fn max_parallelism_caps_materialization() {
    let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-cap".into(), vec![], vec![]).unwrap();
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
        PlanProposal::from_json_str(TWO_INDEPENDENT).expect("proposta valida"),
    ));
    let adapter = LunaPlannerAdapter::new(backend, AdapterConfig::default());
    adapter
        .requests_handle()
        .lock()
        .unwrap()
        .insert(workflow_id.clone(), request.clone());

    let dir = journal_dir("cap");
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        max_parallelism: Some(1),
        ..Default::default()
    };

    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    assert!(rt.on_decision(&decision).await.expect("decisao"));

    // dois nos prontos, teto 1: materializa um
    let first = rt.tick_scheduler().await.expect("scheduler");
    assert_eq!(first, 1, "teto de 1 no em voo");
    assert_eq!(ds.all_tasks().await.expect("tasks").len(), 1);

    // segundo tick: o no em voo ocupa o teto, nada novo materializa
    let second = rt.tick_scheduler().await.expect("scheduler");
    assert_eq!(second, 0, "teto atingido");
    assert_eq!(ds.all_tasks().await.expect("tasks").len(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

/// Sem teto (default legado) os dois nos prontos materializam no mesmo tick.
#[tokio::test]
async fn without_cap_both_ready_nodes_materialize() {
    let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-nocap".into(), vec![], vec![]).unwrap();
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
        PlanProposal::from_json_str(TWO_INDEPENDENT).expect("proposta valida"),
    ));
    let adapter = LunaPlannerAdapter::new(backend, AdapterConfig::default());
    adapter
        .requests_handle()
        .lock()
        .unwrap()
        .insert(workflow_id.clone(), request.clone());

    let dir = journal_dir("nocap");
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        ..Default::default()
    };
    // max_parallelism = None (default)

    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    assert!(rt.on_decision(&decision).await.expect("decisao"));
    assert_eq!(rt.tick_scheduler().await.expect("scheduler"), 2);
    assert_eq!(ds.all_tasks().await.expect("tasks").len(), 2);

    let _ = std::fs::remove_dir_all(&dir);
}

/// B3.11 (parte 2): o recovery reidrata do plano PERSISTIDO — o planner
/// nunca é rechamado (nem com request canônico ausente no novo processo).
#[tokio::test]
async fn recovery_rehydrates_persisted_plan_without_calling_planner() {
    let parsed = parse("---\n#qos:critical\n---\nAudite o projeto.\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-rec".into(), vec![], vec![]).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    let intent = to_intent(&request, &policy, now);
    let decision = tag_decision(&intent, request.directives.qos_profile, now);
    let workflow_id = workflow_id_for(&request.request_id);

    let ds = Arc::new(InMemoryDataSpace::new());
    let ws = Arc::new(InMemoryWorkflowSpace::new(WorkflowSpaceLimits::default()));
    let dir = journal_dir("recover");

    // processo 1: admite (planner chamado 1x) e "crasha" antes do scheduler
    {
        let backend = Arc::new(MockBackend::new(
            PlanProposal::from_json_str(PROPOSAL).expect("proposta valida"),
        ));
        let calls = backend.calls.clone();
        let adapter = LunaPlannerAdapter::new(backend, AdapterConfig::default());
        adapter
            .requests_handle()
            .lock()
            .unwrap()
            .insert(workflow_id.clone(), request.clone());
        let journal = Journal::open(&dir).expect("journal");
        let cfg = RuntimeConfig {
            decision_policy: frontier_decision_policy(true),
            ..Default::default()
        };
        let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
        rt.on_intent(&intent).await.expect("intent");
        assert!(rt.on_decision(&decision).await.expect("decisao"));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    } // drop = crash do processo

    // processo 2: recovery a partir do plano persistido
    let backend2 = Arc::new(MockBackend::new(
        PlanProposal::from_json_str(PROPOSAL).expect("proposta valida"),
    ));
    let calls2 = backend2.calls.clone();
    let adapter2 = LunaPlannerAdapter::new(backend2, AdapterConfig::default());
    // NENHUM request canônico: replanejar aqui falharia (fail-closed).
    let journal2 = Journal::open(&dir).expect("journal reaberto");
    let cfg2 = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        ..Default::default()
    };
    let mut rt2 = EngineRuntime::new(ds.clone(), ws.clone(), journal2, Box::new(adapter2), cfg2);

    let recovered = rt2.recover_from_journal().await.expect("recovery");
    assert_eq!(recovered, 1, "workflow admitido é reidratado do journal");
    assert_eq!(
        calls2.load(Ordering::SeqCst),
        0,
        "o planner NUNCA é rechamado no recovery"
    );

    let plan = ws
        .read_plan(&workflow_id, 1)
        .await
        .expect("read_plan")
        .expect("plano republicado");
    assert_eq!(plan.nodes.len(), 2);
    assert_eq!(
        plan.effective_decision_id.to_string(),
        decision.decision_id.to_string(),
        "decisão efetiva vem do journal, não é sintetizada"
    );
    assert!(!plan.plan_hash.to_string().is_empty(), "hash real do plano");

    // o scheduler materializa a partir do estado reidratado
    assert_eq!(rt2.tick_scheduler().await.expect("scheduler"), 1);
    assert_eq!(ds.all_tasks().await.expect("tasks").len(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

/// B3.11 (parte 2): workflow admitido SEM plano persistido é FAILED com
/// RC_INVALID_PLAN — nada é replanejado, publicado ou materializado.
#[tokio::test]
async fn admitted_without_persisted_plan_fails_with_invalid_plan() {
    let ds = Arc::new(InMemoryDataSpace::new());
    let ws = Arc::new(InMemoryWorkflowSpace::new(WorkflowSpaceLimits::default()));
    let dir = journal_dir("noplan");
    let journal = Journal::open(&dir).expect("journal");
    // admissão direta no journal: intent + decisão, SEM plano persistido
    journal
        .admit_workflow(
            "wf-noplan",
            "req-noplan",
            "dec-noplan",
            "hash-np",
            "accept",
            1_000,
            100,
            "prompt",
            1,
            0,
            1,
            1,
            1,
            1,
            "",
        )
        .expect("admissao");

    let backend = Arc::new(MockBackend::new(
        PlanProposal::from_json_str(PROPOSAL).expect("proposta valida"),
    ));
    let calls = backend.calls.clone();
    let adapter = LunaPlannerAdapter::new(backend, AdapterConfig::default());
    let mut rt = EngineRuntime::new(
        ds.clone(),
        ws.clone(),
        journal,
        Box::new(adapter),
        RuntimeConfig::default(),
    );

    let recovered = rt.recover_from_journal().await.expect("recovery");
    assert_eq!(recovered, 0, "sem plano persistido nada é reidratado");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "recovery não replaneja");

    let state = ws
        .read_state("wf-noplan", 1)
        .await
        .expect("read_state")
        .expect("estado de falha publicado");
    assert_eq!(state.status, 5, "WS_FAILED");
    assert_eq!(state.reason_code, 11, "RC_INVALID_PLAN");
    assert_eq!(
        state.effective_decision_id.to_string(),
        "dec-noplan",
        "decisão efetiva reidratada do journal"
    );
    assert!(
        ws.read_plan("wf-noplan", 1)
            .await
            .expect("read_plan")
            .is_none(),
        "nenhum plano é inventado"
    );
    assert_eq!(
        rt.tick_scheduler().await.expect("scheduler"),
        0,
        "workflow terminal não materializa"
    );
    assert!(ds.all_tasks().await.expect("tasks").is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

/// B3.6: o Plan publicado carrega identidade REAL (hash, decisão efetiva,
/// perfil de QoS aceito) e os inputs declarados pelos nós.
#[tokio::test]
async fn published_plan_carries_real_identity_and_inputs() {
    let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-ident".into(), vec![], vec![]).unwrap();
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

    let dir = journal_dir("ident");
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        ..Default::default()
    };
    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    assert!(rt.on_decision(&decision).await.expect("decisao"));

    let plan = ws
        .read_plan(&workflow_id, 1)
        .await
        .expect("read_plan")
        .expect("plano publicado");
    assert_eq!(
        plan.plan_hash.to_string().len(),
        64,
        "sha256 hex do plano compilado"
    );
    assert_eq!(
        plan.effective_decision_id.to_string(),
        decision.decision_id.to_string()
    );
    assert_eq!(
        plan.qos_profile, decision.qos_profile,
        "perfil de QoS aceito vai para o Plan"
    );

    let report = plan
        .nodes
        .iter()
        .find(|n| n.node_id.to_string() == "report")
        .expect("nó report");
    let input = report.inputs.iter().next().expect("input declarado");
    assert_eq!(input.producer_node_id.to_string(), "audit");
    assert_eq!(input.output_name.to_string(), "findings");

    let state = ws
        .read_state(&workflow_id, 1)
        .await
        .expect("read_state")
        .expect("estado publicado");
    assert_eq!(
        state.plan_hash.to_string(),
        plan.plan_hash.to_string(),
        "Plan e State compartilham o mesmo hash"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// B3.3/B3.4: o nó consumidor recebe no prompt os artefatos resolvidos dos
/// `inputs` declarados, e a projeção de estado carrega os outputs + o agente
/// que efetivamente assumiu a task.
#[tokio::test]
async fn downstream_node_receives_resolved_artifact_input() {
    let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-inputs".into(), vec![], vec![]).unwrap();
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

    let dir = journal_dir("inputs");
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        ..Default::default()
    };
    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    assert!(rt.on_decision(&decision).await.expect("decisao"));
    assert_eq!(rt.tick_scheduler().await.expect("scheduler"), 1);

    // agente fictício conclui a task do nó "audit"
    let tasks = ds.all_tasks().await.expect("tasks");
    let mut done = (*tasks[0]).clone();
    let audit_task_id = done.task_id.clone();
    done.status = 3; // DONE
    done.assigned_agent = "agent-01".to_string();
    done.started_at_ns = now + 1;
    done.completed_at_ns = now + 2;
    ds.write_task(done).await.expect("write_task");
    ds.write_task_output(TaskOutput {
        task_id: audit_task_id.clone(),
        seq_num: 0,
        content: "ACHADOS-CRITICOS".to_string(),
        is_final: true,
        finish_reason: 1,
        agent_id: "agent-01".to_string(),
        token_count: 7,
        emitted_at_ns: now + 2,
    })
    .await
    .expect("write_task_output");

    assert_eq!(rt.tick_watch_tasks().await.expect("watch"), 1);
    // o nó dependente materializa com o artefato resolvido no prompt
    assert_eq!(rt.tick_scheduler().await.expect("scheduler"), 1);
    let tasks = ds.all_tasks().await.expect("tasks");
    let report = tasks
        .iter()
        .find(|t| t.task_id != audit_task_id)
        .expect("task do nó report");
    assert!(
        report.messages_json.contains("ACHADOS-CRITICOS"),
        "prompt sem o artefato do produtor: {}",
        report.messages_json
    );
    assert!(
        report.messages_json.contains("audit.findings"),
        "prompt sem a referência do input declarado"
    );

    // a projeção de estado carrega o output e o agente que assumiu
    let state = ws
        .read_state(&workflow_id, 1)
        .await
        .expect("read_state")
        .expect("estado publicado");
    let audit = state
        .nodes
        .iter()
        .find(|n| n.node_id.to_string() == "audit")
        .expect("nó audit");
    assert_eq!(audit.assigned_agent_id.to_string(), "agent-01");
    assert_eq!(audit.started_at_ns, now + 1);
    assert_eq!(audit.completed_at_ns, now + 2);
    assert_eq!(audit.outputs.len(), 1, "artefato projetado no estado");
    let out = audit.outputs.iter().next().expect("output");
    assert_eq!(out.name.to_string(), "findings");
    assert_eq!(out.source_task_id.to_string(), audit_task_id);

    let _ = std::fs::remove_dir_all(&dir);
}

/// B3.5: estourar o teto de prompt é falha tipada (RC_INVALID_INPUT) —
/// nada é materializado nem reservado.
#[tokio::test]
async fn prompt_ceiling_fails_closed_without_materializing() {
    let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-ceiling".into(), vec![], vec![]).unwrap();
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

    let dir = journal_dir("ceiling");
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        max_prompt_bytes: 8, // teto absurdamente baixo
        ..Default::default()
    };
    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    assert!(rt.on_decision(&decision).await.expect("decisao"));

    assert_eq!(
        rt.tick_scheduler().await.expect("scheduler"),
        0,
        "nada é materializado com prompt acima do teto"
    );
    assert!(ds.all_tasks().await.expect("tasks").is_empty());
    let state = ws
        .read_state(&workflow_id, 1)
        .await
        .expect("read_state")
        .expect("estado de falha publicado");
    assert_eq!(state.status, 5, "WS_FAILED");
    assert_eq!(state.reason_code, 1, "RC_INVALID_INPUT");

    let _ = std::fs::remove_dir_all(&dir);
}

/// B3.10: `plan_only` publica o plano e NENHUMA Task até aprovação
/// explícita (critério de aceitação: nenhuma task em plan_only).
#[tokio::test]
async fn plan_only_publishes_plan_and_zero_tasks_until_approved() {
    let parsed = parse("---\n#qos:critical\n#approval:plan_only\n---\ntexto\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-planonly".into(), vec![], vec![]).unwrap();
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

    let dir = journal_dir("planonly");
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        ..Default::default()
    };
    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    assert!(rt.on_decision(&decision).await.expect("decisao"));

    assert!(
        ws.read_plan(&workflow_id, 1)
            .await
            .expect("read_plan")
            .is_some(),
        "o plano é publicado"
    );
    assert_eq!(
        rt.tick_scheduler().await.expect("scheduler"),
        0,
        "plan_only não materializa nada"
    );
    assert!(ds.all_tasks().await.expect("tasks").is_empty());
    let state = ws
        .read_state(&workflow_id, 1)
        .await
        .expect("read_state")
        .expect("estado publicado");
    assert_eq!(state.status, 2, "WS_WAITING_PLAN (aguardando aprovação)");

    // aprovação explícita libera a execução
    assert!(rt.approve_workflow(&workflow_id).await.expect("approve"));
    assert_eq!(rt.tick_scheduler().await.expect("scheduler"), 1);
    assert_eq!(ds.all_tasks().await.expect("tasks").len(), 1);
    assert!(
        !rt.approve_workflow(&workflow_id).await.expect("approve"),
        "aprovação é idempotente"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// B3.12: a chamada ao planejador entra no orçamento agregado (reserva) e
/// fica registrada para auditoria.
#[tokio::test]
async fn planner_call_is_reserved_and_recorded() {
    let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-plcall".into(), vec![], vec![]).unwrap();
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

    let dir = journal_dir("plcall");
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        ..Default::default()
    };
    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    assert!(rt.on_decision(&decision).await.expect("decisao"));

    let call = rt
        .planner_call(&workflow_id, 1)
        .expect("chamada registrada");
    assert_eq!(call.microunits_reserved, 1);
    let (teto, reservado, _consumido) = rt.budget_status(&workflow_id).expect("orçamento");
    assert!(reservado >= 1, "a reserva do planner entra no agregado");
    assert!(teto >= reservado, "reserva nunca excede o teto");

    let _ = std::fs::remove_dir_all(&dir);
}
