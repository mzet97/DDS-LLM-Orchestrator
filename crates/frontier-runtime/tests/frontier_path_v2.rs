#![cfg(feature = "dds")]

//! Caminho ATIVO cloud-only (v2): plan-proposal.v2 com tier por nó ->
//! compilador v2 -> modelo resolvido pelo CATÁLOGO -> Workflow.Plan v1.
//!
//! Backends in-memory; nenhum agente, nenhuma chamada de rede e nenhum gasto.

use dds_dataspace::in_memory::InMemoryDataSpace;
use dds_dataspace::workflow_space::{InMemoryWorkflowSpace, WorkflowSpaceApi, WorkflowSpaceLimits};
use dds_dataspace::workflow_space_v2::{
    InMemoryWorkflowSpaceV2, WorkflowSpaceV2Api, WorkflowSpaceV2Limits,
};
use dds_dataspace::workflow_space_v3::{
    InMemoryWorkflowSpaceV3, WorkflowSpaceV3Api, WorkflowSpaceV3Limits,
};
use frontier_runtime::{
    build_backend_v2, load_catalog, publish_node_tiers, publish_plan_meta,
    tier_choice_from_ordinal, FrontierRunConfig, PlannerKind,
};
use luna_planner::adapter_v2::{AdapterConfigV2, LunaPlannerAdapterV2};
use luna_planner::backend_openrouter::MockBackendV2;
use luna_planner::plan_meta::{approval_state_for, PlanMetaContext};
use luna_planner::proposal_v2::PlanProposalV2;
use luna_planner::request::{build_request, AdminPolicy};
use luna_planner::request_v2::TierChoice;
use luna_planner::tags::parse;
use luna_planner::wire::{frontier_decision_policy, tag_decision, to_intent, workflow_id_for};
use openrouter::{ModelCatalog, Tier};
use std::sync::Arc;
use workflow_engine::journal::Journal;
use workflow_engine::runtime::{EngineRuntime, RuntimeConfig};

const PROPOSAL_V2: &str = r#"{
  "schema_version": "plan-proposal.v2",
  "status": "ready",
  "summary": "auditar e consolidar",
  "questions": [],
  "nodes": [
    {"node_id":"audit","title":"Auditar","instruction":"Audite estaticamente.",
     "action":"llm","capability":"analysis","tool_id":null,"depends_on":[],
     "input_refs":[{"name":"pedido","source":"user","node_id":null,"output_key":"intent"}],
     "outputs":[{"key":"findings","type":"json"}],
     "difficulty_tier":"advanced","tier_rationale":"analise multietapa"},
    {"node_id":"report","title":"Relatorio","instruction":"Consolide em Markdown.",
     "action":"llm","capability":"summarization","tool_id":null,"depends_on":["audit"],
     "input_refs":[{"name":"achados","source":"node","node_id":"audit","output_key":"findings"}],
     "outputs":[{"key":"report","type":"text"}],
     "difficulty_tier":"low","tier_rationale":null}
  ],
  "final_node_id": "report"
}"#;

fn catalog() -> ModelCatalog {
    load_catalog(std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../config/models.openrouter.toml"
    )))
    .expect("catalogo de modelos")
}

fn journal_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("frontier-v2-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("epoch")
        .as_nanos() as u64
}

/// Monta o runtime v2 (adaptador + backend mock) e devolve tudo o que o
/// teste precisa para inspecionar o plano publicado.
async fn admit_v2(
    tag: &str,
    user_tier: Option<TierChoice>,
) -> (
    String,
    Arc<InMemoryDataSpace>,
    Arc<InMemoryWorkflowSpace>,
    std::path::PathBuf,
) {
    let parsed = parse(
        "---
#qos:critical
---
Audite o projeto.
",
    )
    .unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, format!("req-{tag}"), vec![], vec![]).unwrap();
    let now = now_ns();
    let intent = to_intent(&request, &policy, now);
    let decision = tag_decision(&intent, request.directives.qos_profile, now);
    let workflow_id = workflow_id_for(&request.request_id);

    let ds = Arc::new(InMemoryDataSpace::new());
    let ws = Arc::new(InMemoryWorkflowSpace::new(WorkflowSpaceLimits::default()));
    let backend = Arc::new(MockBackendV2::new(
        PlanProposalV2::from_json_str(PROPOSAL_V2).expect("proposta v2 valida"),
    ));
    let adapter = LunaPlannerAdapterV2::new(backend, AdapterConfigV2::with_catalog(catalog()));
    adapter
        .requests_handle()
        .lock()
        .unwrap()
        .insert(workflow_id.clone(), request.clone());
    if let Some(t) = user_tier {
        adapter
            .tiers_handle()
            .lock()
            .unwrap()
            .insert(workflow_id.clone(), t);
    }

    let dir = journal_dir(tag);
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        ..Default::default()
    };
    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    assert!(rt.on_decision(&decision).await.expect("decisao"));

    (workflow_id, ds, ws, dir)
}

