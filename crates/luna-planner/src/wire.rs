//! Projecoes para o contrato DDS (F2).
//!
//! - WorkflowIntent v1 (intencao submetida ao engine);
//! - RoutingDecision v1 DETERMINISTICA derivada da tag de QoS (ADR-01:
//!   nenhum modelo escolhe QoS);
//! - Workflow.Request v2 (envelope canonico na malha).
//!
//! As conversoes de string/sequencia seguem o padrao da casa (ws/bounded)
//! para compilar com e sem a feature dds.

use crate::digest;
use crate::request::{AdminPolicy, WorkflowRequest};
use crate::tags::QosProfile;
use dds_contract::workflow::dds_llm_workflow_v1::{
    ProfileProbability, RoutingDecision, WorkflowIntent,
};
use dds_contract::workflow_v2::dds_llm_workflow_v2 as v2wire;
use sha2::{Digest, Sha256};

/// Produtor da decisao deterministica (nao e um modelo).
pub const PRODUCER_ID: &str = "rust-policy-gate";
/// model_id da decisao deterministica (sem credenciais).
pub const MODEL_ID: &str = "policy:user-tag:v1";
/// Revisao da politica do caminho de fronteira (distinta da POLICY_V7/Q12).
pub const FRONTIER_POLICY_REVISION: u32 = 1;
/// Q12 nao se aplica a este caminho: 0 = nao aplicavel.
pub const FRONTIER_QUESTIONS_REVISION: u32 = 0;
/// Catalogo de capacidades do planejador (ADR-03).
pub const FRONTIER_CATALOG_REVISION: u32 = 2;
/// calibration_revision deterministica: o operador inicia o wf-run com
/// --calibration-pin identico para sair de shadow (interlock fail-closed).
pub const CALIBRATION_REVISION: &str = "frontier:dag:qos-tag:v1";
/// TTL maximo da decisao (limitado pelo deadline da intencao).
pub const DEFAULT_TTL_NS: u64 = 120_000_000_000;
/// Unidade de orcamento dos executores.
pub const BUDGET_UNIT: &str = "MICRO_USD";

#[cfg(not(feature = "dds"))]
pub(crate) fn ws(s: String) -> String {
    s
}

#[cfg(feature = "dds")]
pub(crate) fn ws(s: String) -> cyclonedds::DdsString {
    s.try_into()
        .unwrap_or_else(|_| cyclonedds::DdsString::default())
}

#[cfg(not(feature = "dds"))]
pub(crate) fn bounded<T, const N: usize>(v: Vec<T>) -> Vec<T> {
    v
}

#[cfg(feature = "dds")]
pub(crate) fn bounded<T, const N: usize>(v: Vec<T>) -> cyclonedds::DdsBoundedSequence<T, N> {
    cyclonedds::DdsBoundedSequence::from_vec(v).unwrap_or_else(|_| {
        cyclonedds::DdsBoundedSequence::from_vec(Vec::new()).expect("sequencia vazia cabe")
    })
}

/// Politica de admissao do caminho de fronteira.
///
/// O engine precisa de catalog_revision = 2 (ADR-03): o validador rejeita
/// com RevisionPin qualquer decisao cujo catalogo nao case com o da intencao,
/// e o default do engine e 1 (caminho Q12). Sem pin de calibracao a decisao
/// fica em shadow e NADA e materializado (interlock fail-closed).
pub fn frontier_decision_policy(active: bool) -> workflow_engine::decision::DecisionPolicy {
    workflow_engine::decision::DecisionPolicy {
        catalog_revision: FRONTIER_CATALOG_REVISION,
        calibration_pin: if active {
            Some(CALIBRATION_REVISION.to_string())
        } else {
            None
        },
        ..workflow_engine::decision::DecisionPolicy::default()
    }
}

/// workflow_id derivado do request_id (servico, nao texto livre).
pub fn workflow_id_for(request_id: &str) -> String {
    let h = digest::hex(Sha256::digest(request_id.as_bytes()));
    format!("wf-{}", &h[..40])
}

fn decision_id_for(request_id: &str) -> String {
    let direct = format!("dec-{request_id}");
    if direct.len() <= 64 {
        return direct;
    }
    let h = digest::hex(Sha256::digest(request_id.as_bytes()));
    format!("dec-{}", &h[..60])
}

/// Projeta a intencao v1 a partir do envelope canonico.
pub fn to_intent(req: &WorkflowRequest, policy: &AdminPolicy, now_ns: u64) -> WorkflowIntent {
    let deadline_ns = now_ns.saturating_add(req.directives.deadline_ms.saturating_mul(1_000_000));
    let mut intent = WorkflowIntent {
        request_id: ws(req.request_id.clone()),
        workflow_id: ws(workflow_id_for(&req.request_id)),
        client_id: ws("frontier-gateway".to_string()),
        schema_version: 1,
        intent_revision: 1,
        command: 0,
        expected_plan_revision: 0,
        prompt: ws(req.intent.clone()),
        created_at_ns: now_ns,
        deadline_ns,
        security_context_ref: ws(String::new()),
        policy_revision: FRONTIER_POLICY_REVISION,
        questions_revision: FRONTIER_QUESTIONS_REVISION,
        capability_catalog_revision: FRONTIER_CATALOG_REVISION,
        checkpoint_revision: ws(String::new()),
        max_tokens: policy.executor_max_tokens,
        max_cost_microunits: policy.executor_max_cost_microunits,
        budget_unit: ws(BUDGET_UNIT.to_string()),
        // Sem fallback: indisponibilidade do planner e erro tipado (fail-closed).
        fallback_template_id: ws(String::new()),
        payload_hash: ws(String::new()),
    };
    let h = digest::workflow_intent_payload_hash(&intent);
    intent.payload_hash = ws(h);
    intent
}

