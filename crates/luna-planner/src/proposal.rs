//! plan-proposal.v1 — saida EXCLUSIVA do modelo (F3).
//!
//! Nao contem QoS, credenciais nem plano executavel: e uma PROPOSTA de DAG.
//! O parsing e estrito (deny_unknown_fields + enums fechados) e a validacao
//! semantica acontece no compilador (F4). Schema canonico em
//! schemas/plan_proposal_v1.schema.json (Structured Outputs).

use crate::tags::OutputType;
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: &str = "plan-proposal.v1";
pub const SCHEMA_NAME: &str = "plan_proposal_v1";

/// Status da proposta (nenhum deles autoriza execucao).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalStatus {
    Ready,
    NeedsClarification,
    Rejected,
}

/// Acao de um no.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeAction {
    Llm,
    Tool,
    Join,
}

/// Capacidade primaria do no — vocabulario do pacote (catalogo revisao 2).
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
    /// Rotulo do catalogo (workflow-engine::capability_catalog::V2).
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

/// Origem de uma entrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputSource {
    User,
    Node,
}

/// Binding tipado de entrada (nunca interpolacao arbitraria).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputRef {
    pub name: String,
    pub source: InputSource,
    pub node_id: Option<String>,
    pub output_key: Option<String>,
}

/// Saida declarada de um no.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputDecl {
    pub key: String,
    #[serde(rename = "type")]
    pub output_type: OutputType,
}

/// No proposto.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposalNode {
    pub node_id: String,
    pub title: String,
    pub instruction: String,
    pub action: NodeAction,
    pub capability: Capability,
    pub tool_id: Option<String>,
    pub depends_on: Vec<String>,
    pub input_refs: Vec<InputRef>,
    pub outputs: Vec<OutputDecl>,
}

/// Proposta completa do modelo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanProposal {
    pub schema_version: String,
    pub status: ProposalStatus,
    pub summary: String,
    pub questions: Vec<String>,
    pub nodes: Vec<ProposalNode>,
    pub final_node_id: Option<String>,
}

/// Erros de parsing/validacao estrutural da proposta.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProposalError {
    #[error("JSON invalido: {0}")]
    InvalidJson(String),
    #[error("schema_version invalido: {0:?} (esperado {SCHEMA_VERSION})")]
    SchemaVersion(String),
    #[error("status {status:?} exige nodes vazio e final_node_id nulo")]
    NonReadyWithNodes { status: ProposalStatus },
    #[error("status ready exige nodes nao vazio e final_node_id presente")]
    ReadyWithoutPlan,
}

impl PlanProposal {
    /// Parse estrito do texto devolvido pelo modelo.
    pub fn from_json_str(text: &str) -> Result<Self, ProposalError> {
        let p: PlanProposal =
            serde_json::from_str(text).map_err(|e| ProposalError::InvalidJson(e.to_string()))?;
        if p.schema_version != SCHEMA_VERSION {
            return Err(ProposalError::SchemaVersion(p.schema_version));
        }
        p.check_status_shape()?;
        Ok(p)
    }

    /// Coerencia minima entre status e forma (o compilador faz o resto).
    pub fn check_status_shape(&self) -> Result<(), ProposalError> {
        match self.status {
            ProposalStatus::Ready => {
                if self.nodes.is_empty() || self.final_node_id.is_none() {
                    return Err(ProposalError::ReadyWithoutPlan);
                }
            }
            _ => {
                if !self.nodes.is_empty() || self.final_node_id.is_some() {
                    return Err(ProposalError::NonReadyWithNodes {
                        status: self.status,
                    });
                }
            }
        }
        Ok(())
    }

    /// A proposta NAO contem QoS: este metodo existe para tornar o invariante
    /// explicito e testavel (nenhum campo de QoS no envelope).
    pub fn has_no_qos_fields(&self) -> bool {
        let json = serde_json::to_value(self).expect("serializavel");
        let text = json.to_string().to_lowercase();
        !text.contains("qos")
    }
}

