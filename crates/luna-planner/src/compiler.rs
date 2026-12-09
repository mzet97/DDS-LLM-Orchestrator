//! Compilador de plano (F4 / B2).
//!
//! PlanProposal (saida do modelo, NAO confiavel) -> PlanCandidate ->
//! dag::validate_candidate (autoridade final) -> ExecutionPlan canonico com
//! plan_hash -> projecoes para Workflow.Plan (v1) e Workflow.PlanMeta (v2).
//!
//! Decisoes fixadas pelo plano de destravamento:
//! - NO MAXIMO UMA SAIDA POR NO (TaskOutput nao tem nome; o runtime so
//!   correlaciona um artefato por task);
//! - action=tool e REJEITADO (gate V10 de idempotencia/autorizacao);
//! - QoS NUNCA vem do modelo: effective_qos_profile e do workflow, com
//!   override so em user_dag e se a politica admin liberar;
//! - campos de execucao (max_tokens, max_attempts, deadline, priority,
//!   max_output_bytes, side_effect_key, model/target) sao do COMPILADOR.

use crate::digest::hex;
use crate::proposal::{InputSource, NodeAction, PlanProposal, ProposalStatus};
use crate::request::{effective_node_qos, is_valid_node_id, AdminPolicy, WorkflowRequest};
use crate::tags::{Mode, QosProfile};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use workflow_engine::dag::{CandidateNode, NodeKindCand, PlanCandidate};
use workflow_engine::task_id::laya1_task_id;

/// Teto de bytes do prompt_template (bound do PlanNode v1).
pub const MAX_PROMPT_TEMPLATE_BYTES: usize = 8_192;
/// Teto de bytes do instruction do modelo.
pub const MAX_INSTRUCTION_BYTES: usize = 8_192;
/// Limite de nos do contrato v1.
pub const MAX_NODES: usize = 32;

/// Artefato canonico e imutavel do plano compilado (execution-plan.v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionPlan {
    pub schema_version: String,
    pub workflow_id: String,
    pub request_id: String,
    pub plan_hash: String,
    pub status: PlanStatus,
    pub policy_version: String,
    pub policy_hash: String,
    pub planner_model: String,
    pub prompt_hash: String,
    pub catalog_hash: String,
    pub final_node_id: String,
    pub nodes: Vec<ExecutionPlanNode>,
}

/// Status do plano compilado (nenhum deles autoriza execucao sozinho).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    ReadyToExecute,
    WaitingApproval,
}

/// No do plano compilado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionPlanNode {
    pub node_id: String,
    pub task_id: String,
    pub action: String,
    pub agent_id: Option<String>,
    pub effective_qos_profile: QosProfile,
    pub endpoint_profile_id: String,
    pub depends_on: Vec<String>,
    pub timeout_ms: u64,
    pub retry_limit: u32,
}

/// Metadados por no que o contrato v1 nao carrega (vao para o PlanMeta v2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeMeta {
    pub node_id: String,
    pub effective_qos_profile: QosProfile,
    pub endpoint_profile_id: String,
    pub approval_required: bool,
    /// (nome, source, node_id, output_key) na ordem declarada.
    pub input_refs: Vec<(String, InputSource, Option<String>, Option<String>)>,
    /// (chave, tipo) — sempre exatamente uma.
    pub outputs: Vec<(String, crate::tags::OutputType)>,
}

/// Resultado da compilacao.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledPlan {
    pub candidate: PlanCandidate,
    pub execution_plan: ExecutionPlan,
    pub plan_hash: String,
    pub node_meta: Vec<NodeMeta>,
    /// Chaves de entrada do usuario efetivamente disponiveis.
    pub user_keys: Vec<String>,
}