/// Decisao DETERMINISTICA derivada da tag de QoS (ADR-01).
///
/// one-hot no perfil escolhido; sem capabilities exigidas na admissao (as
/// capabilities passam a ser por no, no plano); requires_planning = 1.0
/// (este caminho sempre planeja); prioridade NORMAL (o mapper forca 10 em
/// CRITICAL); confidence 1.0 e CODIFICACAO DISCRETA, nao probabilidade
/// calibrada.
pub fn tag_decision(intent: &WorkflowIntent, qos: QosProfile, now_ns: u64) -> RoutingDecision {
    let idx = qos.ordinal() as usize;
    let mut qos_probabilities = Vec::with_capacity(5);
    for i in 0..5usize {
        qos_probabilities.push(ProfileProbability {
            profile: i as i32,
            probability: if i == idx { 1.0 } else { 0.0 },
        });
    }
    let evidence = digest::hex(Sha256::digest(
        format!("{}|{}|{now_ns}", qos.as_str(), intent.request_id).as_bytes(),
    ));
    let mut d = RoutingDecision {
        request_id: ws(intent.request_id.to_string()),
        decision_id: ws(decision_id_for(&intent.request_id.to_string())),
        workflow_id: ws(intent.workflow_id.to_string()),
        schema_version: 1,
        intent_revision: intent.intent_revision,
        producer_id: ws(PRODUCER_ID.to_string()),
        model_id: ws(MODEL_ID.to_string()),
        checkpoint_revision: ws(intent.checkpoint_revision.to_string()),
        questions_revision: intent.questions_revision,
        policy_revision: intent.policy_revision,
        capability_catalog_revision: intent.capability_catalog_revision,
        qos_profile: qos.ordinal(),
        qos_probabilities: bounded::<_, 5>(qos_probabilities),
        capability_probabilities: bounded::<_, 16>(Vec::new()),
        requires_planning_probability: 1.0,
        priority_score: 1.0,
        priority_probabilities: bounded::<_, 3>(vec![0.0, 1.0, 0.0]),
        confidence: 1.0,
        answer_confidence: 1.0,
        calibration_revision: ws(CALIBRATION_REVISION.to_string()),
        created_at_ns: now_ns,
        valid_until_ns: now_ns
            .saturating_add(DEFAULT_TTL_NS)
            .min(intent.deadline_ns),
        decision_status: 0,
        reason_code: 0,
        evidence_digest: ws(evidence),
        payload_hash: ws(String::new()),
    };
    let h = digest::routing_decision_payload_hash(&d)
        .expect("decisao deterministica so contem f64 finitos");
    d.payload_hash = ws(h);
    d
}

/// Projeta o envelope canonico no topico Workflow.Request v2.
pub fn to_v2_request(req: &WorkflowRequest, now_ns: u64) -> v2wire::WorkflowRequest {
    let steps: Vec<v2wire::RequestedStep> = req
        .requested_steps
        .iter()
        .map(|s| v2wire::RequestedStep {
            node_id: ws(s.node_id.clone()),
            goal: ws(s.goal.clone()),
            depends_on: bounded::<_, 32>(s.depends_on.iter().map(|d| ws(d.clone())).collect()),
            qos_override: s.qos_override.map(|q| q.ordinal()).unwrap_or(-1),
            output_type: s.output_type.ordinal(),
        })
        .collect();
    let attachments: Vec<v2wire::Attachment> = req
        .attachments
        .iter()
        .map(|a| v2wire::Attachment {
            artifact_ref: ws(a.artifact_ref.clone()),
            sha256: ws(a.sha256.clone()),
            media_type: ws(a.media_type.clone()),
        })
        .collect();
    let d = &req.directives;
    let mut out = v2wire::WorkflowRequest {
        request_id: ws(req.request_id.clone()),
        workflow_id: ws(workflow_id_for(&req.request_id)),
        client_id: ws("frontier-gateway".to_string()),
        schema_version: 1,
        intent: ws(req.intent.clone()),
        qos_profile: d.qos_profile.ordinal(),
        mode: d.mode.ordinal(),
        max_parallelism: d.max_parallelism,
        deadline_ms: d.deadline_ms as u32,
        budget_microusd: d.budget_microusd,
        output_format: d.output_format.ordinal(),
        approval: d.approval.ordinal(),
        privacy: d.privacy.ordinal(),
        requested_steps: bounded::<_, 32>(steps),
        attachments: bounded::<_, 16>(attachments),
        policy_revision: FRONTIER_POLICY_REVISION,
        capability_catalog_revision: FRONTIER_CATALOG_REVISION,
        created_at_ns: now_ns,
        payload_hash: ws(String::new()),
    };
    let h = digest::v2_request_payload_hash(&out);
    out.payload_hash = ws(h);
    out
}

