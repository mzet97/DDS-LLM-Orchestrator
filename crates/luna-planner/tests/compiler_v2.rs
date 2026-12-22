//! W3 — compilador v2: tier -> modelo pelo catalogo (nunca pelo texto do LLM).

use luna_planner::compiler_v2::{compile_v2, CompileV2Error, CompileV2Input, PlanStatusV2};
use luna_planner::proposal_v2::PlanProposalV2;
use luna_planner::request::{build_request, AdminPolicy};
use luna_planner::tags::parse;
use luna_planner::wire::to_intent;
use openrouter::{ModelCatalog, Tier};

fn catalog() -> ModelCatalog {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../config/models.openrouter.toml");
    ModelCatalog::from_toml(&std::fs::read_to_string(path).expect("catalogo")).expect("valido")
}

fn request() -> luna_planner::request::WorkflowRequest {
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

fn proposal(tier_a: &str, tier_b: &str) -> PlanProposalV2 {
    let json = format!(
        r#"{{"schema_version":"plan-proposal.v2","status":"ready","summary":"s","questions":[],
        "nodes":[
          {{"node_id":"audit","title":"t","instruction":"i","action":"llm",
            "capability":"security_audit","tool_id":null,"depends_on":[],
            "input_refs":[{{"name":"p","source":"user","node_id":null,"output_key":"intent"}}],
            "outputs":[{{"key":"findings","type":"json"}}],
            "difficulty_tier":"{tier_a}","tier_rationale":null}},
          {{"node_id":"report","title":"t","instruction":"i","action":"llm",
            "capability":"summarization","tool_id":null,"depends_on":["audit"],
            "input_refs":[{{"name":"f","source":"node","node_id":"audit","output_key":"findings"}}],
            "outputs":[{{"key":"report","type":"text"}}],
            "difficulty_tier":"{tier_b}","tier_rationale":null}}
        ],"final_node_id":"report"}}"#
    );
    PlanProposalV2::from_json_str(&json).expect("proposta v2 valida")
}

fn run(
    p: &PlanProposalV2,
    user_tier: Option<Tier>,
) -> Result<luna_planner::compiler_v2::CompiledPlanV2, CompileV2Error> {
    let req = request();
    let policy = AdminPolicy::default();
    let intent = to_intent(&req, &policy, 1_000);
    let cat = catalog();
    compile_v2(&CompileV2Input {
        proposal: p,
        request: &req,
        policy: &policy,
        intent: &intent,
        catalog: &cat,
        workflow_id: "wf-1".into(),
        plan_revision: 1,
        planner_model: "openai/gpt-6-luna".into(),
        planner_tokens: 100,
        prompt_hash: "ph".into(),
        policy_version: "frontier-dag-policy.v1".into(),
        policy_hash: "po".into(),
        now_ns: 1_000,
        user_tier,
    })
}

#[test]
fn maps_tier_to_model_via_catalog() {
    let p = proposal("advanced", "low");
    let plan = run(&p, None).expect("compila");
    let audit = &plan.execution_plan.nodes[0];
    let report = &plan.execution_plan.nodes[1];
    assert_eq!(audit.difficulty_tier_effective, Some(Tier::Advanced));
    assert_eq!(
        audit.openrouter_model_resolved.as_deref(),
        Some("moonshotai/kimi-k3.1-pro")
    );
    assert_eq!(report.difficulty_tier_effective, Some(Tier::Low));
    assert_eq!(
        report.openrouter_model_resolved.as_deref(),
        Some("deepseek/deepseek-v4.1-flash-1017")
    );
    // o modelo vai para o CandidateNode (e depois para a Task)
    assert_eq!(plan.candidate.nodes[0].model_id, "moonshotai/kimi-k3.1-pro");
}

