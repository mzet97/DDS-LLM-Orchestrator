//! Port Rust do digest documental do contrato (ADR-004).
//!
//! Preimage: campos da `RoutingDecision` na ordem declarada da IDL,
//! excluindo `payload_hash`. string = u32 BE len + UTF-8; inteiros BE na
//! largura IDL; enum = ordinal u32; f64 = IEEE-754 BE (−0 normalizado,
//! NaN/inf rejeitados); seq = u32 count + elementos.

use dds_contract::workflow::dds_llm_workflow_v1::RoutingDecision;
use sha2::{Digest, Sha256};

use crate::policy::hex;

fn s(out: &mut Vec<u8>, v: &str) {
    out.extend_from_slice(&(v.len() as u32).to_be_bytes());
    out.extend_from_slice(v.as_bytes());
}
fn u16v(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_be_bytes());
}
fn u32v(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}
fn u64v(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_be_bytes());
}
fn enumv(out: &mut Vec<u8>, ordinal: i32) {
    out.extend_from_slice(&(ordinal as u32).to_be_bytes());
}
fn f64v(out: &mut Vec<u8>, v: f64) -> Result<(), DigestError> {
    if !v.is_finite() {
        return Err(NonFinite);
    }
    let v = if v == 0.0 { 0.0 } else { v };
    out.extend_from_slice(&v.to_be_bytes());
    Ok(())
}

/// f64 não finito na preimage (o Python levanta ValueError).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("valor f64 não finito rejeitado no digest")]
pub struct NonFinite;
type DigestError = NonFinite;

/// SHA-256 hex da preimage da decisão (sem `payload_hash`).
pub fn routing_decision_payload_hash(d: &RoutingDecision) -> Result<String, NonFinite> {
    let mut out = Vec::new();
    s(&mut out, &d.request_id.to_string());
    s(&mut out, &d.decision_id.to_string());
    s(&mut out, &d.workflow_id.to_string());
    u16v(&mut out, d.schema_version);
    u32v(&mut out, d.intent_revision);
    s(&mut out, &d.producer_id.to_string());
    s(&mut out, &d.model_id.to_string());
    s(&mut out, &d.checkpoint_revision.to_string());
    u32v(&mut out, d.questions_revision);
    u32v(&mut out, d.policy_revision);
    u32v(&mut out, d.capability_catalog_revision);
    enumv(&mut out, d.qos_profile);
    u32v(&mut out, d.qos_probabilities.len() as u32);
    for p in d.qos_probabilities.iter() {
        enumv(&mut out, p.profile);
        f64v(&mut out, p.probability)?;
    }
    u32v(&mut out, d.capability_probabilities.len() as u32);
    for c in d.capability_probabilities.iter() {
        s(&mut out, &c.capability_id.to_string());
        f64v(&mut out, c.probability)?;
        f64v(&mut out, c.answer_confidence)?;
    }
    f64v(&mut out, d.requires_planning_probability)?;
    f64v(&mut out, d.priority_score)?;
    u32v(&mut out, d.priority_probabilities.len() as u32);
    for p in d.priority_probabilities.iter() {
        f64v(&mut out, *p)?;
    }
    f64v(&mut out, d.confidence)?;
    f64v(&mut out, d.answer_confidence)?;
    s(&mut out, &d.calibration_revision.to_string());
    u64v(&mut out, d.created_at_ns);
    u64v(&mut out, d.valid_until_ns);
    enumv(&mut out, d.decision_status);
    enumv(&mut out, d.reason_code);
    s(&mut out, &d.evidence_digest.to_string());
    // payload_hash excluído da preimage.
    Ok(hex(Sha256::digest(&out)))
}

#[cfg(all(test, not(feature = "dds")))]
mod tests {
    use super::*;
    use dds_contract::workflow::dds_llm_workflow_v1::{CapabilityProbability, ProfileProbability};

    /// Vetor golden `decision-full` (mesmo que o Python reproduz).
    #[test]
    fn decision_full_golden_vector() {
        let d = RoutingDecision {
            request_id: "req-0001".into(),
            decision_id: "dec-0001".into(),
            workflow_id: "wf-0001".into(),
            schema_version: 1,
            intent_revision: 1,
            producer_id: "laya-worker-1".into(),
            model_id: "convaiinnovations/laya".into(),
            checkpoint_revision: "ab".repeat(32),
            questions_revision: 2,
            policy_revision: 7,
            capability_catalog_revision: 3,
            qos_profile: 1,
            qos_probabilities: vec![
                ProfileProbability {
                    profile: 0,
                    probability: 0.12,
                },
                ProfileProbability {
                    profile: 1,
                    probability: 0.73,
                },
                ProfileProbability {
                    profile: 2,
                    probability: 0.05,
                },
                ProfileProbability {
                    profile: 3,
                    probability: 0.04,
                },
                ProfileProbability {
                    profile: 4,
                    probability: 0.06,
                },
            ],
            capability_probabilities: vec![
                CapabilityProbability {
                    capability_id: "rust_refactor".into(),
                    probability: 0.91,
                    answer_confidence: 0.77,
                },
                CapabilityProbability {
                    capability_id: "unit_testing".into(),
                    probability: 0.64,
                    answer_confidence: 0.58,
                },
            ],
            requires_planning_probability: 0.31,
            priority_score: 1.28,
            priority_probabilities: vec![0.18, 0.7, 0.12],
            confidence: 0.71,
            answer_confidence: 0.66,
            calibration_revision: String::new(),
            created_at_ns: 1_760_000_005_000_000_001,
            valid_until_ns: 1_760_000_300_000_000_001,
            decision_status: 0,
            reason_code: 0,
            evidence_digest: "cd".repeat(32),
            payload_hash: "cd".repeat(32),
        };
        assert_eq!(
            routing_decision_payload_hash(&d).unwrap(),
            "2841a96f2c79cd39e643502c268b8afe98f2c702acc28ad4a854bd2720047a06"
        );
    }

    #[test]
    fn rejects_non_finite() {
        let mut d = RoutingDecision {
            priority_score: f64::NAN,
            ..Default::default()
        };
        assert_eq!(routing_decision_payload_hash(&d), Err(NonFinite));
        d.priority_score = 0.0;
        assert!(routing_decision_payload_hash(&d).is_ok());
    }
}