/// Erros tipados da compilacao (mapeados para ReasonCode no engine).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompileError {
    #[error("proposta nao esta ready: {0:?}")]
    NotReady(ProposalStatus),
    #[error("node_id invalido: {0:?}")]
    InvalidNodeId(String),
    #[error("node_id duplicado: {0}")]
    DuplicateNode(String),
    #[error("limite de nos excedido: {0} > {MAX_NODES}")]
    TooManyNodes(usize),
    #[error("no {0} declara {1} saidas; o contrato v1 correlaciona exatamente uma")]
    MultipleOutputs(String, usize),
    #[error("no {0} sem saida declarada")]
    NoOutputs(String),
    #[error("no {0} usa action=tool, rejeitado ate o gate V10")]
    ToolRejected(String),
    #[error("no {0} com action {1:?} nao pode declarar tool_id")]
    ToolIdNotAllowed(String, NodeAction),
    #[error("capability {0} fora do catalogo rev {1}")]
    UnknownCapability(String, u32),
    #[error("final_node_id {0:?} nao existe no plano")]
    UnknownFinalNode(String),
    #[error("input_ref {0} do no {1} aponta para saida nao declarada de {2}")]
    UnknownOutputRef(String, String, String),
    #[error("input_ref {0} do no {1} aponta para no que nao e predecessor")]
    NotAPredecessor(String, String),
    #[error("input_ref {0} do no {1} usa chave de usuario nao disponivel: {2}")]
    UnknownUserKey(String, String, String),
    #[error("input_ref {0} do no {1} com source=user exige node_id nulo")]
    UserRefWithNode(String, String),
    #[error("input_ref {0} do no {1} com source=node exige node_id e output_key")]
    NodeRefIncomplete(String, String),
    #[error("modo sequential exige cadeia linear (no {0})")]
    NotLinear(String),
    #[error("modo user_dag: o grafo proposto difere do solicitado ({0})")]
    UserDagMutated(String),
    #[error("instruction do no {0} excede {MAX_INSTRUCTION_BYTES} bytes")]
    InstructionTooLong(String),
    #[error("perfil de QoS {0} indisponivel para o no {1}")]
    QosUnavailable(QosProfile, String),
    #[error("validacao de DAG falhou: {0}")]
    Dag(String),
    #[error("orcamento agregado excedido")]
    Budget,
}

/// Entrada da compilacao.
#[derive(Debug, Clone)]
pub struct CompileInput<'a> {
    pub proposal: &'a PlanProposal,
    pub request: &'a WorkflowRequest,
    pub policy: &'a AdminPolicy,
    pub intent: &'a dds_contract::workflow::dds_llm_workflow_v1::WorkflowIntent,
    pub workflow_id: String,
    pub plan_revision: u32,
    pub catalog_revision: u32,
    pub planner_model: String,
    pub planner_tokens: u64,
    pub prompt_hash: String,
    pub policy_hash: String,
    pub catalog_hash: String,
    pub policy_version: String,
    pub now_ns: u64,
}