#[test]
fn ultra_uses_the_pinned_concrete_model() {
    let p = proposal("ultra", "low");
    let plan = run(&p, None).expect("compila");
    let audit = &plan.execution_plan.nodes[0];
    assert_eq!(
        audit.openrouter_model_requested.as_deref(),
        Some("~google/gemini-carbon-latest")
    );
    assert_eq!(
        audit.openrouter_model_resolved.as_deref(),
        Some("google/gemini-4-carbon")
    );
}

#[test]
fn user_tier_is_immutable_and_wins() {
    let p = proposal("ultra", "ultra");
    let plan = run(&p, Some(Tier::Low)).expect("compila");
    for node in &plan.execution_plan.nodes {
        assert_eq!(node.difficulty_tier_requested, Some(Tier::Ultra));
        assert_eq!(node.difficulty_tier_effective, Some(Tier::Low));
        assert_eq!(
            node.openrouter_model_resolved.as_deref(),
            Some("deepseek/deepseek-v4.1-flash-1017")
        );
    }
}

#[test]
fn llm_node_without_tier_is_rejected_at_both_layers() {
    // camada 1: o validador da proposta recusa no parse
    let json = r#"{"schema_version":"plan-proposal.v2","status":"ready","summary":"s","questions":[],
      "nodes":[{"node_id":"a","title":"t","instruction":"i","action":"llm","capability":"analysis",
        "tool_id":null,"depends_on":[],"input_refs":[],
        "outputs":[{"key":"o","type":"json"}],"difficulty_tier":null,"tier_rationale":null}],
      "final_node_id":"a"}"#;
    assert!(PlanProposalV2::from_json_str(json).is_err());

    // camada 2: o compilador tambem recusa (proposta construida sem validacao)
    use luna_planner::proposal_v2::{
        Capability, NodeAction, OutputDecl, ProposalNodeV2, ProposalStatus,
    };
    use luna_planner::tags::OutputType;
    let node = ProposalNodeV2 {
        node_id: "a".into(),
        title: "t".into(),
        instruction: "i".into(),
        action: NodeAction::Llm,
        capability: Capability::Analysis,
        tool_id: None,
        depends_on: vec![],
        input_refs: vec![],
        outputs: vec![OutputDecl {
            key: "o".into(),
            output_type: OutputType::Json,
        }],
        difficulty_tier: None,
        tier_rationale: None,
    };
    let p = PlanProposalV2 {
        schema_version: "plan-proposal.v2".into(),
        status: ProposalStatus::Ready,
        summary: "s".into(),
        questions: vec![],
        nodes: vec![node],
        final_node_id: Some("a".into()),
    };
    assert!(matches!(run(&p, None), Err(CompileV2Error::MissingTier(_))));
    // com tier do usuario, compila
    assert!(run(&p, Some(Tier::Medium)).is_ok());
}

#[test]
fn tool_and_multi_output_are_rejected() {
    let tool = r#"{"schema_version":"plan-proposal.v2","status":"ready","summary":"s","questions":[],
      "nodes":[{"node_id":"a","title":"t","instruction":"i","action":"tool","capability":"analysis",
        "tool_id":"fs.read","depends_on":[],"input_refs":[],
        "outputs":[{"key":"o","type":"json"}],"difficulty_tier":null,"tier_rationale":null}],
      "final_node_id":"a"}"#;
    let p = PlanProposalV2::from_json_str(tool).expect("parse");
    assert!(matches!(
        run(&p, None),
        Err(CompileV2Error::ToolRejected(_))
    ));

    let two = r#"{"schema_version":"plan-proposal.v2","status":"ready","summary":"s","questions":[],
      "nodes":[{"node_id":"a","title":"t","instruction":"i","action":"llm","capability":"analysis",
        "tool_id":null,"depends_on":[],"input_refs":[],
        "outputs":[{"key":"o1","type":"json"},{"key":"o2","type":"text"}],
        "difficulty_tier":"low","tier_rationale":null}],
      "final_node_id":"a"}"#;
    let p = PlanProposalV2::from_json_str(two).expect("parse");
    assert!(matches!(
        run(&p, None),
        Err(CompileV2Error::MultipleOutputs(_, 2))
    ));
}

