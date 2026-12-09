//! Mapeamento Q12 → `RoutingDecision` e decisões de erro (ADR-001).
//!
//! Sem alterar a IDL: urgency vira a distribuição de prioridade (como em
//! `decide.py:193`), planning vira probabilidade 0/1, capabilities viram a
//! distribuição discreta sobre o catálogo fechado v1. Complexity não tem
//! campo no wire — vive no audit e no `evidence_digest`.

use dds_contract::workflow::dds_llm_workflow_v1::{
    CapabilityProbability, ProfileProbability, RoutingDecision, WorkflowIntent,
};
use sha2::{Digest, Sha256};

use crate::contract::{Q12Decision, CAPABILITIES, QOS_PROFILES};
use crate::policy::{hex, python_json_dumps};
use serde_json::json;

/// Ordinais `ReasonCode` da IDL (ordem congelada, WorkflowPlanning.idl:76-92).
pub mod reason {
    pub const NONE: i32 = 0;
    pub const INVALID_INPUT: i32 = 1;
    pub const MODEL_UNAVAILABLE: i32 = 2;
    pub const TIMEOUT: i32 = 3;
    pub const SCHEMA_MISMATCH: i32 = 4;
    pub const POLICY_DENIED: i32 = 5;
    pub const EXPIRED: i32 = 7;
    pub const OVERLOADED: i32 = 9;
    pub const OUTPUT_INVALID: i32 = 12;
}

/// Conversão de string para o tipo do wire (mock: String; gerado DDS:
/// DdsString com bound — truncamento nunca silencioso em campos curtos do
/// router, todos <= 64 por construção).
#[cfg(not(feature = "dds"))]
fn ws(s: String) -> String {
    s
}

/// Conversão de string para o tipo do wire (gerado DDS).
#[cfg(feature = "dds")]
fn ws(s: String) -> cyclonedds::DdsString {
    s.try_into()
        .unwrap_or_else(|_| cyclonedds::DdsString::default())
}

/// Sequência limitada do wire (mock: Vec; gerado: DdsBoundedSequence).
#[cfg(not(feature = "dds"))]
fn bounded<T, const N: usize>(v: Vec<T>) -> Vec<T> {
    v
}

/// Sequência limitada do wire (gerado DDS).
#[cfg(feature = "dds")]
fn bounded<T, const N: usize>(v: Vec<T>) -> cyclonedds::DdsBoundedSequence<T, N> {
    cyclonedds::DdsBoundedSequence::from_vec(v).unwrap_or_else(|_| {
        cyclonedds::DdsBoundedSequence::from_vec(Vec::new()).expect("sequência vazia cabe")
    })
}

/// Produtor publicado em toda decisão deste router.
pub const PRODUCER_ID: &str = "decision-router-rust";
/// TTL máximo da decisão (limitado pelo deadline da intenção).
pub const DEFAULT_TTL_NS: u64 = 120_000_000_000;

fn decision_id_for(request_id: &str) -> String {
    let direct = format!("dec-{request_id}");
    if direct.len() <= 64 {
        return direct;
    }
    let h = hex(Sha256::digest(request_id.as_bytes()));
    format!("dec-{}", &h[..60])
}

/// `calibration_revision` determinística da configuração (ADR-003).
pub fn calibration_revision_for(policy_sha: &str, questions_digest: &str) -> String {
    format!(
        "frontier:v7:q2:{}:{}",
        &policy_sha[..16.min(policy_sha.len())],
        &questions_digest[..16.min(questions_digest.len())]
    )
}

