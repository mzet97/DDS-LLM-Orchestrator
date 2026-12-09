//! F2 — as 4 fixtures do pacote SDD (PACOTE_SDD_FRONTIER_LUNA_DAG_QOS_RUST)
//! contra os tipos Rust: workflow-request.v1 (auto_dag e user_dag),
//! plan-proposal.v1 (compilado contra o request do pacote) e
//! execution-plan.v1.
//!
//! O pacote vive FORA de `src/rust` (raiz do repositorio). Quando o diretorio
//! nao existe no ambiente (checkout parcial), o teste AVISA e sai: a
//! validacao vale onde o pacote esta presente.

use luna_planner::compiler::{compile, CompileInput, ExecutionPlan, PlanStatus};
use luna_planner::proposal::{PlanProposal, ProposalStatus};
use luna_planner::request::{validate_request, AdminPolicy, WorkflowRequest};
use luna_planner::tags::Mode;
use luna_planner::wire::{to_intent, FRONTIER_CATALOG_REVISION};
use std::path::{Path, PathBuf};

fn package_dir() -> PathBuf {
    // crates/luna-planner -> crates -> rust -> src -> raiz do repositorio
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../..")
        .join("PACOTE_SDD_FRONTIER_LUNA_DAG_QOS_RUST")
}

/// Le uma fixture do pacote; `None` quando o pacote nao esta no ambiente.
fn fixture(rel: &str) -> Option<String> {
    let path = package_dir().join(rel);
    if !path.exists() {
        eprintln!(
            "AVISO: pacote SDD ausente em {}; fixture {rel} nao validada",
            package_dir().display()
        );
        return None;
    }
    Some(std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("le {}: {e}", path.display())))
}

#[test]
fn workflow_request_auto_dag_fixture_matches_the_types() {
    let Some(raw) = fixture("examples/workflow_request_auto_dag.json") else {
        return;
    };
    let req: WorkflowRequest = serde_json::from_str(&raw).expect("deserializa estrito");
    assert_eq!(req.schema_version, "workflow-request.v1");
    assert_eq!(req.request_id, "req-0001");
    assert_eq!(req.directives.mode, Mode::AutoDag);
    assert!(req.requested_steps.is_empty());
    assert_eq!(req.attachments.len(), 1);
    assert_eq!(req.attachments[0].media_type, "text/x-rust");
    assert_eq!(req.attachments[0].sha256.len(), 64);
    validate_request(&req).expect("o gate de politica aprova a fixture");
}

#[test]
fn workflow_request_user_dag_fixture_matches_the_types() {
    let Some(raw) = fixture("examples/workflow_request_user_dag.json") else {
        return;
    };
    let req: WorkflowRequest = serde_json::from_str(&raw).expect("deserializa estrito");
    assert_eq!(req.directives.mode, Mode::UserDag);
    let ids: Vec<&str> = req
        .requested_steps
        .iter()
        .map(|s| s.node_id.as_str())
        .collect();
    assert_eq!(ids, ["gather", "audit", "report"]);
    assert_eq!(req.requested_steps[1].depends_on, ["gather"]);
    assert!(req.requested_steps[0].qos_override.is_some());
    assert!(req.requested_steps[2].qos_override.is_none());
    validate_request(&req).expect("o gate de politica aprova a fixture");
}

#[test]
fn plan_proposal_fixture_compiles_against_the_package_request() {
    let (Some(prop_raw), Some(req_raw)) = (
        fixture("examples/plan_proposal_auto_dag.json"),
        fixture("examples/workflow_request_auto_dag.json"),
    ) else {
        return;
    };
    let proposal = PlanProposal::from_json_str(&prop_raw).expect("proposta valida");
    assert_eq!(proposal.status, ProposalStatus::Ready);
    assert_eq!(proposal.nodes.len(), 3);
    assert_eq!(proposal.final_node_id.as_deref(), Some("report"));

    let request: WorkflowRequest = serde_json::from_str(&req_raw).expect("request valido");
    let policy = AdminPolicy::default();
    let intent = to_intent(&request, &policy, 1_000);
    let compiled = compile(&CompileInput {
        proposal: &proposal,
        request: &request,
        policy: &policy,
        intent: &intent,
        workflow_id: "wf-fixture-0001".into(),
        plan_revision: 1,
        catalog_revision: FRONTIER_CATALOG_REVISION,
        planner_model: "gpt-6-luna".into(),
        planner_tokens: 100,
        prompt_hash: "prompt-fixture-hash".into(),
        policy_hash: "policy-fixture-hash".into(),
        catalog_hash: "catalog-fixture-hash".into(),
        policy_version: "frontier-dag-policy.v1".into(),
        now_ns: 1_000,
    })
    .expect("a proposta do pacote compila");

    assert_eq!(compiled.execution_plan.final_node_id, "report");
    assert_eq!(compiled.execution_plan.nodes.len(), 3);
    // a fixture referencia attachment_0, disponibilizado pelo request do pacote
    assert!(compiled.user_keys.iter().any(|k| k == "attachment_0"));
    let mut ids: Vec<&str> = compiled
        .execution_plan
        .nodes
        .iter()
        .map(|n| n.node_id.as_str())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["audit", "report", "tests"]);
}

#[test]
fn execution_plan_fixture_matches_the_types() {
    let Some(raw) = fixture("examples/execution_plan_example.json") else {
        return;
    };
    let plan: ExecutionPlan = serde_json::from_str(&raw).expect("deserializa estrito");
    assert_eq!(plan.schema_version, "execution-plan.v1");
    assert_eq!(plan.status, PlanStatus::ReadyToExecute);
    assert_eq!(plan.final_node_id, "report");
    assert_eq!(plan.nodes.len(), 3);
    assert_eq!(plan.nodes[2].depends_on, ["audit", "tests"]);
    assert_eq!(plan.plan_hash.len(), 64);
}
