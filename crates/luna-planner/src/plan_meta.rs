//! Projeção do plano compilado v2 para o tópico `Workflow.PlanMeta`
//! (W4 / B3.6).
//!
//! `PlanMeta` é o superconjunto correlacionado por (workflow_id,
//! plan_revision) e amarrado por `plan_hash`; o `Workflow.Plan` v1 segue
//! sendo a fonte da barreira do agente. Nenhum campo do contrato v2 é
//! alterado aqui — esta é apenas a projeção.

use crate::compiler_v2::CompiledPlanV2;
use crate::proposal_v2::InputSource;
use crate::wire::{bounded, ws};
use dds_contract::workflow_v2::dds_llm_workflow_v2 as w2;

/// Ordinais de `approval_state` do contrato v2.
pub const APPROVAL_NOT_REQUIRED: i32 = 0;
pub const APPROVAL_PENDING: i32 = 1;
pub const APPROVAL_APPROVED: i32 = 2;
pub const APPROVAL_DENIED: i32 = 3;
pub const APPROVAL_PLAN_ONLY: i32 = 4;

/// Contexto que o plano compilado não carrega (vem do runtime).
#[derive(Debug, Clone)]
pub struct PlanMetaContext {
    pub plan_revision: u32,
    pub intent_revision: u32,
    pub effective_decision_id: String,
    pub approval_state: i32,
    pub workflow_qos_profile: i32,
    pub max_parallelism: u16,
    pub created_at_ns: u64,
}

