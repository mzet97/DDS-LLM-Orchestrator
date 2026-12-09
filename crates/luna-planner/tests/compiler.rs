//! Bateria do compilador de plano (gate B2).
//!
//! Cobre: chain, fork/join, ciclo, aresta invalida, input_refs, tool
//! proibido, user_dag imutavel, sequential linear, limites, orcamento,
//! catalogo rev 1 x rev 2, uma saida por no e sensibilidade do plan_hash.

use luna_planner::compiler::{compile, CompileError, CompileInput, PlanStatus};
use luna_planner::proposal::{PlanProposal, ProposalStatus};
use luna_planner::request::{
    build_request, AdminPolicy, Attachment, RequestedStep, WorkflowRequest,
};
use luna_planner::tags::{parse, OutputType, QosProfile};
use luna_planner::wire::{to_intent, FRONTIER_CATALOG_REVISION};

fn node(id: &str, deps: &str, cap: &str, refs: &str, outs: &str) -> String {
    format!(
        r#"{{"node_id":"{id}","title":"t","instruction":"instrucao de {id}","action":"llm","capability":"{cap}","tool_id":null,"depends_on":{deps},"input_refs":{refs},"outputs":{outs}}}"#
    )
}

fn proposal_with(nodes: &[String], final_node: &str) -> PlanProposal {
    let json = format!(
        r#"{{"schema_version":"plan-proposal.v1","status":"ready","summary":"s",
            "questions":[],"nodes":[{}],"final_node_id":"{final_node}"}}"#,
        nodes.join(",")
    );
    PlanProposal::from_json_str(&json).expect("proposta de teste valida")
}