/// Compila a proposta em plano executavel (sem publicar nada).
pub fn compile(input: &CompileInput<'_>) -> Result<CompiledPlan, CompileError> {
    let proposal = input.proposal;
    if proposal.status != ProposalStatus::Ready {
        return Err(CompileError::NotReady(proposal.status));
    }
    if proposal.nodes.len() > MAX_NODES {
        return Err(CompileError::TooManyNodes(proposal.nodes.len()));
    }

    // chaves de entrada do usuario efetivamente disponibilizadas pelo Rust
    let mut user_keys = vec!["intent".to_string()];
    for i in 0..input.request.attachments.len() {
        user_keys.push(format!("attachment_{i}"));
    }

    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut outputs_by_node: std::collections::HashMap<&str, &str> =
        std::collections::HashMap::new();
    for node in &proposal.nodes {
        if !is_valid_node_id(&node.node_id) {
            return Err(CompileError::InvalidNodeId(node.node_id.clone()));
        }
        if !seen.insert(node.node_id.as_str()) {
            return Err(CompileError::DuplicateNode(node.node_id.clone()));
        }
        match node.outputs.len() {
            0 => return Err(CompileError::NoOutputs(node.node_id.clone())),
            1 => {
                outputs_by_node.insert(node.node_id.as_str(), node.outputs[0].key.as_str());
            }
            n => return Err(CompileError::MultipleOutputs(node.node_id.clone(), n)),
        }
        if node.action == NodeAction::Tool {
            return Err(CompileError::ToolRejected(node.node_id.clone()));
        }
        if node.tool_id.is_some() {
            return Err(CompileError::ToolIdNotAllowed(
                node.node_id.clone(),
                node.action,
            ));
        }
        if node.instruction.len() > MAX_INSTRUCTION_BYTES {
            return Err(CompileError::InstructionTooLong(node.node_id.clone()));
        }
    }

    if !seen.contains(proposal.final_node_id.as_deref().unwrap_or("")) {
        return Err(CompileError::UnknownFinalNode(
            proposal.final_node_id.clone().unwrap_or_default(),
        ));
    }

    // semantica de modo
    match input.request.directives.mode {
        Mode::Sequential => {
            let mut successors: std::collections::HashMap<&str, usize> =
                std::collections::HashMap::new();
            for node in &proposal.nodes {
                if node.depends_on.len() > 1 {
                    return Err(CompileError::NotLinear(node.node_id.clone()));
                }
                for dep in &node.depends_on {
                    *successors.entry(dep.as_str()).or_insert(0) += 1;
                }
            }
            for (dep, count) in successors {
                if count > 1 {
                    return Err(CompileError::NotLinear(dep.to_string()));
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
            let proposed: std::collections::BTreeMap<&str, &crate::proposal::ProposalNode> =
                proposal
                    .nodes
                    .iter()
                    .map(|n| (n.node_id.as_str(), n))
                    .collect();
            if requested.keys().ne(proposed.keys()) {
                return Err(CompileError::UserDagMutated(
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
                    return Err(CompileError::UserDagMutated(format!(
                        "arestas de {id} divergem"
                    )));
                }
            }
        }
        Mode::AutoDag => {}
    }

    // plano de execucao por no
    let mut candidate_nodes = Vec::with_capacity(proposal.nodes.len());
    let mut plan_nodes = Vec::with_capacity(proposal.nodes.len());
    let mut node_meta = Vec::with_capacity(proposal.nodes.len());

    for node in &proposal.nodes {
        let mut inputs: Vec<(String, String)> = Vec::new();
        let mut meta_refs = Vec::new();
        for r in &node.input_refs {
            match r.source {
                InputSource::User => {
                    if r.node_id.is_some() {
                        return Err(CompileError::UserRefWithNode(
                            r.name.clone(),
                            node.node_id.clone(),
                        ));
                    }
                    let key = r.output_key.clone().unwrap_or_default();
                    if !user_keys.contains(&key) {
                        return Err(CompileError::UnknownUserKey(
                            r.name.clone(),
                            node.node_id.clone(),
                            key,
                        ));
                    }
                }
                InputSource::Node => {
                    let (Some(producer), Some(key)) = (&r.node_id, &r.output_key) else {
                        return Err(CompileError::NodeRefIncomplete(
                            r.name.clone(),
                            node.node_id.clone(),
                        ));
                    };
                    if !node.depends_on.contains(producer) {
                        return Err(CompileError::NotAPredecessor(
                            r.name.clone(),
                            node.node_id.clone(),
                        ));
                    }
                    match outputs_by_node.get(producer.as_str()) {
                        Some(declared) if *declared == key.as_str() => {}
                        _ => {
                            return Err(CompileError::UnknownOutputRef(
                                r.name.clone(),
                                node.node_id.clone(),
                                producer.clone(),
                            ))
                        }
                    }
                    inputs.push((producer.clone(), key.clone()));
                }
            }
            meta_refs.push((
                r.name.clone(),
                r.source,
                r.node_id.clone(),
                r.output_key.clone(),
            ));
        }

        let qos = effective_node_qos(input.policy, input.request, &step_for(input, &node.node_id))
            .map_err(|_| {
                CompileError::QosUnavailable(
                    input.request.directives.qos_profile,
                    node.node_id.clone(),
                )
            })?;
        if !input.policy.allowed_qos_profiles.contains(&qos) {
            return Err(CompileError::QosUnavailable(qos, node.node_id.clone()));
        }

        let priority = match qos {
            QosProfile::Critical => 10,
            _ => 5,
        };
        let max_attempts = 1u32;
        // O orcamento agregado (dag.rs) inclui planner_tokens: o teto por no
        // e o que sobra do teto da intencao depois da reserva do planner.
        let nodes = proposal.nodes.len() as u32;
        let ceiling = input
            .intent
            .max_tokens
            .saturating_sub(u32::try_from(input.planner_tokens).unwrap_or(u32::MAX));
        let max_tokens = ceiling / nodes.max(1);
        if max_tokens == 0 {
            return Err(CompileError::Budget);
        }
        // Deadline por no NAO e fixado aqui: o compilador nao e dono do relogio
        // do workflow, e o intent que o engine valida pode ter um deadline
        // alguns nanossegundos anterior ao do adaptador (o dag.rs rejeita
        // node.deadline_ns > intent.deadline_ns). O prazo efetivo continua
        // sendo o do workflow, aplicado na materializacao; o valor por no
        // viaja em ExecutionPlanNode.timeout_ms.
        let deadline_ns = 0u64;

        candidate_nodes.push(CandidateNode {
            node_id: node.node_id.clone(),
            kind: NodeKindCand::Inference,
            required_capabilities: vec![node.capability.as_str().to_string()],
            model_id: String::new(),
            target_agent_id: String::new(),
            prompt_template: node.instruction.clone(),
            dependencies: node.depends_on.clone(),
            output_names: vec![node.outputs[0].key.clone()],
            inputs,
            max_attempts,
            max_tokens: u64::from(max_tokens),
            max_output_bytes: 65_536,
            deadline_ns,
            priority,
            side_effect_key: String::new(),
        });

        plan_nodes.push(ExecutionPlanNode {
            node_id: node.node_id.clone(),
            task_id: laya1_task_id(&input.workflow_id, input.plan_revision, &node.node_id, 1),
            action: match node.action {
                NodeAction::Llm => "llm".to_string(),
                NodeAction::Join => "join".to_string(),
                NodeAction::Tool => "tool".to_string(),
            },
            agent_id: None,
            effective_qos_profile: qos,
            endpoint_profile_id: format!("dds-profile-{}-v1", qos.as_str()),
            depends_on: node.depends_on.clone(),
            timeout_ms: input.request.directives.deadline_ms,
            retry_limit: max_attempts.saturating_sub(1),
        });

        node_meta.push(NodeMeta {
            node_id: node.node_id.clone(),
            effective_qos_profile: qos,
            endpoint_profile_id: format!("dds-profile-{}-v1", qos.as_str()),
            // Em v1 nao ha efeitos externos (tool rejeitado): so a politica
            // 'always' exige aprovacao por no.
            approval_required: input.request.directives.approval == crate::tags::Approval::Always,
            input_refs: meta_refs,
            outputs: node
                .outputs
                .iter()
                .map(|o| (o.key.clone(), o.output_type))
                .collect(),
        });
    }

    let candidate = PlanCandidate {
        planner_id: input.planner_model.clone(),
        planner_revision: input.prompt_hash.clone(),
        planner_tokens: input.planner_tokens,
        nodes: candidate_nodes,
    };

    // autoridade final: o validador de DAG do engine
    workflow_engine::dag::validate_candidate(&candidate, input.intent, input.now_ns).map_err(
        |e| match e {
            workflow_engine::dag::DagError::AggregateBudget { .. } => CompileError::Budget,
            other => CompileError::Dag(other.to_string()),
        },
    )?;

    let status = match input.request.directives.approval {
        crate::tags::Approval::PlanOnly => PlanStatus::WaitingApproval,
        _ => PlanStatus::ReadyToExecute,
    };

    let mut execution_plan = ExecutionPlan {
        schema_version: "execution-plan.v1".to_string(),
        workflow_id: input.workflow_id.clone(),
        request_id: input.request.request_id.clone(),
        plan_hash: String::new(),
        status,
        policy_version: input.policy_version.clone(),
        policy_hash: input.policy_hash.clone(),
        planner_model: input.planner_model.clone(),
        prompt_hash: input.prompt_hash.clone(),
        catalog_hash: input.catalog_hash.clone(),
        final_node_id: proposal.final_node_id.clone().unwrap_or_default(),
        nodes: plan_nodes,
    };
    let plan_hash = plan_hash_of(&execution_plan);
    execution_plan.plan_hash = plan_hash.clone();

    Ok(CompiledPlan {
        candidate,
        execution_plan,
        plan_hash,
        node_meta,
        user_keys,
    })
}

/// SHA-256 do ExecutionPlan canonico com plan_hash excluido da preimage.
pub fn plan_hash_of(plan: &ExecutionPlan) -> String {
    let mut canonical = plan.clone();
    canonical.plan_hash = String::new();
    let json = serde_json::to_string(&canonical).expect("execution plan serializavel");
    hex(Sha256::digest(json.as_bytes()))
}

/// Passo solicitado correspondente (para override de QoS por no).
fn step_for(input: &CompileInput<'_>, node_id: &str) -> crate::request::RequestedStep {
    input
        .request
        .requested_steps
        .iter()
        .find(|s| s.node_id == node_id)
        .cloned()
        .unwrap_or(crate::request::RequestedStep {
            node_id: node_id.to_string(),
            goal: String::new(),
            depends_on: vec![],
            qos_override: None,
            output_type: crate::tags::OutputType::Text,
        })
}