fn node_model(
    plan: &dds_contract::workflow::dds_llm_workflow_v1::WorkflowPlan,
    node_id: &str,
) -> String {
    plan.nodes
        .iter()
        .find(|n| n.node_id.to_string() == node_id)
        .unwrap_or_else(|| panic!("no {node_id} ausente"))
        .model_id
        .to_string()
}

/// Tier proposto pelo Luna -> modelo resolvido pelo CATÁLOGO (nunca pelo
/// texto da proposta).
#[tokio::test]
async fn proposed_tier_resolves_model_from_catalog() {
    let (workflow_id, _ds, ws, dir) = admit_v2("auto", None).await;
    let plan = ws
        .read_plan(&workflow_id, 1)
        .await
        .expect("read_plan")
        .expect("plano publicado");
    let cat = catalog();
    assert_eq!(node_model(&plan, "audit"), cat.model_for(Tier::Advanced));
    assert_eq!(node_model(&plan, "report"), cat.model_for(Tier::Low));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Tier explícito do usuário é IMUTÁVEL: prevalece sobre a proposta do Luna.
#[tokio::test]
async fn explicit_user_tier_overrides_the_proposal() {
    let (workflow_id, _ds, ws, dir) = admit_v2("fixed", Some(TierChoice::Low)).await;
    let plan = ws
        .read_plan(&workflow_id, 1)
        .await
        .expect("read_plan")
        .expect("plano publicado");
    let cat = catalog();
    let expected = cat.model_for(Tier::Low);
    assert_eq!(node_model(&plan, "audit"), expected);
    assert_eq!(node_model(&plan, "report"), expected);
    let _ = std::fs::remove_dir_all(&dir);
}

/// O plano compilado v2 (ExecutionPlan + plan_hash) fica disponível para a
/// projeção de PlanMeta (W4) e para auditoria.
#[tokio::test]
async fn compiled_v2_plan_is_retrievable_for_audit() {
    let (workflow_id, _ds, _ws, dir) = admit_v2("compiled", None).await;
    // o plano publicado existe e o journal persistiu o candidato compilado
    let journal = Journal::open(&dir).expect("journal reaberto");
    let stored = journal
        .load_plan_entry(&workflow_id, 1)
        .expect("load_plan")
        .expect("plano persistido");
    assert_eq!(stored.plan_hash.len(), 64, "sha256 hex do plano compilado");
    let _ = std::fs::remove_dir_all(&dir);
}

/// W4: o `Workflow.PlanMeta` (v2) é publicado a partir do plano compilado —
/// superconjunto correlacionado por (workflow_id, plan_revision).
/// NOTA: `plan_hash` do PlanMeta é o digest do ExecutionPlan v2 (contrato);
/// o `Workflow.Plan` v1 publica o digest do CANDIDATO persistido — os dois
/// digests são de artefatos diferentes (divergência registrada em tasks.md).
#[tokio::test]
async fn plan_meta_is_published_from_the_compiled_plan() {
    let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-meta".into(), vec![], vec![]).unwrap();
    let now = now_ns();
    let intent = to_intent(&request, &policy, now);
    let decision = tag_decision(&intent, request.directives.qos_profile, now);
    let workflow_id = workflow_id_for(&request.request_id);

    let ds = Arc::new(InMemoryDataSpace::new());
    let ws = Arc::new(InMemoryWorkflowSpace::new(WorkflowSpaceLimits::default()));
    let backend = Arc::new(MockBackendV2::new(
        PlanProposalV2::from_json_str(PROPOSAL_V2).expect("proposta v2 valida"),
    ));
    let adapter = LunaPlannerAdapterV2::new(backend, AdapterConfigV2::with_catalog(catalog()));
    adapter
        .requests_handle()
        .lock()
        .unwrap()
        .insert(workflow_id.clone(), request.clone());
    let compiled_handle = adapter.compiled_handle();

    let dir = journal_dir("meta");
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        ..Default::default()
    };
    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    assert!(rt.on_decision(&decision).await.expect("decisao"));

    let compiled = compiled_handle
        .lock()
        .unwrap()
        .get(&workflow_id)
        .cloned()
        .expect("plano compilado v2");

    let v2 = InMemoryWorkflowSpaceV2::new(WorkflowSpaceV2Limits::default());
    let ctx = PlanMetaContext {
        plan_revision: 1,
        intent_revision: intent.intent_revision,
        effective_decision_id: decision.decision_id.to_string(),
        approval_state: approval_state_for(compiled.execution_plan.status),
        workflow_qos_profile: decision.qos_profile,
        max_parallelism: request.directives.max_parallelism,
        created_at_ns: now,
    };
    publish_plan_meta(&v2, &compiled, ctx)
        .await
        .expect("plan meta");

    let meta = v2
        .read_plan_meta(&workflow_id, 1)
        .await
        .expect("read_plan_meta")
        .expect("plan meta publicado");
    assert_eq!(meta.plan_hash.to_string(), compiled.plan_hash);
    assert_eq!(meta.planner_model.to_string(), "mock");
    assert_eq!(meta.nodes.len(), 2);
    assert_eq!(meta.approval_state, 0, "plano pronto para executar");
    let audit = meta
        .nodes
        .iter()
        .find(|n| n.node_id.to_string() == "audit")
        .expect("nó audit");
    assert_eq!(audit.action, 0, "llm");
    assert_eq!(audit.effective_qos_profile, 1, "critical");
    let input = audit.input_refs.iter().next().expect("input_ref");
    assert_eq!(input.name.to_string(), "pedido");
    assert_eq!(input.source, 0, "user");
    let out = audit.outputs.iter().next().expect("output");
    assert_eq!(out.key.to_string(), "findings");
    assert_eq!(out.output_type, 1, "json");

    let _ = std::fs::remove_dir_all(&dir);
}

