//! Contrato Q12 v2 tipado (REQ-FR-002): os 12 eixos individuais.
//!
//! Serialização é o JSON que o modelo deve produzir via Structured Outputs.
//! `#[serde(deny_unknown_fields)]` + validação de faixas em [`Q12Decision::validate`]
//! garantem que schema estrito do provedor não é a única linha de defesa.

use serde::{Deserialize, Serialize};

/// Revisão das perguntas ativa (QUESTIONS_V2 / POLICY_V7).
pub const QUESTIONS_REVISION: u32 = 2;
/// Revisão numérica da política (`POLICY_VERSION="v7"` → 7, ADR-002).
pub const POLICY_REVISION: u32 = 7;
/// Revisão do catálogo fechado de capabilities (workflow-engine V1).
pub const CAPABILITY_CATALOG_REVISION: u32 = 1;
/// Ordem canónica dos perfis QoS (`questions.py::QOS_PROFILES`); o índice É
/// o ordinal QosIntent da IDL (BALANCED=0..FAILOVER=4).
pub const QOS_PROFILES: [&str; 5] = [
    "QI_BALANCED",
    "QI_CRITICAL",
    "QI_STREAM_LIKE",
    "QI_LOW_COST",
    "QI_FAILOVER",
];
/// Ordem canónica das 8 capabilities (catálogo v1 fechado).
pub const CAPABILITIES: [&str; 8] = [
    "rust_refactor",
    "python_refactor",
    "unit_testing",
    "security_audit",
    "code_review",
    "research",
    "summarization",
    "translation",
];

/// Erros de validação do contrato Q12 (nunca viram decisão OK publicada).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ContractError {
    #[error("qos_profile inválido: {0}")]
    InvalidQos(String),
    #[error("complexity {0} fora de 1..=3 (contrato de saída, ADR-002)")]
    InvalidComplexity(i64),
    #[error("urgency {0} fora de 0..=2")]
    InvalidUrgency(i64),
    #[error("json da decisão não confere com o contrato Q12: {0}")]
    Shape(String),
}

/// Decisão Q12 v2: 1 + 1 + 1 + 1 + 8 eixos, sem agregação de capabilities.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(non_snake_case)]
pub struct Q12Decision {
    pub qos_profile: String,
    pub needs_planning: bool,
    /// 1..=3 no contrato de saída (ADR-002); o prompt define 0..3 para o
    /// modelo, mas 0 é rejeitado na borda.
    pub complexity: i64,
    pub urgency: i64,
    pub cap__rust_refactor: bool,
    pub cap__python_refactor: bool,
    pub cap__unit_testing: bool,
    pub cap__security_audit: bool,
    pub cap__code_review: bool,
    pub cap__research: bool,
    pub cap__summarization: bool,
    pub cap__translation: bool,
}

impl Q12Decision {
    /// Índice do perfil na ordem canónica (ordinal QosIntent).
    pub fn qos_index(&self) -> Option<usize> {
        QOS_PROFILES.iter().position(|p| *p == self.qos_profile)
    }

    /// As 8 capabilities na ordem do catálogo v1.
    pub fn capabilities(&self) -> [bool; 8] {
        [
            self.cap__rust_refactor,
            self.cap__python_refactor,
            self.cap__unit_testing,
            self.cap__security_audit,
            self.cap__code_review,
            self.cap__research,
            self.cap__summarization,
            self.cap__translation,
        ]
    }

    /// Validação de faixas/conjunto (segunda linha após o JSON Schema).
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.qos_index().is_none() {
            return Err(ContractError::InvalidQos(self.qos_profile.clone()));
        }
        if !(1..=3).contains(&self.complexity) {
            return Err(ContractError::InvalidComplexity(self.complexity));
        }
        if !(0..=2).contains(&self.urgency) {
            return Err(ContractError::InvalidUrgency(self.urgency));
        }
        Ok(())
    }

    /// Parse estrito de texto JSON (recusa campos extras e tipos errados).
    pub fn from_json_str(s: &str) -> Result<Self, ContractError> {
        let d: Self = serde_json::from_str(s).map_err(|e| ContractError::Shape(e.to_string()))?;
        d.validate()?;
        Ok(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid() -> Q12Decision {
        Q12Decision {
            qos_profile: "QI_BALANCED".into(),
            needs_planning: false,
            complexity: 1,
            urgency: 0,
            cap__rust_refactor: false,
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
    fn accepts_valid_and_maps_capabilities_in_catalog_order() {
        let d = valid();
        d.validate().unwrap();
        assert_eq!(d.qos_index(), Some(0));
        assert_eq!(
            d.capabilities(),
            [false, false, true, false, false, false, false, false]
        );
    }

    #[test]
    fn rejects_complexity_zero_and_three_plus() {
        let mut d = valid();
        d.complexity = 0;
        assert_eq!(d.validate(), Err(ContractError::InvalidComplexity(0)));
        d.complexity = 4;
        assert_eq!(d.validate(), Err(ContractError::InvalidComplexity(4)));
    }

    #[test]
    fn rejects_extra_field_and_caps_agg() {
        let s = r#"{"qos_profile":"QI_BALANCED","needs_planning":false,"complexity":1,"urgency":0,"cap__rust_refactor":false,"cap__python_refactor":false,"cap__unit_testing":false,"cap__security_audit":false,"cap__code_review":false,"cap__research":false,"cap__summarization":false,"cap__translation":false,"caps_agg":true}"#;
        assert!(matches!(
            Q12Decision::from_json_str(s),
            Err(ContractError::Shape(_))
        ));
    }

    #[test]
    fn rejects_unknown_qos_and_urgency_out_of_range() {
        let mut d = valid();
        d.qos_profile = "QI_FAST".into();
        assert!(matches!(d.validate(), Err(ContractError::InvalidQos(_))));
        let mut d = valid();
        d.urgency = 3;
        assert_eq!(d.validate(), Err(ContractError::InvalidUrgency(3)));
    }
}