/// Decisão OK a partir do Q12 validado (ADR-001).
#[allow(clippy::too_many_arguments)]
pub fn ok_decision(
    intent: &WorkflowIntent,
    q12: &Q12Decision,
    model_id: &str,
    calibration_revision: &str,
    now_ns: u64,
) -> RoutingDecision {
    let qos_idx = q12.qos_index().expect("q12 validado");
    let mut qos_probabilities = Vec::with_capacity(5);
    for (i, _) in QOS_PROFILES.iter().enumerate() {
        qos_probabilities.push(ProfileProbability {
            profile: i as i32,
            probability: if i == qos_idx { 1.0 } else { 0.0 },
        });
    }
    let caps = q12.capabilities();
    let capability_probabilities: Vec<CapabilityProbability> = CAPABILITIES
        .iter()
        .zip(caps.iter())
        .map(|(label, on)| CapabilityProbability {
            capability_id: ws((*label).to_string()),
            probability: if *on { 1.0 } else { 0.0 },
            answer_confidence: 1.0,
        })
        .collect();
    let mut priority_probabilities = vec![0.0, 0.0, 0.0];
    priority_probabilities[q12.urgency as usize] = 1.0;
    let evidence_digest = hex(Sha256::digest(
        python_json_dumps(&json!({
            "complexity": q12.complexity,
            "urgency": q12.urgency,
            "needs_planning": q12.needs_planning,
            "qos_profile": q12.qos_profile,
        }))
        .as_bytes(),
    ));
    let mut d = RoutingDecision {
        request_id: ws(intent.request_id.to_string()),
        decision_id: ws(decision_id_for(&intent.request_id.to_string())),
        workflow_id: ws(intent.workflow_id.to_string()),
        schema_version: 1,
        intent_revision: intent.intent_revision,
        producer_id: ws(PRODUCER_ID.to_string()),
        model_id: ws(model_id.to_string()),
        checkpoint_revision: ws(intent.checkpoint_revision.to_string()),
        questions_revision: intent.questions_revision,
        policy_revision: intent.policy_revision,
        capability_catalog_revision: intent.capability_catalog_revision,
        qos_profile: qos_idx as i32,
        qos_probabilities: bounded::<_, 5>(qos_probabilities),
        capability_probabilities: bounded::<_, 16>(capability_probabilities),
        requires_planning_probability: if q12.needs_planning { 1.0 } else { 0.0 },
        priority_score: q12.urgency as f64,
        priority_probabilities: bounded::<_, 3>(priority_probabilities),
        confidence: 1.0,
        answer_confidence: 1.0,
        calibration_revision: ws(calibration_revision.to_string()),
        created_at_ns: now_ns,
        valid_until_ns: (now_ns.saturating_add(DEFAULT_TTL_NS)).min(intent.deadline_ns),
        decision_status: 0,
        reason_code: reason::NONE,
        evidence_digest: ws(evidence_digest),
        payload_hash: ws(String::new()),
    };
    d.payload_hash = ws(crate::digest::routing_decision_payload_hash(&d)
        .expect("decisão construída só contém f64 finitos"));
    d
}

/// Decisão de erro bem formada: `DS_ERROR` + reason != NONE, previsões vazias
/// (o validador devolve `Verdict::Error`, nunca aceita como previsão).
pub fn error_decision(
    intent: &WorkflowIntent,
    reason_code: i32,
    model_id: &str,
    now_ns: u64,
) -> RoutingDecision {
    let mut d = RoutingDecision {
        request_id: ws(intent.request_id.to_string()),
        decision_id: ws(decision_id_for(&intent.request_id.to_string())),
        workflow_id: ws(intent.workflow_id.to_string()),
        schema_version: 1,
        intent_revision: intent.intent_revision,
        producer_id: ws(PRODUCER_ID.to_string()),
        model_id: ws(model_id.to_string()),
        checkpoint_revision: ws(intent.checkpoint_revision.to_string()),
        questions_revision: intent.questions_revision,
        policy_revision: intent.policy_revision,
        capability_catalog_revision: intent.capability_catalog_revision,
        qos_profile: 0,
        qos_probabilities: bounded::<_, 5>(Vec::new()),
        capability_probabilities: bounded::<_, 16>(Vec::new()),
        requires_planning_probability: 0.0,
        priority_score: 0.0,
        priority_probabilities: bounded::<_, 3>(Vec::new()),
        confidence: 0.0,
        answer_confidence: 0.0,
        calibration_revision: ws(String::new()),
        created_at_ns: now_ns,
        valid_until_ns: (now_ns.saturating_add(DEFAULT_TTL_NS)).min(intent.deadline_ns),
        decision_status: 1,
        reason_code,
        evidence_digest: ws(String::new()),
        payload_hash: ws(String::new()),
    };
    d.payload_hash = ws(crate::digest::routing_decision_payload_hash(&d)
        .expect("decisão de erro só contém f64 finitos"));
    d
}

