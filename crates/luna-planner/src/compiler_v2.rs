//! Compilador v2 (W3): plan-proposal.v2 + catalogo -> execution-plan.v2.
//!
//! O modelo de cada no NUNCA vem do texto do LLM: o tier e proposto pelo Luna,
//! o usuario pode fixa-lo (imutavel) e o Rust resolve o modelo pelo CATALOGO.
//! Tier nao e QoS e nao altera transporte DDS.

use crate::digest::hex;
use crate::proposal_v2::{InputSource, NodeAction, PlanProposalV2, ProposalStatus};
use crate::request::{effective_node_qos, is_valid_node_id, AdminPolicy, WorkflowRequest};
use crate::tags::{Approval, Mode, QosProfile};
use openrouter::{ModelCatalog, Tier};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use workflow_engine::dag::{CandidateNode, NodeKindCand, PlanCandidate};
use workflow_engine::task_id::laya1_task_id;

pub const SCHEMA_VERSION: &str = "execution-plan.v2";
pub const MAX_NODES: usize = 32;
pub const MAX_INSTRUCTION_BYTES: usize = 8_192;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatusV2 {
    ReadyToExecute,
    WaitingApproval,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionPlanNodeV2 {
    pub node_id: String,
    pub task_id: String,
    pub action: String,
    pub agent_id: Option<String>,
    pub effective_qos_profile: QosProfile,
    pub endpoint_profile_id: String,
    pub depends_on: Vec<String>,
    pub difficulty_tier_requested: Option<Tier>,
    pub difficulty_tier_effective: Option<Tier>,
    pub openrouter_model_requested: Option<String>,
    pub openrouter_model_resolved: Option<String>,
    pub max_input_tokens: u32,
    pub max_output_tokens: u32,
    pub attempt_limit: u32,
    pub deadline_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionPlanV2 {
    pub schema_version: String,
    pub workflow_id: String,
    pub request_id: String,
    pub plan_hash: String,
    pub status: PlanStatusV2,
    pub policy_version: String,
    pub policy_hash: String,
    pub planner_model: String,
    pub prompt_hash: String,
    pub catalog_hash: String,
    pub final_node_id: String,
    pub nodes: Vec<ExecutionPlanNodeV2>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompiledPlanV2 {
    pub candidate: PlanCandidate,
    pub execution_plan: ExecutionPlanV2,
    pub plan_hash: String,
    pub user_keys: Vec<String>,
    /// Proposta VALIDADA (fonte dos nomes de `input_refs` e dos tipos de
    /// saída, que o `ExecutionPlanV2` não carrega) — usada na projeção de
    /// `Workflow.PlanMeta` (W4).
    pub proposal: PlanProposalV2,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompileV2Error {
    #[error("proposta nao esta ready: {0:?}")]
    NotReady(ProposalStatus),
    #[error("node_id invalido: {0:?}")]
    InvalidNodeId(String),
    #[error("node_id duplicado: {0}")]
    DuplicateNode(String),
    #[error("limite de nos excedido: {0}")]
    TooManyNodes(usize),
    #[error("no {0} declara {1} saidas; o contrato correlaciona exatamente uma")]
    MultipleOutputs(String, usize),
    #[error("no {0} sem saida declarada")]
    NoOutputs(String),
    #[error("no {0} usa action=tool, rejeitado ate o gate V10")]
    ToolRejected(String),
    #[error("no {0} com action {1:?} nao pode declarar tool_id")]
    ToolIdNotAllowed(String, NodeAction),
    #[error("no llm {0} sem difficulty_tier e sem tier do usuario")]
    MissingTier(String),
    #[error("final_node_id {0:?} nao existe")]
    UnknownFinalNode(String),
    #[error("input_ref {0} do no {1} aponta para saida nao declarada de {2}")]
    UnknownOutputRef(String, String, String),
    #[error("input_ref {0} do no {1} aponta para no que nao e predecessor")]
    NotAPredecessor(String, String),
    #[error("input_ref {0} do no {1} usa chave de usuario indisponivel: {2}")]
    UnknownUserKey(String, String, String),
    #[error("input_ref {0} do no {1} com source=user exige node_id nulo")]
    UserRefWithNode(String, String),
    #[error("input_ref {0} do no {1} com source=node exige node_id e output_key")]
    NodeRefIncomplete(String, String),
    #[error("modo sequential exige cadeia linear (no {0})")]
    NotLinear(String),
    #[error("user_dag: o grafo proposto difere do solicitado ({0})")]
    UserDagMutated(String),
    #[error("instruction do no {0} excede {MAX_INSTRUCTION_BYTES} bytes")]
    InstructionTooLong(String),
    #[error("perfil de QoS {0} indisponivel para o no {1}")]
    QosUnavailable(QosProfile, String),
    #[error("validacao de DAG falhou: {0}")]
    Dag(String),
    #[error("orcamento agregado excedido")]
    Budget,
    #[error("politica de tokens: {0}")]
    TokenPolicy(String),
    /// Teto explícito por nó que não cabe no orçamento agregado do workflow
    /// (REQ-TOKEN-003: rejeitar, nunca reduzir um braço em silêncio).
    #[error(
        "politica de tokens: teto por no {requested} excede o orcamento agregado {aggregate} \
         (planner {planner} + {nodes} nos)"
    )]
    TokenPolicyExceeded {
        requested: u32,
        planner: u64,
        nodes: u32,
        aggregate: u32,
    },
}

pub struct CompileV2Input<'a> {
    pub proposal: &'a PlanProposalV2,
    pub request: &'a WorkflowRequest,
    pub policy: &'a AdminPolicy,
    pub intent: &'a dds_contract::workflow::dds_llm_workflow_v1::WorkflowIntent,
    pub catalog: &'a ModelCatalog,
    pub workflow_id: String,
    pub plan_revision: u32,
    pub planner_model: String,
    pub planner_tokens: u64,
    pub prompt_hash: String,
    pub policy_version: String,
    pub policy_hash: String,
    pub now_ns: u64,
    /// Tier fixado pelo usuario (imutavel para o modelo).
    pub user_tier: Option<Tier>,
}

pub fn compile_v2(input: &CompileV2Input<'_>) -> Result<CompiledPlanV2, CompileV2Error> {
    let proposal = input.proposal;
    if proposal.status != ProposalStatus::Ready {
        return Err(CompileV2Error::NotReady(proposal.status));
    }
    if proposal.nodes.len() > MAX_NODES {
        return Err(CompileV2Error::TooManyNodes(proposal.nodes.len()));
    }

    let mut user_keys = vec!["intent".to_string()];
    for i in 0..input.request.attachments.len() {
        user_keys.push(format!("attachment_{i}"));
    }

    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut outputs_by_node: std::collections::HashMap<&str, &str> =
        std::collections::HashMap::new();
    for node in &proposal.nodes {
        if !is_valid_node_id(&node.node_id) {
            return Err(CompileV2Error::InvalidNodeId(node.node_id.clone()));
        }
        if !seen.insert(node.node_id.as_str()) {
            return Err(CompileV2Error::DuplicateNode(node.node_id.clone()));
        }
        match node.outputs.len() {
            0 => return Err(CompileV2Error::NoOutputs(node.node_id.clone())),
            1 => {
                outputs_by_node.insert(node.node_id.as_str(), node.outputs[0].key.as_str());
            }
            n => return Err(CompileV2Error::MultipleOutputs(node.node_id.clone(), n)),
        }
        if node.action == NodeAction::Tool {
            return Err(CompileV2Error::ToolRejected(node.node_id.clone()));
        }
        if node.tool_id.is_some() {
            return Err(CompileV2Error::ToolIdNotAllowed(
                node.node_id.clone(),
                node.action,
            ));
        }
        if node.instruction.len() > MAX_INSTRUCTION_BYTES {
            return Err(CompileV2Error::InstructionTooLong(node.node_id.clone()));
        }
        if node.action == NodeAction::Llm
            && node.difficulty_tier.is_none()
            && input.user_tier.is_none()
        {
            return Err(CompileV2Error::MissingTier(node.node_id.clone()));
        }
    }

    if !seen.contains(proposal.final_node_id.as_deref().unwrap_or("")) {
        return Err(CompileV2Error::UnknownFinalNode(
            proposal.final_node_id.clone().unwrap_or_default(),
        ));
    }

    match input.request.directives.mode {
        Mode::Sequential => {
            let mut successors: std::collections::HashMap<&str, usize> =
                std::collections::HashMap::new();
            for node in &proposal.nodes {
                if node.depends_on.len() > 1 {
                    return Err(CompileV2Error::NotLinear(node.node_id.clone()));
                }
                for dep in &node.depends_on {
                    *successors.entry(dep.as_str()).or_insert(0) += 1;
                }
            }
            for (dep, count) in successors {
                if count > 1 {
                    return Err(CompileV2Error::NotLinear(dep.to_string()));
                }
            }
        }
        Mode::UserDag => {
            let requested: std::collections::BTreeMap<&str, &crate::request::RequestedStep> = input
                .request
                .requested_steps
                .iter()
                .map(|s| (s.node_id.as_str(), s))
                .collect();
            let proposed: std::collections::BTreeMap<&str, &crate::proposal_v2::ProposalNodeV2> =
                proposal
                    .nodes
                    .iter()
                    .map(|n| (n.node_id.as_str(), n))
                    .collect();
            if requested.keys().ne(proposed.keys()) {
                return Err(CompileV2Error::UserDagMutated(
                    "conjunto de nos diverge".into(),
                ));
            }
            for (id, step) in &requested {
                let node = proposed[id];
                let mut want = step.depends_on.clone();
                let mut got = node.depends_on.clone();
                want.sort();
                got.sort();
                if want != got {
                    return Err(CompileV2Error::UserDagMutated(format!(
                        "arestas de {id} divergem"
                    )));
                }
            }
        }
        Mode::AutoDag => {}
    }

    let nodes_count = proposal.nodes.len() as u32;
    // REQ-TOKEN-001/004: o teto por nó vem da POLÍTICA quando explícito. A
    // derivação implícita `(agregado − planner)/nós` — que produziu 526 com
    // 1600/20/3 e assimetria com os braços Python — fica apenas como fallback
    // legado. Um teto explícito que não cabe no agregado é REJEITADO.
    let max_tokens = match input.policy.max_output_tokens_per_node {
        Some(explicit) => crate::token_policy::resolve_node_limit(
            Some(explicit),
            input.intent.max_tokens,
            input.planner_tokens,
            nodes_count,
        )
        .map_err(|e| match e {
            crate::token_policy::TokenPolicyError::NodeLimitExceedsAggregate {
                requested,
                planner,
                nodes,
                aggregate,
            } => CompileV2Error::TokenPolicyExceeded {
                requested,
                planner,
                nodes,
                aggregate,
            },
            other => CompileV2Error::TokenPolicy(other.to_string()),
        })?,
        None => {
            let ceiling = input
                .intent
                .max_tokens
                .saturating_sub(u32::try_from(input.planner_tokens).unwrap_or(u32::MAX));
            let derived = ceiling / nodes_count.max(1);
            if derived == 0 {
                return Err(CompileV2Error::Budget);
            }
            derived
        }
    };

    let mut candidate_nodes = Vec::with_capacity(proposal.nodes.len());
    let mut plan_nodes = Vec::with_capacity(proposal.nodes.len());

    for node in &proposal.nodes {
        let mut inputs: Vec<(String, String)> = Vec::new();
        for r in &node.input_refs {
            match r.source {
                InputSource::User => {
                    if r.node_id.is_some() {
                        return Err(CompileV2Error::UserRefWithNode(
                            r.name.clone(),
                            node.node_id.clone(),
                        ));
                    }
                    let key = r.output_key.clone().unwrap_or_default();
                    if !user_keys.contains(&key) {
                        return Err(CompileV2Error::UnknownUserKey(
                            r.name.clone(),
                            node.node_id.clone(),
                            key,
                        ));
                    }
                }
                InputSource::Node => {
                    let (Some(producer), Some(key)) = (&r.node_id, &r.output_key) else {
                        return Err(CompileV2Error::NodeRefIncomplete(
                            r.name.clone(),
                            node.node_id.clone(),
                        ));
                    };
                    if !node.depends_on.contains(producer) {
                        return Err(CompileV2Error::NotAPredecessor(
                            r.name.clone(),
                            node.node_id.clone(),
                        ));
                    }
                    match outputs_by_node.get(producer.as_str()) {
                        Some(declared) if *declared == key.as_str() => {}
                        _ => {
                            return Err(CompileV2Error::UnknownOutputRef(
                                r.name.clone(),
                                node.node_id.clone(),
                                producer.clone(),
                            ))
                        }
                    }
                    inputs.push((producer.clone(), key.clone()));
                }
            }
        }

        let step = input
            .request
            .requested_steps
            .iter()
            .find(|s| s.node_id == node.node_id)
            .cloned();
        let qos = match &step {
            Some(s) => effective_node_qos(input.policy, input.request, s).map_err(|_| {
                CompileV2Error::QosUnavailable(
                    input.request.directives.qos_profile,
                    node.node_id.clone(),
                )
            })?,
            None => input.request.directives.qos_profile,
        };
        if !input.policy.allowed_qos_profiles.contains(&qos) {
            return Err(CompileV2Error::QosUnavailable(qos, node.node_id.clone()));
        }

        // tier efetivo: usuario fixa (imutavel) > proposta do Luna
        let requested_tier = node.difficulty_tier;
        let effective_tier = if node.action == NodeAction::Llm {
            input.user_tier.or(requested_tier)
        } else {
            None
        };
        let model_requested =
            effective_tier.map(|t| input.catalog.requested_model_for(t).to_string());
        let model_resolved = effective_tier.map(|t| input.catalog.model_for(t).to_string());

        let priority = match qos {
            QosProfile::Critical => 10,
            _ => 5,
        };

        candidate_nodes.push(CandidateNode {
            node_id: node.node_id.clone(),
            kind: NodeKindCand::Inference,
            required_capabilities: vec![node.capability.as_str().to_string()],
            model_id: model_resolved.clone().unwrap_or_default(),
            target_agent_id: String::new(),
            prompt_template: node.instruction.clone(),
            dependencies: node.depends_on.clone(),
            output_names: vec![node.outputs[0].key.clone()],
            inputs,
            max_attempts: 1,
            max_tokens: u64::from(max_tokens),
            max_output_bytes: 65_536,
            deadline_ns: 0,
            priority,
            side_effect_key: String::new(),
        });

        plan_nodes.push(ExecutionPlanNodeV2 {
            node_id: node.node_id.clone(),
            task_id: laya1_task_id(&input.workflow_id, input.plan_revision, &node.node_id, 1),
            action: match node.action {
                NodeAction::Llm => "llm".into(),
                NodeAction::Join => "join".into(),
                NodeAction::Tool => "tool".into(),
            },
            agent_id: None,
            effective_qos_profile: qos,
            endpoint_profile_id: format!("dds-profile-{}-v1", qos.as_str()),
            depends_on: node.depends_on.clone(),
            difficulty_tier_requested: requested_tier,
            difficulty_tier_effective: effective_tier,
            openrouter_model_requested: model_requested,
            openrouter_model_resolved: model_resolved,
            max_input_tokens: input.catalog.limits.max_input_tokens,
            max_output_tokens: input.catalog.limits.max_output_tokens,
            attempt_limit: input.catalog.limits.max_attempts,
            deadline_ms: input.request.directives.deadline_ms,
        });
    }

    let candidate = PlanCandidate {
        planner_id: input.planner_model.clone(),
        planner_revision: input.prompt_hash.clone(),
        planner_tokens: input.planner_tokens,
        nodes: candidate_nodes,
    };

    workflow_engine::dag::validate_candidate(&candidate, input.intent, input.now_ns).map_err(
        |e| match e {
            workflow_engine::dag::DagError::AggregateBudget { .. } => CompileV2Error::Budget,
            other => CompileV2Error::Dag(other.to_string()),
        },
    )?;

    let status = match input.request.directives.approval {
        Approval::PlanOnly => PlanStatusV2::WaitingApproval,
        _ => PlanStatusV2::ReadyToExecute,
    };

    let mut execution_plan = ExecutionPlanV2 {
        schema_version: SCHEMA_VERSION.to_string(),
        workflow_id: input.workflow_id.clone(),
        request_id: input.request.request_id.clone(),
        plan_hash: String::new(),
        status,
        policy_version: input.policy_version.clone(),
        policy_hash: input.policy_hash.clone(),
        planner_model: input.planner_model.clone(),
        prompt_hash: input.prompt_hash.clone(),
        catalog_hash: input.catalog.hash(),
        final_node_id: proposal.final_node_id.clone().unwrap_or_default(),
        nodes: plan_nodes,
    };
    let plan_hash = plan_hash_v2(&execution_plan);
    execution_plan.plan_hash = plan_hash.clone();

    Ok(CompiledPlanV2 {
        candidate,
        execution_plan,
        plan_hash,
        user_keys,
        proposal: proposal.clone(),
    })
}

/// SHA-256 do ExecutionPlan v2 com plan_hash excluido da preimage.
pub fn plan_hash_v2(plan: &ExecutionPlanV2) -> String {
    let mut canonical = plan.clone();
    canonical.plan_hash = String::new();
    let json = serde_json::to_string(&canonical).expect("execution plan v2 serializavel");
    hex(Sha256::digest(json.as_bytes()))
}
