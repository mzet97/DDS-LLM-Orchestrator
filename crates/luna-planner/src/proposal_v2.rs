//! plan-proposal.v2 — saida do Luna via OpenRouter, com tier por no (W3).
//!
//! v2 = v1 + difficulty_tier (obrigatorio; nulo SO para action=tool|join, que
//! nao gastam tokens) + tier_rationale (opcional, <= 240 chars).
//!
//! O modelo NAO pode emitir model_id, provider_url, api_key, QoS ou preco:
//! o mapeamento tier -> modelo e exclusivo do catalogo Rust.
//!
//! O schema v1 permanece intacto (schemas/plan_proposal_v1.schema.json).

use crate::tags::OutputType;
use openrouter::Tier;
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: &str = "plan-proposal.v2";
pub const SCHEMA_NAME: &str = "plan_proposal_v2";
pub const MAX_TIER_RATIONALE_CHARS: usize = 240;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalStatus {
    Ready,
    NeedsClarification,
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeAction {
    Llm,
    Tool,
    Join,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Analysis,
    Research,
    RustRefactor,
    PythonRefactor,
    UnitTesting,
    SecurityAudit,
    CodeReview,
    Summarization,
    Translation,
    General,
}

impl Capability {
    pub const fn as_str(self) -> &'static str {
        match self {
            Capability::Analysis => "analysis",
            Capability::Research => "research",
            Capability::RustRefactor => "rust_refactor",
            Capability::PythonRefactor => "python_refactor",
            Capability::UnitTesting => "unit_testing",
            Capability::SecurityAudit => "security_audit",
            Capability::CodeReview => "code_review",
            Capability::Summarization => "summarization",
            Capability::Translation => "translation",
            Capability::General => "general",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputSource {
    User,
    Node,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputRef {
    pub name: String,
    pub source: InputSource,
    pub node_id: Option<String>,
    pub output_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputDecl {
    pub key: String,
    #[serde(rename = "type")]
    pub output_type: OutputType,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposalNodeV2 {
    pub node_id: String,
    pub title: String,
    pub instruction: String,
    pub action: NodeAction,
    pub capability: Capability,
    pub tool_id: Option<String>,
    pub depends_on: Vec<String>,
    pub input_refs: Vec<InputRef>,
    pub outputs: Vec<OutputDecl>,
    /// Tier proposto pelo modelo (nulo so para tool/join).
    pub difficulty_tier: Option<Tier>,
    pub tier_rationale: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanProposalV2 {
    pub schema_version: String,
    pub status: ProposalStatus,
    pub summary: String,
    pub questions: Vec<String>,
    pub nodes: Vec<ProposalNodeV2>,
    pub final_node_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProposalV2Error {
    #[error("JSON invalido: {0}")]
    InvalidJson(String),
    #[error("schema_version invalido: {0:?}")]
    SchemaVersion(String),
    #[error("no {0} com action llm precisa de difficulty_tier")]
    MissingTier(String),
    #[error("no {0} com action {1:?} nao pode declarar difficulty_tier")]
    TierNotAllowed(String, NodeAction),
    #[error("tier_rationale do no {0} excede {MAX_TIER_RATIONALE_CHARS} caracteres")]
    RationaleTooLong(String),
    #[error("status {status:?} exige nodes vazio e final_node_id nulo")]
    NonReadyWithNodes { status: ProposalStatus },
    #[error("status ready exige nodes nao vazio e final_node_id presente")]
    ReadyWithoutPlan,
}

impl PlanProposalV2 {
    /// Parse estrito (deny_unknown_fields + enums fechados) e validacao de forma.
    pub fn from_json_str(text: &str) -> Result<Self, ProposalV2Error> {
        let p: PlanProposalV2 =
            serde_json::from_str(text).map_err(|e| ProposalV2Error::InvalidJson(e.to_string()))?;
        if p.schema_version != SCHEMA_VERSION {
            return Err(ProposalV2Error::SchemaVersion(p.schema_version));
        }
        p.validate_shape()?;
        Ok(p)
    }

    pub fn validate_shape(&self) -> Result<(), ProposalV2Error> {
        match self.status {
            ProposalStatus::Ready => {
                if self.nodes.is_empty() || self.final_node_id.is_none() {
                    return Err(ProposalV2Error::ReadyWithoutPlan);
                }
            }
            _ => {
                if !self.nodes.is_empty() || self.final_node_id.is_some() {
                    return Err(ProposalV2Error::NonReadyWithNodes {
                        status: self.status,
                    });
                }
                return Ok(());
            }
        }
        for node in &self.nodes {
            match node.action {
                NodeAction::Llm => {
                    if node.difficulty_tier.is_none() {
                        return Err(ProposalV2Error::MissingTier(node.node_id.clone()));
                    }
                }
                other => {
                    if node.difficulty_tier.is_some() {
                        return Err(ProposalV2Error::TierNotAllowed(node.node_id.clone(), other));
                    }
                }
            }
            if let Some(r) = &node.tier_rationale {
                if r.chars().count() > MAX_TIER_RATIONALE_CHARS {
                    return Err(ProposalV2Error::RationaleTooLong(node.node_id.clone()));
                }
            }
        }
        Ok(())
    }

    /// A proposta NAO contem QoS, modelo, preco ou credencial.
    pub fn has_no_forbidden_fields(&self) -> bool {
        let text = serde_json::to_string(self)
            .expect("serializavel")
            .to_lowercase();
        ![
            "qos",
            "model_id",
            "provider_url",
            "api_key",
            "price",
            "cost",
        ]
        .iter()
        .any(|f| text.contains(f))
    }
}

/// Schema JSON canonico v2 (Structured Outputs estrito).
pub fn plan_proposal_v2_json_schema() -> serde_json::Value {
    serde_json::from_str(include_str!("../schemas/plan_proposal_v2.schema.json"))
        .expect("schema v2 valido")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> String {
        r#"{
          "schema_version": "plan-proposal.v2",
          "status": "ready",
          "summary": "auditar e consolidar",
          "questions": [],
          "nodes": [
            {"node_id":"audit","title":"Auditar","instruction":"Audite.",
             "action":"llm","capability":"security_audit","tool_id":null,
             "depends_on":[],
             "input_refs":[{"name":"pedido","source":"user","node_id":null,"output_key":"intent"}],
             "outputs":[{"key":"findings","type":"json"}],
             "difficulty_tier":"advanced","tier_rationale":"analise multietapa"},
            {"node_id":"report","title":"Relatorio","instruction":"Consolide.",
             "action":"llm","capability":"summarization","tool_id":null,
             "depends_on":["audit"],
             "input_refs":[{"name":"achados","source":"node","node_id":"audit","output_key":"findings"}],
             "outputs":[{"key":"report","type":"text"}],
             "difficulty_tier":"low","tier_rationale":null}
          ],
          "final_node_id": "report"
        }"#
        .to_string()
    }

    #[test]
    fn parses_v2_with_tiers() {
        let p = PlanProposalV2::from_json_str(&ready()).unwrap();
        assert_eq!(p.nodes.len(), 2);
        assert_eq!(p.nodes[0].difficulty_tier, Some(Tier::Advanced));
        assert_eq!(p.nodes[1].difficulty_tier, Some(Tier::Low));
        assert_eq!(
            p.nodes[0].tier_rationale.as_deref(),
            Some("analise multietapa")
        );
    }

    #[test]
    fn llm_node_without_tier_is_rejected() {
        let bad = ready().replace(
            "\"difficulty_tier\":\"advanced\"",
            "\"difficulty_tier\":null",
        );
        assert!(matches!(
            PlanProposalV2::from_json_str(&bad),
            Err(ProposalV2Error::MissingTier(_))
        ));
    }

    #[test]
    fn tool_node_may_omit_tier() {
        let json = r#"{"schema_version":"plan-proposal.v2","status":"ready","summary":"s",
          "questions":[],"nodes":[{"node_id":"join1","title":"t","instruction":"i",
          "action":"join","capability":"general","tool_id":null,"depends_on":[],
          "input_refs":[],"outputs":[{"key":"o","type":"text"}],
          "difficulty_tier":null,"tier_rationale":null}],"final_node_id":"join1"}"#;
        let p = PlanProposalV2::from_json_str(json).unwrap();
        assert_eq!(p.nodes[0].difficulty_tier, None);
    }

    #[test]
    fn tool_node_with_tier_is_rejected() {
        let json = r#"{"schema_version":"plan-proposal.v2","status":"ready","summary":"s",
          "questions":[],"nodes":[{"node_id":"j","title":"t","instruction":"i",
          "action":"join","capability":"general","tool_id":null,"depends_on":[],
          "input_refs":[],"outputs":[{"key":"o","type":"text"}],
          "difficulty_tier":"low","tier_rationale":null}],"final_node_id":"j"}"#;
        assert!(matches!(
            PlanProposalV2::from_json_str(json),
            Err(ProposalV2Error::TierNotAllowed(_, _))
        ));
    }

    #[test]
    fn unknown_field_and_wrong_version_are_rejected() {
        let bad = ready().replace(
            "\"questions\": []",
            "\"questions\": [], \"qos\": \"critical\"",
        );
        assert!(matches!(
            PlanProposalV2::from_json_str(&bad),
            Err(ProposalV2Error::InvalidJson(_))
        ));
        let v1 = ready().replace("plan-proposal.v2", "plan-proposal.v1");
        assert!(matches!(
            PlanProposalV2::from_json_str(&v1),
            Err(ProposalV2Error::SchemaVersion(_))
        ));
    }

    #[test]
    fn rationale_length_is_capped() {
        let long = "x".repeat(MAX_TIER_RATIONALE_CHARS + 1);
        let bad = ready().replace("analise multietapa", &long);
        assert!(matches!(
            PlanProposalV2::from_json_str(&bad),
            Err(ProposalV2Error::RationaleTooLong(_))
        ));
    }

    #[test]
    fn proposal_never_carries_qos_model_or_price() {
        let p = PlanProposalV2::from_json_str(&ready()).unwrap();
        assert!(p.has_no_forbidden_fields());
    }

    #[test]
    fn v2_schema_is_strict_and_requires_tier() {
        let s = plan_proposal_v2_json_schema();
        assert_eq!(
            s["properties"]["schema_version"]["enum"][0],
            "plan-proposal.v2"
        );
        let req = s["$defs"]["node"]["required"].as_array().unwrap();
        assert!(req.iter().any(|v| v == "difficulty_tier"));
        assert!(req.iter().any(|v| v == "tier_rationale"));
        assert_eq!(
            s["$defs"]["node"]["additionalProperties"],
            serde_json::json!(false)
        );
    }
}