/// Fixture de intenção para testes da crate (policy 7 / questions 2 / catalog 1).
#[cfg(test)]
pub(crate) fn test_intent() -> WorkflowIntent {
    WorkflowIntent {
        request_id: ws("req-1".into()),
        workflow_id: ws("wf-1".into()),
        client_id: ws("cli".into()),
        schema_version: 1,
        intent_revision: 1,
        command: 0,
        expected_plan_revision: 0,
        prompt: ws("audit rust and write tests".into()),
        created_at_ns: 1_000,
        deadline_ns: 1_000_000_000_000,
        security_context_ref: ws("ctx".into()),
        policy_revision: 7,
        questions_revision: 2,
        capability_catalog_revision: 1,
        checkpoint_revision: ws("ab".repeat(32)),
        max_tokens: 100,
        max_cost_microunits: 0,
        budget_unit: ws("MICRO_USD".into()),
        fallback_template_id: ws(String::new()),
        payload_hash: ws("cd".repeat(32)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::Q12Decision;

    fn intent() -> WorkflowIntent {
        test_intent()
    }

    fn q12() -> Q12Decision {
        Q12Decision {
            qos_profile: "QI_CRITICAL".into(),
            needs_planning: true,
            complexity: 2,
            urgency: 2,
            cap__rust_refactor: true,
            cap__python_refactor: false,
            cap__unit_testing: true,
            cap__security_audit: false,
            cap__code_review: false,
            cap__research: false,
            cap__summarization: false,
            cap__translation: false,
        }
    }

    #[test]
    fn ok_decision_is_accepted_by_real_validator() {
        let i = intent();
        let d = ok_decision(&i, &q12(), "gpt-6-luna", "", 5_000);
        let v = workflow_engine::decision::validate(
            &d,
            &i,
            &workflow_engine::decision::DecisionPolicy::default(),
            Some(5_000),
        );
        match v {
            workflow_engine::decision::Verdict::Accept {
                required_capabilities,
                qos_profile,
                priority,
                shadow_only,
                ..
            } => {
                assert_eq!(qos_profile, 1);
                assert_eq!(priority, 10);
                assert!(shadow_only, "sem pin deve ser shadow");
                assert_eq!(
                    required_capabilities,
                    vec!["rust_refactor".to_string(), "unit_testing".to_string()]
                );
            }
            other => panic!("esperava Accept, veio {other:?}"),
        }
    }

    #[test]
    fn ok_decision_active_when_calibration_matches_pin() {
        let i = intent();
        let rev = calibration_revision_for(&"a".repeat(64), &"b".repeat(64));
        let d = ok_decision(&i, &q12(), "gpt-6-luna", &rev, 5_000);
        let policy = workflow_engine::decision::DecisionPolicy {
            calibration_pin: Some(rev),
            ..workflow_engine::decision::DecisionPolicy::default()
        };
        let v = workflow_engine::decision::validate(&d, &i, &policy, Some(5_000));
        assert!(matches!(
            v,
            workflow_engine::decision::Verdict::Accept {
                shadow_only: false,
                ..
            }
        ));
    }

    #[test]
    fn error_decision_yields_verdict_error() {
        let i = intent();
        let d = error_decision(&i, reason::TIMEOUT, "gpt-6-luna", 5_000);
        let v = workflow_engine::decision::validate(
            &d,
            &i,
            &workflow_engine::decision::DecisionPolicy::default(),
            Some(5_000),
        );
        assert_eq!(
            v,
            workflow_engine::decision::Verdict::Error {
                reason_code: reason::TIMEOUT
            }
        );
    }

    #[test]
    fn calibration_revision_format_is_bounded() {
        let r = calibration_revision_for(&"a".repeat(64), &"b".repeat(64));
        assert!(r.len() <= 64);
        assert!(r.starts_with("frontier:v7:q2:"));
    }
}