/// Projeta `CompiledPlanV2` em `Workflow.PlanMeta`.
pub fn to_plan_meta(compiled: &CompiledPlanV2, ctx: &PlanMetaContext) -> w2::WorkflowPlanMeta {
    let plan = &compiled.execution_plan;
    let mut nodes = Vec::with_capacity(plan.nodes.len());
    for n in &plan.nodes {
        let proposal_node = compiled
            .proposal
            .nodes
            .iter()
            .find(|p| p.node_id == n.node_id);
        let input_refs: Vec<w2::PlanInputRef> = proposal_node
            .map(|p| {
                p.input_refs
                    .iter()
                    .map(|r| w2::PlanInputRef {
                        name: ws(r.name.clone()),
                        source: match r.source {
                            InputSource::User => 0,
                            InputSource::Node => 1,
                        },
                        node_id: ws(r.node_id.clone().unwrap_or_default()),
                        output_key: ws(r.output_key.clone().unwrap_or_default()),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let outputs: Vec<w2::PlanOutputDecl> = proposal_node
            .map(|p| {
                p.outputs
                    .iter()
                    .map(|o| w2::PlanOutputDecl {
                        key: ws(o.key.clone()),
                        output_type: o.output_type.ordinal(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        nodes.push(w2::PlanNodeMeta {
            node_id: ws(n.node_id.clone()),
            action: match n.action.as_str() {
                "llm" => 0,
                "tool" => 1,
                "join" => 2,
                _ => 0,
            },
            effective_qos_profile: n.effective_qos_profile.ordinal(),
            endpoint_profile_id: ws(n.endpoint_profile_id.clone()),
            approval_required: false,
            input_refs: bounded::<_, 16>(input_refs),
            outputs: bounded::<_, 8>(outputs),
        });
    }

    w2::WorkflowPlanMeta {
        workflow_id: ws(plan.workflow_id.clone()),
        plan_revision: ctx.plan_revision,
        schema_version: 1,
        request_id: ws(plan.request_id.clone()),
        intent_revision: ctx.intent_revision,
        effective_decision_id: ws(ctx.effective_decision_id.clone()),
        final_node_id: ws(plan.final_node_id.clone()),
        plan_hash: ws(plan.plan_hash.clone()),
        prompt_hash: ws(plan.prompt_hash.clone()),
        policy_hash: ws(plan.policy_hash.clone()),
        catalog_hash: ws(plan.catalog_hash.clone()),
        planner_model: ws(plan.planner_model.clone()),
        approval_state: ctx.approval_state,
        workflow_qos_profile: ctx.workflow_qos_profile,
        max_parallelism: ctx.max_parallelism,
        nodes: bounded::<_, 32>(nodes),
        created_at_ns: ctx.created_at_ns,
    }
}

/// Projeta o plano compilado v2 em `Workflow.NodeTiers` (W4): tier e modelo
/// por nó — o que o `PlanNodeMeta` v2 não carrega.
pub fn to_node_tiers(
    compiled: &CompiledPlanV2,
    created_at_ns: u64,
) -> dds_contract::workflow_v3::dds_llm_workflow_v3::WorkflowNodeTiers {
    use dds_contract::workflow_v3::dds_llm_workflow_v3 as w3;

    let plan = &compiled.execution_plan;
    let mut nodes = Vec::with_capacity(plan.nodes.len());
    for n in &plan.nodes {
        nodes.push(w3::NodeTier {
            node_id: ws(n.node_id.clone()),
            difficulty_tier_requested: n.difficulty_tier_requested.map(tier_ordinal).unwrap_or(-1),
            difficulty_tier_effective: n.difficulty_tier_effective.map(tier_ordinal).unwrap_or(-1),
            openrouter_model_requested: ws(n
                .openrouter_model_requested
                .clone()
                .unwrap_or_default()),
            openrouter_model_resolved: ws(n.openrouter_model_resolved.clone().unwrap_or_default()),
        });
    }
    w3::WorkflowNodeTiers {
        workflow_id: ws(plan.workflow_id.clone()),
        plan_revision: 1,
        schema_version: 1,
        plan_hash: ws(plan.plan_hash.clone()),
        nodes: bounded::<_, 32>(nodes),
        created_at_ns,
    }
}

/// Ordinal do tier no wire v3 (0=low, 1=medium, 2=advanced, 3=ultra).
pub const fn tier_ordinal(tier: openrouter::Tier) -> i32 {
    match tier {
        openrouter::Tier::Low => 0,
        openrouter::Tier::Medium => 1,
        openrouter::Tier::Advanced => 2,
        openrouter::Tier::Ultra => 3,
    }
}

/// `approval_state` derivado do status do plano compilado.
pub const fn approval_state_for(status: crate::compiler_v2::PlanStatusV2) -> i32 {
    match status {
        crate::compiler_v2::PlanStatusV2::WaitingApproval => APPROVAL_PENDING,
        crate::compiler_v2::PlanStatusV2::ReadyToExecute => APPROVAL_NOT_REQUIRED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler_v2::{ExecutionPlanNodeV2, ExecutionPlanV2, PlanStatusV2};
    use crate::proposal_v2::{
        Capability, InputRef, NodeAction, OutputDecl, PlanProposalV2, ProposalNodeV2,
        ProposalStatus,
    };
    use crate::tags::{OutputType, QosProfile};
    use openrouter::Tier;

    fn compiled() -> CompiledPlanV2 {
        let proposal = PlanProposalV2 {
            schema_version: "plan-proposal.v2".into(),
            status: ProposalStatus::Ready,
            summary: "s".into(),
            questions: vec![],
            nodes: vec![ProposalNodeV2 {
                node_id: "audit".into(),
                title: "Auditar".into(),
                instruction: "Audite.".into(),
                action: NodeAction::Llm,
                capability: Capability::Analysis,
                tool_id: None,
                depends_on: vec![],
                input_refs: vec![InputRef {
                    name: "pedido".into(),
                    source: InputSource::User,
                    node_id: None,
                    output_key: Some("intent".into()),
                }],
                outputs: vec![OutputDecl {
                    key: "findings".into(),
                    output_type: OutputType::Json,
                }],
                difficulty_tier: Some(Tier::Advanced),
                tier_rationale: None,
            }],
            final_node_id: Some("audit".into()),
        };
        let execution_plan = ExecutionPlanV2 {
            schema_version: "execution-plan.v2".into(),
            workflow_id: "wf-1".into(),
            request_id: "req-1".into(),
            plan_hash: "hash-abc".into(),
            status: PlanStatusV2::WaitingApproval,
            policy_version: "v2".into(),
            policy_hash: "ph".into(),
            planner_model: "openai/gpt-6-luna".into(),
            prompt_hash: "prh".into(),
            catalog_hash: "ch".into(),
            final_node_id: "audit".into(),
            nodes: vec![ExecutionPlanNodeV2 {
                node_id: "audit".into(),
                task_id: "laya1-x".into(),
                action: "llm".into(),
                agent_id: None,
                effective_qos_profile: QosProfile::Critical,
                endpoint_profile_id: "dds-profile-critical-v1".into(),
                depends_on: vec![],
                difficulty_tier_requested: Some(Tier::Advanced),
                difficulty_tier_effective: Some(Tier::Advanced),
                openrouter_model_requested: Some("z-ai/glm-5.3".into()),
                openrouter_model_resolved: Some("z-ai/glm-5.3".into()),
                max_input_tokens: 1000,
                max_output_tokens: 500,
                attempt_limit: 1,
                deadline_ms: 1000,
            }],
        };
        CompiledPlanV2 {
            candidate: workflow_engine::dag::PlanCandidate {
                planner_id: "openai/gpt-6-luna".into(),
                planner_revision: "prh".into(),
                planner_tokens: 10,
                nodes: vec![],
            },
            execution_plan,
            plan_hash: "hash-abc".into(),
            user_keys: vec!["intent".into()],
            proposal,
        }
    }

    fn ctx() -> PlanMetaContext {
        PlanMetaContext {
            plan_revision: 1,
            intent_revision: 3,
            effective_decision_id: "dec-req-1".into(),
            approval_state: APPROVAL_PENDING,
            workflow_qos_profile: 1,
            max_parallelism: 2,
            created_at_ns: 42,
        }
    }

    #[test]
    #[allow(clippy::iter_next_slice)] // com `dds` os campos são DdsBoundedSequence
    fn plan_meta_carries_identity_and_node_refs() {
        let meta = to_plan_meta(&compiled(), &ctx());
        assert_eq!(meta.workflow_id.to_string(), "wf-1");
        assert_eq!(meta.plan_hash.to_string(), "hash-abc");
        assert_eq!(meta.planner_model.to_string(), "openai/gpt-6-luna");
        assert_eq!(meta.effective_decision_id.to_string(), "dec-req-1");
        assert_eq!(meta.approval_state, APPROVAL_PENDING);
        assert_eq!(meta.nodes.len(), 1);
        let node = meta.nodes.iter().next().expect("no");
        assert_eq!(node.node_id.to_string(), "audit");
        assert_eq!(node.action, 0, "llm");
        assert_eq!(node.effective_qos_profile, 1, "critical");
        let input = node.input_refs.iter().next().expect("input_ref");
        assert_eq!(input.name.to_string(), "pedido");
        assert_eq!(input.source, 0, "user");
        assert_eq!(input.output_key.to_string(), "intent");
        let out = node.outputs.iter().next().expect("output");
        assert_eq!(out.key.to_string(), "findings");
        assert_eq!(out.output_type, 1, "json");
    }

    #[test]
    fn approval_state_follows_plan_status() {
        assert_eq!(
            approval_state_for(PlanStatusV2::WaitingApproval),
            APPROVAL_PENDING
        );
        assert_eq!(
            approval_state_for(PlanStatusV2::ReadyToExecute),
            APPROVAL_NOT_REQUIRED
        );
    }
}