#[cfg(all(test, not(feature = "dds")))]
mod tests {
    use super::*;
    use crate::request::{build_request, RequestedStep};
    use crate::tags::{parse, OutputType};
    use workflow_engine::decision::{validate, Verdict};

    fn request(qos: &str) -> WorkflowRequest {
        let parsed = parse(&format!("---\n#qos:{qos}\n---\nAudite o projeto.\n")).unwrap();
        build_request(
            &parsed,
            &AdminPolicy::default(),
            "req-0001".into(),
            vec![],
            vec![],
        )
        .unwrap()
    }

    #[test]
    fn deterministic_decision_is_accepted_in_shadow_without_pin() {
        let req = request("critical");
        let intent = to_intent(&req, &AdminPolicy::default(), 1_000);
        let d = tag_decision(&intent, req.directives.qos_profile, 1_000);
        let v = validate(&d, &intent, &frontier_decision_policy(false), Some(1_000));
        match v {
            Verdict::Accept {
                qos_profile,
                priority,
                shadow_only,
                required_capabilities,
                ..
            } => {
                assert_eq!(qos_profile, 1, "perfil critico");
                assert_eq!(priority, 5, "NORMAL por construcao");
                assert!(shadow_only, "sem pin de calibracao nada e materializado");
                assert!(
                    required_capabilities.is_empty(),
                    "admissao nao exige capability neste caminho"
                );
            }
            other => panic!("esperava Accept, veio {other:?}"),
        }
    }

    #[test]
    fn deterministic_decision_goes_active_when_pin_matches() {
        let req = request("critical");
        let intent = to_intent(&req, &AdminPolicy::default(), 1_000);
        let d = tag_decision(&intent, req.directives.qos_profile, 1_000);
        let policy = frontier_decision_policy(true);
        let v = validate(&d, &intent, &policy, Some(1_000));
        assert!(matches!(
            v,
            Verdict::Accept {
                shadow_only: false,
                ..
            }
        ));
    }

    #[test]
    fn every_profile_maps_to_its_ordinal() {
        for (name, ordinal) in [
            ("balanced", 0),
            ("critical", 1),
            ("stream", 2),
            ("low_cost", 3),
            ("failover", 4),
        ] {
            let req = request(name);
            let intent = to_intent(&req, &AdminPolicy::default(), 1_000);
            let d = tag_decision(&intent, req.directives.qos_profile, 1_000);
            assert_eq!(d.qos_profile, ordinal, "perfil {name}");
            let v = validate(&d, &intent, &frontier_decision_policy(false), Some(1_000));
            assert!(matches!(v, Verdict::Accept { .. }), "perfil {name}");
        }
    }

    #[test]
    fn decision_is_not_derived_from_a_model() {
        let req = request("critical");
        let intent = to_intent(&req, &AdminPolicy::default(), 1_000);
        let d = tag_decision(&intent, req.directives.qos_profile, 1_000);
        assert_eq!(d.producer_id, PRODUCER_ID);
        assert_eq!(d.model_id, MODEL_ID);
        assert_eq!(d.requires_planning_probability, 1.0);
        assert!(d.capability_probabilities.is_empty());
        assert_eq!(d.qos_probabilities.len(), 5);
    }

    #[test]
    fn intent_carries_frontier_revisions_and_no_fallback() {
        let req = request("critical");
        let intent = to_intent(&req, &AdminPolicy::default(), 1_000);
        assert_eq!(intent.policy_revision, FRONTIER_POLICY_REVISION);
        assert_eq!(intent.questions_revision, FRONTIER_QUESTIONS_REVISION);
        assert_eq!(
            intent.capability_catalog_revision,
            FRONTIER_CATALOG_REVISION
        );
        assert!(intent.fallback_template_id.is_empty());
        assert!(!intent.payload_hash.is_empty());
        assert_eq!(intent.deadline_ns, 1_000 + 180_000 * 1_000_000);
    }

    #[test]
    fn v2_projection_matches_the_request() {
        let parsed = parse("---\n#qos:critical\n#mode:user_dag\n---\ntexto\n").unwrap();
        let req = build_request(
            &parsed,
            &AdminPolicy::default(),
            "req-0001".into(),
            vec![RequestedStep {
                node_id: "gather".into(),
                goal: "ler".into(),
                depends_on: vec![],
                qos_override: Some(QosProfile::Balanced),
                output_type: OutputType::Json,
            }],
            vec![],
        )
        .unwrap();
        let wire = to_v2_request(&req, 7);
        assert_eq!(wire.request_id, "req-0001");
        assert_eq!(wire.qos_profile, 1);
        assert_eq!(wire.mode, 2);
        assert_eq!(wire.requested_steps.len(), 1);
        assert_eq!(wire.requested_steps[0].qos_override, 0);
        assert!(!wire.payload_hash.is_empty());
    }
}