/// Schema JSON canonico (Structured Outputs estrito).
pub fn plan_proposal_json_schema() -> serde_json::Value {
    serde_json::from_str(include_str!("../schemas/plan_proposal_v1.schema.json"))
        .expect("schema do pacote valido")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready_json() -> String {
        r#"{
          "schema_version": "plan-proposal.v1",
          "status": "ready",
          "summary": "auditar e revisar em paralelo, depois consolidar",
          "questions": [],
          "nodes": [
            {
              "node_id": "audit",
              "title": "Auditar seguranca",
              "instruction": "Examinar codigo autorizado.",
              "action": "llm",
              "capability": "security_audit",
              "tool_id": null,
              "depends_on": [],
              "input_refs": [
                {"name":"repository","source":"user","node_id":null,"output_key":"attachment_0"}
              ],
              "outputs": [{"key":"findings","type":"json"}]
            },
            {
              "node_id": "report",
              "title": "Consolidar",
              "instruction": "Consolidar em Markdown.",
              "action": "llm",
              "capability": "summarization",
              "tool_id": null,
              "depends_on": ["audit"],
              "input_refs": [
                {"name":"security","source":"node","node_id":"audit","output_key":"findings"}
              ],
              "outputs": [{"key":"report","type":"text"}]
            }
          ],
          "final_node_id": "report"
        }"#
        .to_string()
    }

    #[test]
    fn parses_the_package_fixture_shape() {
        let p = PlanProposal::from_json_str(&ready_json()).unwrap();
        assert_eq!(p.status, ProposalStatus::Ready);
        assert_eq!(p.nodes.len(), 2);
        assert_eq!(p.final_node_id.as_deref(), Some("report"));
        assert_eq!(p.nodes[0].capability.as_str(), "security_audit");
        assert_eq!(p.nodes[0].outputs[0].output_type, OutputType::Json);
        assert_eq!(p.nodes[1].input_refs[0].source, InputSource::Node);
    }

    #[test]
    fn unknown_field_is_rejected() {
        let bad = ready_json().replace(
            "\"questions\": []",
            "\"questions\": [], \"qos\": \"critical\"",
        );
        assert!(matches!(
            PlanProposal::from_json_str(&bad),
            Err(ProposalError::InvalidJson(_))
        ));
    }

    #[test]
    fn wrong_schema_version_is_typed() {
        let bad = ready_json().replace("plan-proposal.v1", "plan-proposal.v2");
        assert!(matches!(
            PlanProposal::from_json_str(&bad),
            Err(ProposalError::SchemaVersion(_))
        ));
    }

    #[test]
    fn non_ready_status_must_have_no_nodes() {
        let bad = ready_json().replace("\"status\": \"ready\"", "\"status\": \"rejected\"");
        assert!(matches!(
            PlanProposal::from_json_str(&bad),
            Err(ProposalError::NonReadyWithNodes { .. })
        ));
    }

    #[test]
    fn ready_without_nodes_is_rejected() {
        let bad = r#"{"schema_version":"plan-proposal.v1","status":"ready","summary":"s",
            "questions":[],"nodes":[],"final_node_id":null}"#;
        assert_eq!(
            PlanProposal::from_json_str(bad),
            Err(ProposalError::ReadyWithoutPlan)
        );
    }

    #[test]
    fn clarification_and_rejected_are_accepted_without_plan() {
        for status in ["needs_clarification", "rejected"] {
            let json = format!(
                r#"{{"schema_version":"plan-proposal.v1","status":"{status}","summary":"s",
                   "questions":["q"],"nodes":[],"final_node_id":null}}"#
            );
            let p = PlanProposal::from_json_str(&json).unwrap();
            assert!(p.nodes.is_empty());
        }
    }

    #[test]
    fn proposal_never_carries_qos() {
        let p = PlanProposal::from_json_str(&ready_json()).unwrap();
        assert!(p.has_no_qos_fields());
    }

    #[test]
    fn package_schema_is_strict_and_complete() {
        let s = plan_proposal_json_schema();
        assert_eq!(s["additionalProperties"], serde_json::json!(false));
        let required = s["required"].as_array().unwrap();
        assert_eq!(required.len(), 6);
        // Structured Outputs: todo no tem todas as propriedades obrigatorias
        let node_required = s["$defs"]["node"]["required"].as_array().unwrap();
        assert_eq!(node_required.len(), 9);
        assert_eq!(
            s["$defs"]["node"]["additionalProperties"],
            serde_json::json!(false)
        );
    }

    #[test]
    fn capability_labels_match_catalog_v2() {
        for (cap, label) in [
            (Capability::Analysis, "analysis"),
            (Capability::General, "general"),
            (Capability::RustRefactor, "rust_refactor"),
            (Capability::Translation, "translation"),
        ] {
            assert_eq!(cap.as_str(), label);
        }
    }
}