#[test]
fn plan_hash_is_stable_and_mutation_sensitive() {
    let p = proposal("advanced", "low");
    let a = run(&p, None).unwrap();
    let b = run(&p, None).unwrap();
    assert_eq!(a.plan_hash, b.plan_hash);
    assert_eq!(a.plan_hash.len(), 64);
    let mut mutated = a.execution_plan.clone();
    mutated.nodes[0].max_output_tokens += 1;
    assert_ne!(
        luna_planner::compiler_v2::plan_hash_v2(&mutated),
        a.plan_hash
    );
}

#[test]
fn plan_only_waits_approval() {
    let parsed = parse("---\n#qos:critical\n#approval:plan_only\n---\ntexto\n").unwrap();
    let req = build_request(&parsed, &AdminPolicy::default(), "r".into(), vec![], vec![]).unwrap();
    let policy = AdminPolicy::default();
    let intent = to_intent(&req, &policy, 1_000);
    let cat = catalog();
    let p = proposal("low", "low");
    let plan = compile_v2(&CompileV2Input {
        proposal: &p,
        request: &req,
        policy: &policy,
        intent: &intent,
        catalog: &cat,
        workflow_id: "wf-1".into(),
        plan_revision: 1,
        planner_model: "openai/gpt-6-luna".into(),
        planner_tokens: 10,
        prompt_hash: "ph".into(),
        policy_version: "v1".into(),
        policy_hash: "po".into(),
        now_ns: 1_000,
        user_tier: None,
    })
    .unwrap();
    assert_eq!(plan.execution_plan.status, PlanStatusV2::WaitingApproval);
}

// ---- Política de tokens (REQ-TOKEN-001/003/004) -------------------------

fn run_with_policy(
    p: &PlanProposalV2,
    policy: &AdminPolicy,
) -> Result<luna_planner::compiler_v2::CompiledPlanV2, CompileV2Error> {
    let req = request();
    let intent = to_intent(&req, policy, 1_000);
    let cat = catalog();
    compile_v2(&CompileV2Input {
        proposal: p,
        request: &req,
        policy,
        intent: &intent,
        catalog: &cat,
        workflow_id: "wf-1".into(),
        plan_revision: 1,
        planner_model: "openai/gpt-6-luna".into(),
        planner_tokens: 100,
        prompt_hash: "ph".into(),
        policy_version: "frontier-dag-policy.v2".into(),
        policy_hash: "po".into(),
        now_ns: 1_000,
        user_tier: None,
    })
}

#[test]
fn explicit_node_limit_replaces_the_legacy_derivation() {
    let p = proposal("advanced", "low");
    let policy = AdminPolicy {
        executor_max_tokens: 1_600,
        max_output_tokens_per_node: Some(512),
        ..AdminPolicy::default()
    };
    let plan = run_with_policy(&p, &policy).expect("compila");
    // 512 explícito — não a derivação legada (1600 - 100) / 2 = 750.
    for node in &plan.candidate.nodes {
        assert_eq!(node.max_tokens, 512);
    }
}

#[test]
fn explicit_node_limit_above_the_aggregate_is_rejected_not_clamped() {
    let p = proposal("advanced", "low");
    let policy = AdminPolicy {
        executor_max_tokens: 1_600,
        max_output_tokens_per_node: Some(32_768),
        ..AdminPolicy::default()
    };
    assert!(matches!(
        run_with_policy(&p, &policy),
        Err(CompileV2Error::TokenPolicyExceeded {
            requested: 32_768,
            ..
        })
    ));
}

#[test]
fn legacy_derivation_still_applies_without_an_explicit_limit() {
    let p = proposal("advanced", "low");
    let policy = AdminPolicy {
        executor_max_tokens: 1_600,
        ..AdminPolicy::default()
    };
    let plan = run_with_policy(&p, &policy).expect("compila");
    assert_eq!(plan.candidate.nodes[0].max_tokens, 750);
}
