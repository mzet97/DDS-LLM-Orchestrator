//! workflow-request.v1 canonico + gate de politica (F2).
//!
//! O envelope e construido pelo Rust a partir das tags explicitas do usuario.
//! request_id e gerado/corroborado pelo servico (nunca vem do texto livre).
//! Precedencia: politica administrativa > override explicito por no > QoS do
//! workflow. Nenhum campo de QoS e aceito do modelo.

use crate::tags::{Approval, Mode, OutputFormat, OutputType, ParsedInput, Privacy, QosProfile};
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: &str = "workflow-request.v1";
pub const MAX_INTENT_CHARS: usize = 16_000;
pub const MAX_REQUEST_ID_CHARS: usize = 128;
pub const MAX_STEPS: usize = 32;
pub const MAX_ATTACHMENTS: usize = 16;
pub const MIN_DEADLINE_MS: u64 = 1_000;
pub const MAX_DEADLINE_MS: u64 = 3_600_000;
pub const MAX_BUDGET_MICROUSD: u64 = 100_000_000;
pub const MAX_PARALLELISM: u16 = 8;
pub const MAX_NODE_ID_LEN: usize = 48;

/// Diretivas canonicas (todas obrigatorias no envelope).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Directives {
    pub qos_profile: QosProfile,
    pub mode: Mode,
    pub max_parallelism: u16,
    pub deadline_ms: u64,
    pub budget_microusd: u64,
    pub output_format: OutputFormat,
    pub approval: Approval,
    pub privacy: Privacy,
}

/// Passo solicitado pelo usuario (modo user_dag) — imutavel para o planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestedStep {
    pub node_id: String,
    pub goal: String,
    pub depends_on: Vec<String>,
    pub qos_override: Option<QosProfile>,
    pub output_type: OutputType,
}

/// Anexo referenciado por hash (conteudo fora dos topicos DDS).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    pub artifact_ref: String,
    pub sha256: String,
    pub media_type: String,
}

/// Envelope canonico de entrada (workflow-request.v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowRequest {
    pub schema_version: String,
    pub request_id: String,
    pub intent: String,
    pub directives: Directives,
    pub requested_steps: Vec<RequestedStep>,
    pub attachments: Vec<Attachment>,
}

/// Erros tipados do gate (causa explicita; nunca degradacao silenciosa).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RequestError {
    #[error("schema_version invalido: {0:?} (esperado {SCHEMA_VERSION})")]
    SchemaVersion(String),
    #[error("request_id vazio ou acima de {MAX_REQUEST_ID_CHARS} caracteres")]
    InvalidRequestId,
    #[error("intent vazio ou acima de {MAX_INTENT_CHARS} caracteres ({len})")]
    IntentLength { len: usize },
    #[error("tag de QoS ausente: escolha explicita obrigatoria para executar")]
    QosMissing,
    #[error("perfil de QoS {0} nao liberado pela politica administrativa")]
    QosNotAllowed(QosProfile),
    #[error("max_parallelism {0} fora do intervalo permitido (1..8 e teto admin)")]
    ParallelismOutOfRange(u16),
    #[error("deadline_ms {0} fora do intervalo permitido (1000..3600000 e teto admin)")]
    DeadlineOutOfRange(u64),
    #[error("budget_microusd {0} fora do intervalo permitido (0..100000000 e teto admin)")]
    BudgetOutOfRange(u64),
    #[error("requested_steps com {0} itens (maximo {MAX_STEPS})")]
    TooManySteps(usize),
    #[error("attachments com {0} itens (maximo {MAX_ATTACHMENTS})")]
    TooManyAttachments(usize),
    #[error("node_id invalido: {0:?}")]
    InvalidNodeId(String),
    #[error("node_id duplicado: {0}")]
    DuplicateStep(String),
    #[error("passo {step} depende de {dep}, que nao existe")]
    UnknownStepDependency { step: String, dep: String },
    #[error("ciclo nos passos solicitados envolvendo {0}")]
    StepCycle(String),
    #[error("qos_override no passo {0} so e aceito em mode user_dag")]
    QosOverrideNotAllowed(String),
    #[error("qos_override {profile} no passo {step} nao liberado pela politica")]
    QosOverrideNotAllowedByPolicy { step: String, profile: QosProfile },
    #[error("sha256 invalido no anexo {0:?}")]
    InvalidSha256(String),
    #[error("privacy local_only bloqueia o planejador remoto (Luna)")]
    PrivacyBlocksRemotePlanner,
    #[error("mode user_dag exige requested_steps nao vazio")]
    UserDagWithoutSteps,
    #[error("anexos ({0}) exigem autorizacao explicita da politica para envio a terceiros")]
    AttachmentsNotAuthorized(usize),
}