fn out(key: &str, ty: &str) -> String {
    format!(r#"[{{"key":"{key}","type":"{ty}"}}]"#)
}

fn user_ref(name: &str, key: &str) -> String {
    format!(r#"{{"name":"{name}","source":"user","node_id":null,"output_key":"{key}"}}"#)
}

fn node_ref(name: &str, producer: &str, key: &str) -> String {
    format!(r#"{{"name":"{name}","source":"node","node_id":"{producer}","output_key":"{key}"}}"#)
}

fn request_auto() -> WorkflowRequest {
    let parsed = parse("---\n#qos:critical\n---\nAudite o projeto.\n").unwrap();
    build_request(
        &parsed,
        &AdminPolicy::default(),
        "req-0001".into(),
        vec![],
        vec![],
    )
    .unwrap()
}

fn request_user_dag() -> WorkflowRequest {
    let parsed = parse("---\n#qos:critical\n#mode:user_dag\n---\ntexto\n").unwrap();
    build_request(
        &parsed,
        &AdminPolicy::default(),
        "req-0001".into(),
        vec![
            RequestedStep {
                node_id: "gather".into(),
                goal: "ler".into(),
                depends_on: vec![],
                qos_override: None,
                output_type: OutputType::Json,
            },
            RequestedStep {
                node_id: "report".into(),
                goal: "relatorio".into(),
                depends_on: vec!["gather".into()],
                qos_override: None,
                output_type: OutputType::Text,
            },
        ],
        vec![],
    )
    .unwrap()
}

fn fork_join() -> PlanProposal {
    proposal_with(
        &[
            node(
                "audit",
                "[]",
                "security_audit",
                &format!("[{}]", user_ref("repo", "intent")),
                &out("findings", "json"),
            ),
            node(
                "tests",
                "[]",
                "unit_testing",
                &format!("[{}]", user_ref("repo", "intent")),
                &out("gaps", "json"),
            ),
            node(
                "report",
                r#"["audit","tests"]"#,
                "summarization",
                &format!(
                    "[{},{}]",
                    node_ref("sec", "audit", "findings"),
                    node_ref("gaps", "tests", "gaps")
                ),
                &out("report", "text"),
            ),
        ],
        "report",
    )
}

struct Ctx {
    request: WorkflowRequest,
    policy: AdminPolicy,
    intent: dds_contract::workflow::dds_llm_workflow_v1::WorkflowIntent,
}

fn ctx(request: WorkflowRequest) -> Ctx {
    let policy = AdminPolicy::default();
    let intent = to_intent(&request, &policy, 1_000);
    Ctx {
        request,
        policy,
        intent,
    }
}

fn run<'a>(
    p: &'a PlanProposal,
    c: &'a Ctx,
) -> Result<luna_planner::compiler::CompiledPlan, CompileError> {
    compile(&CompileInput {
        proposal: p,
        request: &c.request,
        policy: &c.policy,
        intent: &c.intent,
        workflow_id: "wf-1".into(),
        plan_revision: 1,
        catalog_revision: FRONTIER_CATALOG_REVISION,
        planner_model: "gpt-6-luna".into(),
        planner_tokens: 100,
        prompt_hash: "ph".into(),
        policy_hash: "po".into(),
        catalog_hash: "ca".into(),
        policy_version: "frontier-dag-policy.v1".into(),
        now_ns: 1_000,
    })
}

#[test]
fn compiles_fork_join_with_real_bindings() {
    let p = fork_join();
    let c = ctx(request_auto());
    let plan = run(&p, &c).expect("fork/join valido");
    assert_eq!(plan.execution_plan.nodes.len(), 3);
    assert_eq!(plan.execution_plan.final_node_id, "report");
    assert_eq!(plan.plan_hash.len(), 64);
    assert_eq!(plan.node_meta.len(), 3);
    // QoS vem do workflow, nunca do modelo
    for n in &plan.execution_plan.nodes {
        assert_eq!(n.effective_qos_profile, QosProfile::Critical);
        assert_eq!(n.endpoint_profile_id, "dds-profile-critical-v1");
    }
    // o no de consolidacao recebe as duas entradas de predecessor
    let report = plan
        .candidate
        .nodes
        .iter()
        .find(|n| n.node_id == "report")
        .unwrap();
    assert_eq!(report.inputs.len(), 2);
    assert_eq!(report.dependencies.len(), 2);
    assert_eq!(plan.candidate.planner_tokens, 100);
}

#[test]
fn plan_hash_is_stable_and_mutation_sensitive() {
    let p = fork_join();
    let c = ctx(request_auto());
    let a = run(&p, &c).unwrap();
    let b = run(&p, &c).unwrap();
    assert_eq!(a.plan_hash, b.plan_hash);
    let mut mutated = a.execution_plan.clone();
    mutated.nodes[0].timeout_ms += 1;
    assert_ne!(
        luna_planner::compiler::plan_hash_of(&mutated),
        a.plan_hash,
        "qualquer mutacao muda o hash"
    );
}

#[test]
fn self_cycle_and_multi_node_cycle_are_rejected() {
    let self_cycle = proposal_with(
        &[node("a", r#"["a"]"#, "analysis", "[]", &out("o", "json"))],
        "a",
    );
    let c = ctx(request_auto());
    assert!(matches!(run(&self_cycle, &c), Err(CompileError::Dag(_))));

    let cycle = proposal_with(
        &[
            node("a", r#"["b"]"#, "analysis", "[]", &out("o", "json")),
            node("b", r#"["a"]"#, "analysis", "[]", &out("o", "json")),
        ],
        "a",
    );
    assert!(matches!(run(&cycle, &c), Err(CompileError::Dag(_))));
}

#[test]
fn unknown_dependency_is_rejected() {
    let p = proposal_with(
        &[node(
            "a",
            r#"["fantasma"]"#,
            "analysis",
            "[]",
            &out("o", "json"),
        )],
        "a",
    );
    let c = ctx(request_auto());
    assert!(matches!(run(&p, &c), Err(CompileError::Dag(_))));
}

#[test]
fn input_refs_must_point_to_declared_outputs_of_predecessors() {
    // saida nao declarada
    let bad_key = proposal_with(
        &[
            node("a", "[]", "analysis", "[]", &out("real", "json")),
            node(
                "b",
                r#"["a"]"#,
                "summarization",
                &format!("[{}]", node_ref("x", "a", "inexistente")),
                &out("o", "text"),
            ),
        ],
        "b",
    );
    let c = ctx(request_auto());
    assert!(matches!(
        run(&bad_key, &c),
        Err(CompileError::UnknownOutputRef(_, _, _))
    ));

    // predecessor nao declarado
    let not_pred = proposal_with(
        &[
            node("a", "[]", "analysis", "[]", &out("real", "json")),
            node(
                "b",
                "[]",
                "summarization",
                &format!("[{}]", node_ref("x", "a", "real")),
                &out("o", "text"),
            ),
        ],
        "b",
    );
    assert!(matches!(
        run(&not_pred, &c),
        Err(CompileError::NotAPredecessor(_, _))
    ));
}

#[test]
fn user_refs_must_use_available_keys() {
    let p = proposal_with(
        &[node(
            "a",
            "[]",
            "analysis",
            &format!("[{}]", user_ref("anexo", "attachment_9")),
            &out("o", "json"),
        )],
        "a",
    );
    let c = ctx(request_auto());
    assert!(matches!(
        run(&p, &c),
        Err(CompileError::UnknownUserKey(_, _, _))
    ));
}

#[test]
fn user_ref_with_node_id_is_rejected() {
    let p = proposal_with(
        &[node(
            "a",
            "[]",
            "analysis",
            r#"[{"name":"x","source":"user","node_id":"b","output_key":"intent"}]"#,
            &out("o", "json"),
        )],
        "a",
    );
    let c = ctx(request_auto());
    assert!(matches!(
        run(&p, &c),
        Err(CompileError::UserRefWithNode(_, _))
    ));
}

#[test]
fn tool_action_is_rejected_until_gate_v10() {
    let json = r#"{"schema_version":"plan-proposal.v1","status":"ready","summary":"s",
        "questions":[],"nodes":[{"node_id":"a","title":"t","instruction":"i",
        "action":"tool","capability":"analysis","tool_id":"fs.read","depends_on":[],
        "input_refs":[],"outputs":[{"key":"o","type":"json"}]}],"final_node_id":"a"}"#;
    let p = PlanProposal::from_json_str(json).unwrap();
    let c = ctx(request_auto());
    assert_eq!(
        run(&p, &c).unwrap_err(),
        CompileError::ToolRejected("a".into())
    );
}

#[test]
fn tool_id_on_llm_node_is_rejected() {
    let json = r#"{"schema_version":"plan-proposal.v1","status":"ready","summary":"s",
        "questions":[],"nodes":[{"node_id":"a","title":"t","instruction":"i",
        "action":"llm","capability":"analysis","tool_id":"fs.read","depends_on":[],
        "input_refs":[],"outputs":[{"key":"o","type":"json"}]}],"final_node_id":"a"}"#;
    let p = PlanProposal::from_json_str(json).unwrap();
    let c = ctx(request_auto());
    assert!(matches!(
        run(&p, &c),
        Err(CompileError::ToolIdNotAllowed(_, _))
    ));
}

#[test]
fn exactly_one_output_per_node() {
    let two = proposal_with(
        &[node(
            "a",
            "[]",
            "analysis",
            "[]",
            r#"[{"key":"o1","type":"json"},{"key":"o2","type":"text"}]"#,
        )],
        "a",
    );
    let c = ctx(request_auto());
    assert_eq!(
        run(&two, &c).unwrap_err(),
        CompileError::MultipleOutputs("a".into(), 2)
    );

    let none = proposal_with(&[node("a", "[]", "analysis", "[]", "[]")], "a");
    assert_eq!(
        run(&none, &c).unwrap_err(),
        CompileError::NoOutputs("a".into())
    );
}

#[test]
fn final_node_must_exist() {
    let p = proposal_with(&[node("a", "[]", "analysis", "[]", &out("o", "json"))], "b");
    let c = ctx(request_auto());
    assert_eq!(
        run(&p, &c).unwrap_err(),
        CompileError::UnknownFinalNode("b".into())
    );
}

#[test]
fn invalid_and_duplicate_node_ids_are_rejected() {
    let bad = proposal_with(
        &[node("Audit", "[]", "analysis", "[]", &out("o", "json"))],
        "Audit",
    );
    let c = ctx(request_auto());
    assert!(matches!(run(&bad, &c), Err(CompileError::InvalidNodeId(_))));

    let dup = proposal_with(
        &[
            node("a", "[]", "analysis", "[]", &out("o", "json")),
            node("a", "[]", "analysis", "[]", &out("o", "json")),
        ],
        "a",
    );
    assert_eq!(
        run(&dup, &c).unwrap_err(),
        CompileError::DuplicateNode("a".into())
    );
}

#[test]
fn sequential_mode_requires_a_linear_chain() {
    let parsed = parse("---\n#qos:critical\n#mode:sequential\n---\ntexto\n").unwrap();
    let req = build_request(&parsed, &AdminPolicy::default(), "r".into(), vec![], vec![]).unwrap();
    let c = ctx(req);
    let fork = fork_join();
    assert!(matches!(run(&fork, &c), Err(CompileError::NotLinear(_))));

    let chain = proposal_with(
        &[
            node("a", "[]", "analysis", "[]", &out("o", "json")),
            node(
                "b",
                r#"["a"]"#,
                "summarization",
                &format!("[{}]", node_ref("x", "a", "o")),
                &out("r", "text"),
            ),
        ],
        "b",
    );
    assert!(run(&chain, &c).is_ok());
}

#[test]
fn user_dag_is_immutable() {
    let c = ctx(request_user_dag());
    // grafo identico ao solicitado
    let exact = proposal_with(
        &[
            node("gather", "[]", "analysis", "[]", &out("dados", "json")),
            node(
                "report",
                r#"["gather"]"#,
                "summarization",
                &format!("[{}]", node_ref("d", "gather", "dados")),
                &out("r", "text"),
            ),
        ],
        "report",
    );
    assert!(run(&exact, &c).is_ok());

    // aresta alterada
    let mutated = proposal_with(
        &[
            node("gather", "[]", "analysis", "[]", &out("dados", "json")),
            node("report", "[]", "summarization", "[]", &out("r", "text")),
        ],
        "report",
    );
    assert!(matches!(
        run(&mutated, &c),
        Err(CompileError::UserDagMutated(_))
    ));

    // no extra
    let extra = proposal_with(
        &[
            node("gather", "[]", "analysis", "[]", &out("dados", "json")),
            node(
                "report",
                r#"["gather"]"#,
                "summarization",
                &format!("[{}]", node_ref("d", "gather", "dados")),
                &out("r", "text"),
            ),
            node("extra", "[]", "analysis", "[]", &out("x", "json")),
        ],
        "report",
    );
    assert!(matches!(
        run(&extra, &c),
        Err(CompileError::UserDagMutated(_))
    ));
}

#[test]
fn catalog_revision_governs_capabilities() {
    let p = proposal_with(&[node("a", "[]", "analysis", "[]", &out("o", "json"))], "a");
    let mut c = ctx(request_auto());
    // rev 2 (fronteira): analysis e aceito
    assert!(run(&p, &c).is_ok());
    // rev 1 (Q12): analysis nao existe
    c.intent.capability_catalog_revision = 1;
    assert!(matches!(run(&p, &c), Err(CompileError::Dag(_))));

    let general = proposal_with(&[node("a", "[]", "general", "[]", &out("o", "json"))], "a");
    let mut c2 = ctx(request_auto());
    assert!(run(&general, &c2).is_ok());
    c2.intent.capability_catalog_revision = 1;
    assert!(matches!(run(&general, &c2), Err(CompileError::Dag(_))));
}

#[test]
fn budget_is_reserved_for_the_planner() {
    let p = fork_join();
    let mut c = ctx(request_auto());
    c.intent.max_tokens = 100; // menor que planner_tokens + nos
    let err = run(&p, &c).unwrap_err();
    assert!(matches!(err, CompileError::Budget | CompileError::Dag(_)));
}

#[test]
fn admin_policy_can_forbid_the_workflow_profile() {
    let mut c = ctx(request_auto());
    c.policy.allowed_qos_profiles = vec![QosProfile::Balanced];
    let p = fork_join();
    assert!(matches!(
        run(&p, &c),
        Err(CompileError::QosUnavailable(_, _))
    ));
}

#[test]
fn plan_only_yields_waiting_approval() {
    let parsed = parse("---\n#qos:critical\n#approval:plan_only\n---\ntexto\n").unwrap();
    let req = build_request(&parsed, &AdminPolicy::default(), "r".into(), vec![], vec![]).unwrap();
    let c = ctx(req);
    let plan = run(&fork_join(), &c).unwrap();
    assert_eq!(plan.execution_plan.status, PlanStatus::WaitingApproval);
}

#[test]
fn non_ready_proposal_never_compiles() {
    let p = PlanProposal::from_json_str(
        r#"{"schema_version":"plan-proposal.v1","status":"rejected","summary":"s",
            "questions":[],"nodes":[],"final_node_id":null}"#,
    )
    .unwrap();
    assert_eq!(p.status, ProposalStatus::Rejected);
    let c = ctx(request_auto());
    assert_eq!(
        run(&p, &c).unwrap_err(),
        CompileError::NotReady(ProposalStatus::Rejected)
    );
}

#[test]
fn attachments_expand_the_available_user_keys() {
    let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
    // anexos exigem autorizacao explicita da politica (M5)
    let policy = AdminPolicy {
        allow_attachments_to_third_party: true,
        ..AdminPolicy::default()
    };
    let req = build_request(
        &parsed,
        &policy,
        "r".into(),
        vec![],
        vec![Attachment {
            artifact_ref: "fixture://x.rs".into(),
            sha256: "ab".repeat(32),
            media_type: "text/x-rust".into(),
        }],
    )
    .unwrap();
    let c = ctx(req);
    let p = proposal_with(
        &[node(
            "a",
            "[]",
            "analysis",
            &format!("[{}]", user_ref("repo", "attachment_0")),
            &out("o", "json"),
        )],
        "a",
    );
    let plan = run(&p, &c).unwrap();
    assert!(plan.user_keys.contains(&"attachment_0".to_string()));
}

#[test]
fn execution_plan_matches_the_package_schema_shape() {
    let c = ctx(request_auto());
    let plan = run(&fork_join(), &c).unwrap();
    let value = serde_json::to_value(&plan.execution_plan).unwrap();
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../schemas/execution_plan_v1.schema.json")).unwrap();
    let required: Vec<&str> = schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for key in required {
        assert!(
            value.get(key).is_some(),
            "campo obrigatorio ausente no ExecutionPlan: {key}"
        );
    }
    let node_required: Vec<&str> = schema["properties"]["nodes"]["items"]["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for node in value["nodes"].as_array().unwrap() {
        for key in &node_required {
            assert!(node.get(*key).is_some(), "campo de no ausente: {key}");
        }
    }
}
