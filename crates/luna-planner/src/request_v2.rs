//! workflow-request.v2 — envelope canonico com tier (W3).
//!
//! v2 = v1 + directives.tier. O v1 permanece intacto; um normalizador
//! deterministico converte v1 -> v2 assumindo tier auto.
//!
//! O tier NAO e QoS: ele seleciona capacidade de inferencia (modelo remoto),
//! nunca prioridade de transporte nem perfil DDS.

use crate::request::{AdminPolicy, RequestError, WorkflowRequest};
use crate::tags::{Approval, Mode, OutputFormat, Privacy, QosProfile};
use openrouter::Tier;
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: &str = "workflow-request.v2";

/// Escolha de tier do usuario: auto (Luna propoe) ou fixo (imutavel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TierChoice {
    Auto,
    Low,
    Medium,
    Advanced,
    Ultra,
}

impl TierChoice {
    /// Tier fixado, se houver.
    pub fn fixed(self) -> Option<Tier> {
        match self {
            TierChoice::Auto => None,
            TierChoice::Low => Some(Tier::Low),
            TierChoice::Medium => Some(Tier::Medium),
            TierChoice::Advanced => Some(Tier::Advanced),
            TierChoice::Ultra => Some(Tier::Ultra),
        }
    }

    pub fn from_tags(tier: Option<Tier>) -> Self {
        match tier {
            None => TierChoice::Auto,
            Some(Tier::Low) => TierChoice::Low,
            Some(Tier::Medium) => TierChoice::Medium,
            Some(Tier::Advanced) => TierChoice::Advanced,
            Some(Tier::Ultra) => TierChoice::Ultra,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectivesV2 {
    pub qos_profile: QosProfile,
    pub tier: TierChoice,
    pub mode: Mode,
    pub max_parallelism: u16,
    pub deadline_ms: u64,
    pub budget_microusd: u64,
    pub output_format: OutputFormat,
    pub approval: Approval,
    pub privacy: Privacy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowRequestV2 {
    pub schema_version: String,
    pub request_id: String,
    pub intent: String,
    pub directives: DirectivesV2,
    pub requested_steps: Vec<crate::request::RequestedStep>,
    pub attachments: Vec<crate::request::Attachment>,
}

impl WorkflowRequestV2 {
    /// Normalizador deterministico v1 -> v2 (tier auto quando ausente).
    pub fn from_v1(v1: &WorkflowRequest) -> Self {
        Self {
            schema_version: SCHEMA_VERSION.to_string(),
            request_id: v1.request_id.clone(),
            intent: v1.intent.clone(),
            directives: DirectivesV2 {
                qos_profile: v1.directives.qos_profile,
                tier: TierChoice::Auto,
                mode: v1.directives.mode,
                max_parallelism: v1.directives.max_parallelism,
                deadline_ms: v1.directives.deadline_ms,
                budget_microusd: v1.directives.budget_microusd,
                output_format: v1.directives.output_format,
                approval: v1.directives.approval,
                privacy: v1.directives.privacy,
            },
            requested_steps: v1.requested_steps.clone(),
            attachments: v1.attachments.clone(),
        }
    }

    /// Aplica o tier explicito do usuario (imutavel para o modelo).
    pub fn with_tier(mut self, tier: TierChoice) -> Self {
        self.directives.tier = tier;
        self
    }

    /// Regra cloud-only: privacy local_only e rejeitado antes de qualquer
    /// chamada externa (inclusive planejamento).
    pub fn check_cloud_only(&self) -> Result<(), RequestError> {
        if self.directives.privacy == Privacy::LocalOnly {
            return Err(RequestError::PrivacyBlocksRemotePlanner);
        }
        Ok(())
    }

    /// Politica administrativa aplicada ao envelope v2.
    pub fn check_policy(&self, policy: &AdminPolicy) -> Result<(), RequestError> {
        if !policy
            .allowed_qos_profiles
            .contains(&self.directives.qos_profile)
        {
            return Err(RequestError::QosNotAllowed(self.directives.qos_profile));
        }
        // M5: anexos (mesmo que apenas metadados) so seguem para o
        // planejador externo com autorizacao explicita da politica.
        if !policy.allow_attachments_to_third_party && !self.attachments.is_empty() {
            return Err(RequestError::AttachmentsNotAuthorized(
                self.attachments.len(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tags::parse;

    fn v1() -> WorkflowRequest {
        let parsed = parse("---\n#qos:critical\n---\nAudite o projeto.\n").unwrap();
        crate::request::build_request(
            &parsed,
            &AdminPolicy::default(),
            "req-1".into(),
            vec![],
            vec![],
        )
        .unwrap()
    }

    #[test]
    fn normalizer_defaults_to_auto() {
        let r = WorkflowRequestV2::from_v1(&v1());
        assert_eq!(r.schema_version, SCHEMA_VERSION);
        assert_eq!(r.directives.tier, TierChoice::Auto);
        assert_eq!(r.directives.qos_profile, QosProfile::Critical);
        assert_eq!(r.request_id, "req-1");
    }

    #[test]
    fn explicit_user_tier_is_immutable() {
        let r = WorkflowRequestV2::from_v1(&v1()).with_tier(TierChoice::Ultra);
        assert_eq!(r.directives.tier.fixed(), Some(Tier::Ultra));
        assert_eq!(TierChoice::from_tags(Some(Tier::Low)), TierChoice::Low);
        assert_eq!(TierChoice::from_tags(None), TierChoice::Auto);
    }

    #[test]
    fn local_only_is_rejected_in_cloud_only() {
        let parsed = parse("---\n#qos:critical\n#privacy:local_only\n---\ntexto\n").unwrap();
        // o gate v1 ja recusa; o v2 repete a regra
        assert!(crate::request::build_request(
            &parsed,
            &AdminPolicy::default(),
            "r".into(),
            vec![],
            vec![]
        )
        .is_err());
        let mut r = WorkflowRequestV2::from_v1(&v1());
        r.directives.privacy = Privacy::LocalOnly;
        assert!(r.check_cloud_only().is_err());
    }

    #[test]
    fn admin_policy_still_governs_qos() {
        let policy = AdminPolicy {
            allowed_qos_profiles: vec![QosProfile::Balanced],
            ..Default::default()
        };
        let r = WorkflowRequestV2::from_v1(&v1());
        assert!(r.check_policy(&policy).is_err());
        assert!(r.check_policy(&AdminPolicy::default()).is_ok());
    }

    #[test]
    fn attachments_require_explicit_authorization() {
        let mut r = WorkflowRequestV2::from_v1(&v1());
        r.attachments.push(crate::request::Attachment {
            artifact_ref: "fixture://x.rs".into(),
            sha256: "ab".repeat(32),
            media_type: "text/x-rust".into(),
        });
        let denied = AdminPolicy::default();
        assert!(matches!(
            r.check_policy(&denied),
            Err(RequestError::AttachmentsNotAuthorized(1))
        ));
        let allowed = AdminPolicy {
            allow_attachments_to_third_party: true,
            ..AdminPolicy::default()
        };
        assert!(r.check_policy(&allowed).is_ok());
    }

    #[test]
    fn tier_is_not_qos() {
        let r = WorkflowRequestV2::from_v1(&v1()).with_tier(TierChoice::Low);
        // tier low nao altera o perfil de QoS
        assert_eq!(r.directives.qos_profile, QosProfile::Critical);
    }
}