/// Politica administrativa/tenant (autoridade acima do usuario).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminPolicy {
    pub allowed_qos_profiles: Vec<QosProfile>,
    pub max_parallelism_cap: u16,
    pub default_max_parallelism: u16,
    pub max_deadline_ms: u64,
    pub default_deadline_ms: u64,
    pub max_budget_microusd: u64,
    pub default_budget_microusd: u64,
    pub allow_node_qos_override: bool,
    /// Teto de tokens dos EXECUTORES (as tags nao especificam tokens).
    pub executor_max_tokens: u32,
    /// Teto de custo dos EXECUTORES (separado do orcamento da API do planner).
    pub executor_max_cost_microunits: u64,
    /// Autoriza o envio de ANEXOS (mesmo que apenas metadados) a terceiros —
    /// no caminho cloud-only o planejador e externo (M5). Default: NEGADO.
    pub allow_attachments_to_third_party: bool,

    // ---- Política de tokens (REQ-TOKEN-001) -----------------------------
    /// Revisão da política; muda quando a semântica dos limites muda.
    pub policy_revision: u32,
    /// Teto EXPLÍCITO de saída por nó. `None` preserva a derivação legada
    /// `(agregado − planner) / nós` (que produziu 526 com 1600/20/3 e assimetria
    /// com os braços Python). Quando `Some`, o compilador valida o teto contra
    /// o agregado e **rejeita** se não couber — nunca reduz em silêncio.
    pub max_output_tokens_per_node: Option<u32>,
    /// Teto de saída do PLANNER (separado dos nós — REQ-TOKEN-004).
    pub max_planner_output_tokens: Option<u32>,
    /// Teto AGREGADO de saída do workflow. `None` = usa `executor_max_tokens`.
    pub max_workflow_output_tokens: Option<u32>,
    /// Teto de tokens de ENTRADA por chamada.
    pub max_input_tokens_per_call: Option<u32>,
    /// Janela de contexto considerada (descoberta de capacidades).
    pub max_context_tokens: Option<u32>,
    /// Teto de tokens de RACIOCÍNIO, quando o provedor os separa.
    pub max_reasoning_tokens: Option<u32>,
    /// Teto de retries por nó.
    pub max_retries: Option<u32>,
    /// Teto de nós por workflow (além do limite duro do DAG).
    pub max_workflow_nodes: Option<u32>,
    /// Teto de custo por workflow, em micro-USD.
    pub max_workflow_cost_micro_usd: Option<u64>,
}

impl Default for AdminPolicy {
    fn default() -> Self {
        Self {
            allowed_qos_profiles: vec![
                QosProfile::Balanced,
                QosProfile::Critical,
                QosProfile::Stream,
                QosProfile::LowCost,
                QosProfile::Failover,
            ],
            max_parallelism_cap: MAX_PARALLELISM,
            default_max_parallelism: 2,
            max_deadline_ms: MAX_DEADLINE_MS,
            default_deadline_ms: 180_000,
            max_budget_microusd: MAX_BUDGET_MICROUSD,
            default_budget_microusd: 500_000,
            allow_node_qos_override: true,
            executor_max_tokens: 4_096,
            executor_max_cost_microunits: 1_000_000,
            allow_attachments_to_third_party: false,
            policy_revision: 2,
            max_output_tokens_per_node: None,
            max_planner_output_tokens: None,
            max_workflow_output_tokens: None,
            max_input_tokens_per_call: None,
            max_context_tokens: None,
            max_reasoning_tokens: None,
            max_retries: None,
            max_workflow_nodes: None,
            max_workflow_cost_micro_usd: None,
        }
    }
}

