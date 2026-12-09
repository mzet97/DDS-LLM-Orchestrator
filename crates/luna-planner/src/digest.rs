//! Digest documental do contrato (payload_hash), mesma familia do v1.
//!
//! Preimage: campos na ordem declarada da IDL, excluindo o proprio campo de
//! hash. string = u32 BE len + UTF-8; inteiros BE na largura IDL; campo
//! enum-like (long carregando ordinal) = u32 BE; f64 = IEEE-754 BE com -0
//! normalizado e NaN/inf rejeitados; seq = u32 count + elementos.
//!
//! NAO e CDR do wire: e a preimage documental usada para correlacao e
//! deteccao de conflito.

use dds_contract::workflow::dds_llm_workflow_v1::{RoutingDecision, WorkflowIntent};
use dds_contract::workflow_v2::dds_llm_workflow_v2 as v2;
use sha2::{Digest, Sha256};

/// SHA-256 em hex minusculo.
pub fn hex(bytes: impl AsRef<[u8]>) -> String {
    let mut out = String::with_capacity(64);
    for b in bytes.as_ref() {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// f64 nao finito na preimage (o Python levanta ValueError).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("valor f64 nao finito rejeitado no digest")]
pub struct NonFinite;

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
fn f64v(out: &mut Vec<u8>, v: f64) -> Result<(), NonFinite> {
    if !v.is_finite() {
        return Err(NonFinite);
    }
    let v = if v == 0.0 { 0.0 } else { v };
    out.extend_from_slice(&v.to_be_bytes());
    Ok(())
}

/// payload_hash da WorkflowIntent v1 (sem payload_hash na preimage).
pub fn workflow_intent_payload_hash(i: &WorkflowIntent) -> String {
    let mut out = Vec::new();
    s(&mut out, &i.request_id.to_string());
    s(&mut out, &i.workflow_id.to_string());
    s(&mut out, &i.client_id.to_string());
    u16v(&mut out, i.schema_version);
    u32v(&mut out, i.intent_revision);
    enumv(&mut out, i.command);
    u32v(&mut out, i.expected_plan_revision);
    s(&mut out, &i.prompt.to_string());
    u64v(&mut out, i.created_at_ns);
    u64v(&mut out, i.deadline_ns);
    s(&mut out, &i.security_context_ref.to_string());
    u32v(&mut out, i.policy_revision);
    u32v(&mut out, i.questions_revision);
    u32v(&mut out, i.capability_catalog_revision);
    s(&mut out, &i.checkpoint_revision.to_string());
    u32v(&mut out, i.max_tokens);
    u64v(&mut out, i.max_cost_microunits);
    s(&mut out, &i.budget_unit.to_string());
    s(&mut out, &i.fallback_template_id.to_string());
    hex(Sha256::digest(&out))
}

/// payload_hash da RoutingDecision v1 (sem payload_hash na preimage).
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
    Ok(hex(Sha256::digest(&out)))
}

/// payload_hash do Workflow.Request v2 (sem payload_hash na preimage).
pub fn v2_request_payload_hash(r: &v2::WorkflowRequest) -> String {
    let mut out = Vec::new();
    s(&mut out, &r.request_id.to_string());
    s(&mut out, &r.workflow_id.to_string());
    s(&mut out, &r.client_id.to_string());
    u16v(&mut out, r.schema_version);
    s(&mut out, &r.intent.to_string());
    enumv(&mut out, r.qos_profile);
    enumv(&mut out, r.mode);
    u16v(&mut out, r.max_parallelism);
    u32v(&mut out, r.deadline_ms);
    u64v(&mut out, r.budget_microusd);
    enumv(&mut out, r.output_format);
    enumv(&mut out, r.approval);
    enumv(&mut out, r.privacy);
    u32v(&mut out, r.requested_steps.len() as u32);
    for step in r.requested_steps.iter() {
        s(&mut out, &step.node_id.to_string());
        s(&mut out, &step.goal.to_string());
        u32v(&mut out, step.depends_on.len() as u32);
        for dep in step.depends_on.iter() {
            s(&mut out, &dep.to_string());
        }
        enumv(&mut out, step.qos_override);
        enumv(&mut out, step.output_type);
    }
    u32v(&mut out, r.attachments.len() as u32);
    for att in r.attachments.iter() {
        s(&mut out, &att.artifact_ref.to_string());
        s(&mut out, &att.sha256.to_string());
        s(&mut out, &att.media_type.to_string());
    }
    u32v(&mut out, r.policy_revision);
    u32v(&mut out, r.capability_catalog_revision);
    u64v(&mut out, r.created_at_ns);
    hex(Sha256::digest(&out))
}

#[cfg(all(test, not(feature = "dds")))]
mod tests {
    use super::*;
    use dds_contract::workflow::dds_llm_workflow_v1::{CapabilityProbability, ProfileProbability};

    /// Vetor golden decision-full do contrato v1 (o mesmo que o Python
    /// reproduz) — prova que este encoder segue a preimage documental.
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

    #[test]
    fn intent_hash_is_sensitive_to_every_field() {
        let base = WorkflowIntent {
            request_id: "req-1".into(),
            workflow_id: "wf-1".into(),
            client_id: "cli".into(),
            schema_version: 1,
            intent_revision: 1,
            command: 0,
            expected_plan_revision: 0,
            prompt: "p".into(),
            created_at_ns: 1,
            deadline_ns: 2,
            security_context_ref: String::new(),
            policy_revision: 1,
            questions_revision: 0,
            capability_catalog_revision: 2,
            checkpoint_revision: String::new(),
            max_tokens: 10,
            max_cost_microunits: 20,
            budget_unit: "MICRO_USD".into(),
            fallback_template_id: String::new(),
            payload_hash: "ignorado".into(),
        };
        let h = workflow_intent_payload_hash(&base);
        // o proprio campo de hash nao entra na preimage
        let mut other_hash = base.clone();
        other_hash.payload_hash = "outro".into();
        assert_eq!(workflow_intent_payload_hash(&other_hash), h);
        // qualquer outro campo muda o hash
        let mut changed = base.clone();
        changed.max_tokens = 11;
        assert_ne!(workflow_intent_payload_hash(&changed), h);
        let mut changed = base.clone();
        changed.prompt = "p2".into();
        assert_ne!(workflow_intent_payload_hash(&changed), h);
    }

    /// Reproduz o vetor golden struct-WorkflowRequest gerado por
    /// specs/frontier-dag-luna/tools/gen_v2_digest_vectors.py (prova
    /// cross-language do encoder v2).
    #[test]
    fn v2_request_matches_golden_vector() {
        let sample = v2::WorkflowRequest {
            request_id: "v2-request_id".into(),
            workflow_id: "v2-workflow_id".into(),
            client_id: "v2-client_id".into(),
            schema_version: 1,
            intent: "v2-intent".into(),
            qos_profile: 2,
            mode: 2,
            max_parallelism: 1,
            deadline_ms: 1000,
            budget_microusd: 1_760_000_000_000_000_001,
            output_format: 2,
            approval: 2,
            privacy: 2,
            requested_steps: vec![v2::RequestedStep {
                node_id: "v2-node_id".into(),
                goal: "v2-goal".into(),
                depends_on: vec!["v2-depends_on_0".into(), "v2-depends_on_1".into()],
                qos_override: 2,
                output_type: 2,
            }],
            attachments: vec![v2::Attachment {
                artifact_ref: "v2-artifact_ref".into(),
                sha256: "v2-sha256".into(),
                media_type: "v2-media_type".into(),
            }],
            policy_revision: 1000,
            capability_catalog_revision: 1000,
            created_at_ns: 1_760_000_000_000_000_001,
            payload_hash: "v2-payload_hash".into(),
        };
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../dds-contract/idl/WorkflowPlanningV2.digest_vectors.json");
        let raw = std::fs::read_to_string(&path).expect("vetores v2");
        let doc: serde_json::Value = serde_json::from_str(&raw).expect("json");
        let golden = doc["vectors"]
            .as_array()
            .expect("vetores")
            .iter()
            .find(|v| v["id"].as_str() == Some("struct-WorkflowRequest"))
            .expect("vetor struct-WorkflowRequest");
        assert_eq!(
            v2_request_payload_hash(&sample),
            golden["sha256"].as_str().unwrap(),
            "encoder v2 divergiu do vetor golden"
        );
    }
}