/// W4: o ordinal do tier no wire v3 mapeia deterministicamente para a
/// escolha do usuário; ordinal desconhecido = auto (nunca um tier inventado).
#[test]
fn tier_ordinal_mapping_matches_the_wire_contract() {
    assert_eq!(tier_choice_from_ordinal(0), TierChoice::Auto);
    assert_eq!(tier_choice_from_ordinal(1), TierChoice::Low);
    assert_eq!(tier_choice_from_ordinal(2), TierChoice::Medium);
    assert_eq!(tier_choice_from_ordinal(3), TierChoice::Advanced);
    assert_eq!(tier_choice_from_ordinal(4), TierChoice::Ultra);
    assert_eq!(
        tier_choice_from_ordinal(9),
        TierChoice::Auto,
        "ordinal desconhecido = auto"
    );
}

/// W4: `Workflow.NodeTiers` publica tier e modelo por nó do plano congelado.
#[tokio::test]
async fn node_tiers_are_published_from_the_compiled_plan() {
    let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-nodetiers".into(), vec![], vec![]).unwrap();
    let now = now_ns();
    let intent = to_intent(&request, &policy, now);
    let decision = tag_decision(&intent, request.directives.qos_profile, now);
    let workflow_id = workflow_id_for(&request.request_id);

    let ds = Arc::new(InMemoryDataSpace::new());
    let ws = Arc::new(InMemoryWorkflowSpace::new(WorkflowSpaceLimits::default()));
    let backend = Arc::new(MockBackendV2::new(
        PlanProposalV2::from_json_str(PROPOSAL_V2).expect("proposta v2 valida"),
    ));
    let adapter = LunaPlannerAdapterV2::new(backend, AdapterConfigV2::with_catalog(catalog()));
    adapter
        .requests_handle()
        .lock()
        .unwrap()
        .insert(workflow_id.clone(), request.clone());
    let compiled_handle = adapter.compiled_handle();

    let dir = journal_dir("nodetiers");
    let journal = Journal::open(&dir).expect("journal");
    let cfg = RuntimeConfig {
        decision_policy: frontier_decision_policy(true),
        ..Default::default()
    };
    let mut rt = EngineRuntime::new(ds.clone(), ws.clone(), journal, Box::new(adapter), cfg);
    rt.on_intent(&intent).await.expect("intent");
    assert!(rt.on_decision(&decision).await.expect("decisao"));

    let compiled = compiled_handle
        .lock()
        .unwrap()
        .get(&workflow_id)
        .cloned()
        .expect("plano compilado v2");

    let v3 = InMemoryWorkflowSpaceV3::new(WorkflowSpaceV3Limits::default());
    publish_node_tiers(&v3, &compiled, now)
        .await
        .expect("node tiers");

    let tiers = v3
        .read_node_tiers(&workflow_id, 1)
        .await
        .expect("read_node_tiers")
        .expect("node tiers publicado");
    assert_eq!(tiers.plan_hash.to_string(), compiled.plan_hash);
    assert_eq!(tiers.nodes.len(), 2);
    let cat = catalog();
    let audit = tiers
        .nodes
        .iter()
        .find(|n| n.node_id.to_string() == "audit")
        .expect("nó audit");
    assert_eq!(audit.difficulty_tier_requested, 2, "advanced proposto");
    assert_eq!(audit.difficulty_tier_effective, 2);
    assert_eq!(
        audit.openrouter_model_resolved.to_string(),
        cat.model_for(Tier::Advanced)
    );
    let report = tiers
        .nodes
        .iter()
        .find(|n| n.node_id.to_string() == "report")
        .expect("nó report");
    assert_eq!(report.difficulty_tier_effective, 0, "low");
    assert_eq!(
        report.openrouter_model_resolved.to_string(),
        cat.model_for(Tier::Low)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// M8: a chamada ao planejador fica com telemetria (generation id, custo
/// real ou desconhecido, latência).
#[tokio::test]
async fn planner_call_telemetry_is_recorded() {
    let (workflow_id, _ds, _ws, dir) = admit_v2("calltele", None).await;
    let journal = Journal::open(&dir).expect("journal reaberto");
    let call = journal
        .planner_call(&workflow_id, 1)
        .expect("consulta")
        .expect("chamada registrada");
    assert_eq!(call.generation_id, "gen-mock");
    assert_eq!(call.cost_microusd, None, "custo desconhecido, nunca zero");
    assert_eq!(call.microunits_reserved, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Fail-closed: modo Luna sem --allow-paid-api é recusado antes de qualquer
/// chamada externa (nenhum gasto automático).
#[test]
fn luna_mode_without_paid_opt_in_is_refused() {
    let cfg = FrontierRunConfig {
        planner: PlannerKind::Luna,
        ..Default::default()
    };
    let err = match build_backend_v2(&cfg, catalog()) {
        Ok(_) => panic!("deve recusar sem --allow-paid-api"),
        Err(e) => e,
    };
    assert!(
        err.to_string().contains("--allow-paid-api"),
        "erro inesperado: {err}"
    );
}

/// M5: dupla chave de opt-in — com `--allow-paid-api` e teto, mas com o
/// catálogo em `live_requests_enabled = false`, nenhuma chamada real sai.
#[test]
fn luna_mode_with_live_requests_disabled_in_catalog_is_refused() {
    let cfg = FrontierRunConfig {
        planner: PlannerKind::Luna,
        allow_paid: true,
        budget_micro_usd: 1_000_000,
        ..Default::default()
    };
    let err = match build_backend_v2(&cfg, catalog()) {
        Ok(_) => panic!("catálogo sem live_requests_enabled deve recusar"),
        Err(e) => e,
    };
    assert!(
        err.to_string().contains("live_requests_enabled"),
        "erro inesperado: {err}"
    );
}

/// Fail-closed: modo Luna com teto zero também é recusado.
#[test]
fn luna_mode_without_budget_is_refused() {
    let cfg = FrontierRunConfig {
        planner: PlannerKind::Luna,
        allow_paid: true,
        budget_micro_usd: 0,
        ..Default::default()
    };
    let err = match build_backend_v2(&cfg, catalog()) {
        Ok(_) => panic!("deve recusar sem teto de orcamento"),
        Err(e) => e,
    };
    assert!(
        err.to_string().contains("--budget-micro-usd"),
        "erro inesperado: {err}"
    );
}