/// node_id ASCII estavel: [a-z][a-z0-9_]{0,47}.
pub fn is_valid_node_id(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() => {}
        _ => return false,
    }
    id.len() <= MAX_NODE_ID_LEN
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn step_cycle(steps: &[RequestedStep]) -> Option<String> {
    fn visit(
        id: &str,
        by_id: &std::collections::HashMap<&str, &RequestedStep>,
        state: &mut std::collections::HashMap<String, u8>,
    ) -> Option<String> {
        match state.get(id).copied() {
            Some(1) => return Some(id.to_string()),
            Some(2) => return None,
            _ => {}
        }
        state.insert(id.to_string(), 1);
        if let Some(step) = by_id.get(id) {
            for dep in &step.depends_on {
                if let Some(found) = visit(dep, by_id, state) {
                    return Some(found);
                }
            }
        }
        state.insert(id.to_string(), 2);
        None
    }

    let by_id: std::collections::HashMap<&str, &RequestedStep> =
        steps.iter().map(|s| (s.node_id.as_str(), s)).collect();
    let mut state = std::collections::HashMap::new();
    for step in steps {
        if let Some(found) = visit(&step.node_id, &by_id, &mut state) {
            return Some(found);
        }
    }
    None
}

/// Validacao estrutural do envelope (sem politica administrativa).
pub fn validate_request(req: &WorkflowRequest) -> Result<(), RequestError> {
    if req.schema_version != SCHEMA_VERSION {
        return Err(RequestError::SchemaVersion(req.schema_version.clone()));
    }
    if req.request_id.is_empty() || req.request_id.chars().count() > MAX_REQUEST_ID_CHARS {
        return Err(RequestError::InvalidRequestId);
    }
    let intent_len = req.intent.chars().count();
    if intent_len == 0 || intent_len > MAX_INTENT_CHARS {
        return Err(RequestError::IntentLength { len: intent_len });
    }

    let d = &req.directives;
    if d.max_parallelism == 0 || d.max_parallelism > MAX_PARALLELISM {
        return Err(RequestError::ParallelismOutOfRange(d.max_parallelism));
    }
    if d.deadline_ms < MIN_DEADLINE_MS || d.deadline_ms > MAX_DEADLINE_MS {
        return Err(RequestError::DeadlineOutOfRange(d.deadline_ms));
    }
    if d.budget_microusd > MAX_BUDGET_MICROUSD {
        return Err(RequestError::BudgetOutOfRange(d.budget_microusd));
    }

    if req.requested_steps.len() > MAX_STEPS {
        return Err(RequestError::TooManySteps(req.requested_steps.len()));
    }
    if req.attachments.len() > MAX_ATTACHMENTS {
        return Err(RequestError::TooManyAttachments(req.attachments.len()));
    }

    let mut seen = std::collections::HashSet::new();
    for step in &req.requested_steps {
        if !is_valid_node_id(&step.node_id) {
            return Err(RequestError::InvalidNodeId(step.node_id.clone()));
        }
        if !seen.insert(step.node_id.as_str()) {
            return Err(RequestError::DuplicateStep(step.node_id.clone()));
        }
        if step.qos_override.is_some() && d.mode != Mode::UserDag {
            return Err(RequestError::QosOverrideNotAllowed(step.node_id.clone()));
        }
    }
    for step in &req.requested_steps {
        for dep in &step.depends_on {
            if !seen.contains(dep.as_str()) {
                return Err(RequestError::UnknownStepDependency {
                    step: step.node_id.clone(),
                    dep: dep.clone(),
                });
            }
        }
    }
    if let Some(node) = step_cycle(&req.requested_steps) {
        return Err(RequestError::StepCycle(node));
    }
    if d.mode == Mode::UserDag && req.requested_steps.is_empty() {
        return Err(RequestError::UserDagWithoutSteps);
    }

    for att in &req.attachments {
        if !is_sha256_hex(&att.sha256) {
            return Err(RequestError::InvalidSha256(att.artifact_ref.clone()));
        }
        if att.artifact_ref.is_empty()
            || att.artifact_ref.chars().count() > 256
            || att.media_type.is_empty()
            || att.media_type.chars().count() > 128
        {
            return Err(RequestError::InvalidSha256(att.artifact_ref.clone()));
        }
    }
    Ok(())
}

/// QoS efetivo de um no: admin > override explicito > QoS do workflow.
pub fn effective_node_qos(
    policy: &AdminPolicy,
    req: &WorkflowRequest,
    step: &RequestedStep,
) -> Result<QosProfile, RequestError> {
    match step.qos_override {
        Some(profile) if policy.allow_node_qos_override && req.directives.mode == Mode::UserDag => {
            if !policy.allowed_qos_profiles.contains(&profile) {
                return Err(RequestError::QosOverrideNotAllowedByPolicy {
                    step: step.node_id.clone(),
                    profile,
                });
            }
            Ok(profile)
        }
        _ => Ok(req.directives.qos_profile),
    }
}

/// Constroi o envelope a partir das tags + politica (gate fail-closed).
///
/// A tag de QoS e OBRIGATORIA: ausencia recusa a execucao e pede escolha
/// explicita (nunca assume CRITICAL). privacy local_only bloqueia antes de
/// qualquer chamada de rede, porque o planejador do MVP e remoto.
pub fn build_request(
    parsed: &ParsedInput,
    policy: &AdminPolicy,
    request_id: String,
    requested_steps: Vec<RequestedStep>,
    attachments: Vec<Attachment>,
) -> Result<WorkflowRequest, RequestError> {
    let qos = parsed.tags.qos.ok_or(RequestError::QosMissing)?;
    if !policy.allowed_qos_profiles.contains(&qos) {
        return Err(RequestError::QosNotAllowed(qos));
    }

    let mode = parsed.tags.mode.unwrap_or(Mode::AutoDag);
    let max_parallelism = parsed
        .tags
        .max_parallel
        .unwrap_or(policy.default_max_parallelism);
    if max_parallelism == 0
        || max_parallelism > MAX_PARALLELISM
        || max_parallelism > policy.max_parallelism_cap
    {
        return Err(RequestError::ParallelismOutOfRange(max_parallelism));
    }

    let deadline_ms = parsed
        .tags
        .deadline_ms
        .unwrap_or(policy.default_deadline_ms);
    if !(MIN_DEADLINE_MS..=MAX_DEADLINE_MS).contains(&deadline_ms)
        || deadline_ms > policy.max_deadline_ms
    {
        return Err(RequestError::DeadlineOutOfRange(deadline_ms));
    }

    let budget_microusd = parsed
        .tags
        .budget_microusd
        .unwrap_or(policy.default_budget_microusd);
    if budget_microusd > MAX_BUDGET_MICROUSD || budget_microusd > policy.max_budget_microusd {
        return Err(RequestError::BudgetOutOfRange(budget_microusd));
    }

    let privacy = parsed.tags.privacy.unwrap_or(Privacy::RemoteAllowed);
    if privacy == Privacy::LocalOnly {
        return Err(RequestError::PrivacyBlocksRemotePlanner);
    }

    let req = WorkflowRequest {
        schema_version: SCHEMA_VERSION.to_string(),
        request_id,
        intent: parsed.body.clone(),
        directives: Directives {
            qos_profile: qos,
            mode,
            max_parallelism,
            deadline_ms,
            budget_microusd,
            output_format: parsed.tags.output.unwrap_or(OutputFormat::Markdown),
            approval: parsed.tags.approval.unwrap_or(Approval::External),
            privacy,
        },
        requested_steps,
        attachments,
    };
    validate_request(&req)?;
    // M5: anexos vao para um planejador EXTERNO; sem autorizacao explicita
    // da politica, o pedido e recusado antes de qualquer chamada de rede.
    if !policy.allow_attachments_to_third_party && !req.attachments.is_empty() {
        return Err(RequestError::AttachmentsNotAuthorized(
            req.attachments.len(),
        ));
    }
    for step in &req.requested_steps {
        effective_node_qos(policy, &req, step)?;
    }
    Ok(req)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tags::parse;

    fn policy() -> AdminPolicy {
        AdminPolicy::default()
    }

    fn steps_user_dag() -> Vec<RequestedStep> {
        vec![
            RequestedStep {
                node_id: "gather".into(),
                goal: "Ler arquivos autorizados".into(),
                depends_on: vec![],
                qos_override: Some(QosProfile::Balanced),
                output_type: OutputType::Json,
            },
            RequestedStep {
                node_id: "audit".into(),
                goal: "Auditar vulnerabilidades".into(),
                depends_on: vec!["gather".into()],
                qos_override: Some(QosProfile::Critical),
                output_type: OutputType::Json,
            },
            RequestedStep {
                node_id: "report".into(),
                goal: "Gerar relatorio final".into(),
                depends_on: vec!["audit".into()],
                qos_override: None,
                output_type: OutputType::Text,
            },
        ]
    }

    #[test]
    fn builds_request_from_tags_with_defaults() {
        let parsed = parse("---\n#qos:critical\n---\nAudite o projeto.\n").unwrap();
        let req = build_request(&parsed, &policy(), "req-1".into(), vec![], vec![]).unwrap();
        assert_eq!(req.schema_version, SCHEMA_VERSION);
        assert_eq!(req.intent, "Audite o projeto.\n");
        assert_eq!(req.directives.qos_profile, QosProfile::Critical);
        assert_eq!(req.directives.mode, Mode::AutoDag);
        assert_eq!(req.directives.max_parallelism, 2);
        assert_eq!(req.directives.deadline_ms, 180_000);
        assert_eq!(req.directives.output_format, OutputFormat::Markdown);
        assert_eq!(req.directives.approval, Approval::External);
        assert_eq!(req.directives.privacy, Privacy::RemoteAllowed);
    }

    #[test]
    fn missing_qos_refuses_execution() {
        let parsed = parse("sem tags\n").unwrap();
        let err = build_request(&parsed, &policy(), "req-1".into(), vec![], vec![]).unwrap_err();
        assert_eq!(err, RequestError::QosMissing);
    }

    #[test]
    fn local_only_blocks_the_remote_planner() {
        let parsed = parse("---\n#qos:critical\n#privacy:local_only\n---\ntexto\n").unwrap();
        let err = build_request(&parsed, &policy(), "req-1".into(), vec![], vec![]).unwrap_err();
        assert_eq!(err, RequestError::PrivacyBlocksRemotePlanner);
    }

    #[test]
    fn admin_caps_are_enforced() {
        let mut p = policy();
        p.max_parallelism_cap = 2;
        p.max_deadline_ms = 60_000;
        p.max_budget_microusd = 100_000;
        let parsed = parse("---\n#qos:critical\n#max-parallel:4\n---\ntexto\n").unwrap();
        assert_eq!(
            build_request(&parsed, &p, "r".into(), vec![], vec![]).unwrap_err(),
            RequestError::ParallelismOutOfRange(4)
        );
        let parsed = parse("---\n#qos:critical\n#deadline:10m\n---\ntexto\n").unwrap();
        assert_eq!(
            build_request(&parsed, &p, "r".into(), vec![], vec![]).unwrap_err(),
            RequestError::DeadlineOutOfRange(600_000)
        );
        let parsed =
            parse("---\n#qos:critical\n#deadline:30s\n#budget-usd:1.00\n---\ntexto\n").unwrap();
        assert_eq!(
            build_request(&parsed, &p, "r".into(), vec![], vec![]).unwrap_err(),
            RequestError::BudgetOutOfRange(1_000_000)
        );
    }

    #[test]
    fn qos_profile_not_released_by_admin_is_rejected() {
        let mut p = policy();
        p.allowed_qos_profiles = vec![QosProfile::Balanced];
        let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
        assert_eq!(
            build_request(&parsed, &p, "r".into(), vec![], vec![]).unwrap_err(),
            RequestError::QosNotAllowed(QosProfile::Critical)
        );
    }

    #[test]
    fn user_dag_accepts_steps_and_node_overrides() {
        let parsed = parse("---\n#qos:critical\n#mode:user_dag\n---\ntexto\n").unwrap();
        let req =
            build_request(&parsed, &policy(), "req-1".into(), steps_user_dag(), vec![]).unwrap();
        assert_eq!(req.requested_steps.len(), 3);
        assert_eq!(
            effective_node_qos(&policy(), &req, &req.requested_steps[0]).unwrap(),
            QosProfile::Balanced
        );
        assert_eq!(
            effective_node_qos(&policy(), &req, &req.requested_steps[2]).unwrap(),
            QosProfile::Critical,
            "sem override herda o QoS do workflow"
        );
    }

    #[test]
    fn user_dag_without_steps_is_rejected() {
        let parsed = parse("---\n#qos:critical\n#mode:user_dag\n---\ntexto\n").unwrap();
        assert_eq!(
            build_request(&parsed, &policy(), "r".into(), vec![], vec![]).unwrap_err(),
            RequestError::UserDagWithoutSteps
        );
    }

    #[test]
    fn node_override_outside_user_dag_is_rejected() {
        let parsed = parse("---\n#qos:critical\n---\ntexto\n").unwrap();
        let err =
            build_request(&parsed, &policy(), "r".into(), steps_user_dag(), vec![]).unwrap_err();
        assert_eq!(err, RequestError::QosOverrideNotAllowed("gather".into()));
    }

    #[test]
    fn admin_can_forbid_node_overrides() {
        let mut p = policy();
        p.allow_node_qos_override = false;
        let parsed = parse("---\n#qos:critical\n#mode:user_dag\n---\ntexto\n").unwrap();
        let req = build_request(&parsed, &p, "r".into(), steps_user_dag(), vec![]).unwrap();
        assert_eq!(
            effective_node_qos(&p, &req, &req.requested_steps[0]).unwrap(),
            QosProfile::Critical,
            "sem permissao, o override e ignorado e vale o workflow"
        );
    }

    #[test]
    fn step_graph_is_validated() {
        let mut steps = steps_user_dag();
        steps[1].depends_on = vec!["fantasma".into()];
        let parsed = parse("---\n#qos:critical\n#mode:user_dag\n---\ntexto\n").unwrap();
        assert_eq!(
            build_request(&parsed, &policy(), "r".into(), steps, vec![]).unwrap_err(),
            RequestError::UnknownStepDependency {
                step: "audit".into(),
                dep: "fantasma".into()
            }
        );

        let mut steps = steps_user_dag();
        steps[0].depends_on = vec!["report".into()];
        let parsed = parse("---\n#qos:critical\n#mode:user_dag\n---\ntexto\n").unwrap();
        assert!(matches!(
            build_request(&parsed, &policy(), "r".into(), steps, vec![]).unwrap_err(),
            RequestError::StepCycle(_)
        ));
    }

    #[test]
    fn node_id_pattern_is_enforced() {
        assert!(is_valid_node_id("audit"));
        assert!(is_valid_node_id("a1_b"));
        assert!(!is_valid_node_id("Audit"));
        assert!(!is_valid_node_id("1audit"));
        assert!(!is_valid_node_id("audit-1"));
        assert!(!is_valid_node_id(""));
        assert!(!is_valid_node_id(&"a".repeat(49)));
    }

    #[test]
    fn unknown_field_is_rejected_by_serde() {
        let json = r#"{"schema_version":"workflow-request.v1","request_id":"r","intent":"i",
            "directives":{"qos_profile":"critical","mode":"auto_dag","max_parallelism":2,
            "deadline_ms":1000,"budget_microusd":0,"output_format":"markdown",
            "approval":"external","privacy":"remote_allowed"},
            "requested_steps":[],"attachments":[],"extra":1}"#;
        assert!(serde_json::from_str::<WorkflowRequest>(json).is_err());
    }

    #[test]
    fn missing_required_field_is_rejected_by_serde() {
        let json = r#"{"schema_version":"workflow-request.v1","request_id":"r","intent":"i",
            "directives":{"qos_profile":"critical","mode":"auto_dag","max_parallelism":2,
            "deadline_ms":1000,"budget_microusd":0,"output_format":"markdown",
            "approval":"external"},
            "requested_steps":[],"attachments":[]}"#;
        assert!(serde_json::from_str::<WorkflowRequest>(json).is_err());
    }
}
