//! Máquina de estados da decisão (REQ-FR-005/008):
//! `RECEIVED -> CALLING -> VALIDATING -> DECIDED | ERROR | ABSTAINED`.
//!
//! Fail-closed: qualquer falha de provider/validação vira decisão `DS_ERROR`
//! tipada (quando há intenção válida para correlacionar) ou abstenção local
//! com audit — nunca uma decisão OK fabricada.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Instant;

use dds_contract::workflow::dds_llm_workflow_v1::{RoutingDecision, WorkflowIntent};
use sha2::{Digest, Sha256};

use crate::audit::{prompt_hash, AuditEvent, AuditSink};
use crate::contract::{
    Q12Decision, CAPABILITY_CATALOG_REVISION, POLICY_REVISION, QUESTIONS_REVISION,
};
use crate::policy::{self, hex};
use crate::provider::DecisionProvider;
use crate::schema;
use crate::wire;

/// Modo de publicação (ADR-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Publica com calibration vazia: o engine observa, não materializa.
    Shadow,
    /// Publica com a calibration da configuração (exige pin igual no engine).
    Active,
}

/// Configuração do router.
#[derive(Debug, Clone)]
pub struct RouterConfig {
    pub mode: Mode,
    pub calibration_revision: String,
    pub model_requested: String,
    pub max_input_chars: usize,
    pub ttl_ns: u64,
}

impl Default for RouterConfig {
    fn default() -> Self {
        Self {
            mode: Mode::Shadow,
            calibration_revision: String::new(),
            model_requested: "gpt-6-luna".into(),
            max_input_chars: 12_000,
            ttl_ns: wire::DEFAULT_TTL_NS,
        }
    }
}

/// Resultado do processamento de uma intenção.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Decisão OK construída (a publicar, ou já publicada pelo chamador DDS).
    Decided(Box<RoutingDecision>),
    /// Decisão DS_ERROR tipada a publicar.
    ErrorDecision(Box<RoutingDecision>),
    /// Nada a publicar (duplicada, expirada, comando não-SUBMIT).
    Abstained(AbstainReason),
}

/// Por que nada foi publicado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbstainReason {
    Duplicate,
    Expired,
    NotSubmit,
}

/// Roteador puro (sem DDS): testável offline com qualquer provider.
pub struct DecisionRouter<P: DecisionProvider> {
    cfg: RouterConfig,
    provider: P,
    audit: AuditSink,
    seen: Mutex<HashSet<String>>,
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

impl<P: DecisionProvider> DecisionRouter<P> {
    pub fn new(cfg: RouterConfig, provider: P, audit: AuditSink) -> Self {
        Self {
            cfg,
            provider,
            audit,
            seen: Mutex::new(HashSet::new()),
        }
    }

    pub fn provider(&self) -> &P {
        &self.provider
    }

    fn mark_seen(&self, request_id: &str) -> bool {
        let mut g = self
            .seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        g.insert(request_id.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_audit(
        &self,
        intent: &WorkflowIntent,
        status: &str,
        reason: &str,
        started: Instant,
        model_reported: &str,
        usage: crate::provider::Usage,
        cost_micro: u64,
        response_hash: String,
        provider_request_id: &str,
    ) {
        let ev = AuditEvent {
            timestamp_utc: chrono::Utc::now().to_rfc3339(),
            intent_id: intent.request_id.to_string(),
            request_id: intent.request_id.to_string(),
            workflow_id: intent.workflow_id.to_string(),
            model_requested: self.cfg.model_requested.clone(),
            model_reported: model_reported.to_string(),
            policy_sha256: policy::policy_sha256(),
            schema_sha256: schema::schema_sha256(),
            questions_revision: QUESTIONS_REVISION,
            questions_digest: policy::questions_digest_v2(),
            prompt_hash: prompt_hash(&intent.prompt.to_string()),
            latency_ms: started.elapsed().as_millis() as u64,
            status: status.to_string(),
            reason_code: reason.to_string(),
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            cached_tokens: usage.cached_tokens,
            cost_usd_micro: cost_micro,
            response_hash,
            provider_request_id: provider_request_id.to_string(),
            shadow_only: self.cfg.mode == Mode::Shadow,
        };
        // Audit falho é visível (log de erro), mas não fabrica decisão.
        if let Err(e) = self.audit.record(&ev) {
            tracing::error!(error = %e, "audit record failed");
        }
    }

    /// Processa uma intenção. `now` injetável para testes determinísticos.
    pub async fn process_intent_at(
        &self,
        intent: &WorkflowIntent,
        now: u64,
    ) -> Result<Outcome, crate::audit::Io> {
        let started = Instant::now();
        let request_id = intent.request_id.to_string();
        if intent.command != 0 {
            self.emit_audit(
                intent,
                "ABSTAINED",
                "NOT_SUBMIT",
                started,
                "",
                Default::default(),
                0,
                String::new(),
                "",
            );
            return Ok(Outcome::Abstained(AbstainReason::NotSubmit));
        }
        if !self.mark_seen(&request_id) {
            self.emit_audit(
                intent,
                "ABSTAINED",
                "RC_DUPLICATE",
                started,
                "",
                Default::default(),
                0,
                String::new(),
                "",
            );
            return Ok(Outcome::Abstained(AbstainReason::Duplicate));
        }
        if now > intent.deadline_ns {
            self.emit_audit(
                intent,
                "ABSTAINED",
                "RC_EXPIRED",
                started,
                "",
                Default::default(),
                0,
                String::new(),
                "",
            );
            return Ok(Outcome::Abstained(AbstainReason::Expired));
        }

        let err = |this: &Self,
                   reason_code: i32,
                   code: &str,
                   usage: crate::provider::Usage,
                   cost: u64,
                   resp_hash: String,
                   provider_id: &str,
                   model: &str|
         -> Outcome {
            this.emit_audit(
                intent,
                "ERROR",
                code,
                started,
                model,
                usage,
                cost,
                resp_hash,
                provider_id,
            );
            Outcome::ErrorDecision(Box::new(wire::error_decision(
                intent,
                reason_code,
                if model.is_empty() {
                    &this.cfg.model_requested
                } else {
                    model
                },
                now,
            )))
        };

        // Revisões fixadas pela intenção (ADR-002): divergência é erro tipado,
        // nunca seleção silenciosa de outra revisão.
        if intent.questions_revision != QUESTIONS_REVISION
            || intent.policy_revision != POLICY_REVISION
            || intent.capability_catalog_revision != CAPABILITY_CATALOG_REVISION
            || intent.schema_version != 1
        {
            return Ok(err(
                self,
                wire::reason::SCHEMA_MISMATCH,
                "RC_SCHEMA_MISMATCH",
                Default::default(),
                0,
                String::new(),
                "",
                "",
            ));
        }
        let prompt = intent.prompt.to_string();
        if prompt.chars().count() > self.cfg.max_input_chars || prompt.trim().is_empty() {
            return Ok(err(
                self,
                wire::reason::INVALID_INPUT,
                "RC_INVALID_INPUT",
                Default::default(),
                0,
                String::new(),
                "",
                "",
            ));
        }

        let system = policy::render_system_prompt();
        let out = match self.provider.classify(&system, &prompt).await {
            Ok(o) => o,
            Err(e) => {
                return Ok(err(
                    self,
                    e.reason_code(),
                    e.code(),
                    Default::default(),
                    0,
                    String::new(),
                    "",
                    "",
                ));
            }
        };
        let resp_hash = hex(Sha256::digest(out.json_text.as_bytes()));
        let q12 = match Q12Decision::from_json_str(&out.json_text) {
            Ok(q) => q,
            Err(_) => {
                return Ok(err(
                    self,
                    wire::reason::OUTPUT_INVALID,
                    "RC_SCHEMA_MISMATCH",
                    out.usage,
                    0,
                    resp_hash,
                    &out.provider_request_id,
                    &out.model_reported,
                ));
            }
        };
        // Warnings de política (LOW_COST × urgency 2) não bloqueiam: são
        // registados, conforme a política vigente (quarentena, não rejeição).
        if q12.qos_profile == "QI_LOW_COST" && q12.urgency == 2 {
            tracing::warn!(
                request_id = %request_id,
                "warning POLICY_V7: low_cost_high_urgency_conflict (não bloqueante)"
            );
        }
        let calibration = match self.cfg.mode {
            Mode::Shadow => String::new(),
            Mode::Active => self.cfg.calibration_revision.clone(),
        };
        let model = if out.model_reported.is_empty() {
            self.cfg.model_requested.clone()
        } else {
            out.model_reported.clone()
        };
        let decision = wire::ok_decision(intent, &q12, &model, &calibration, now);
        self.emit_audit(
            intent,
            "DECIDED",
            "RC_NONE",
            started,
            &model,
            out.usage,
            0,
            resp_hash,
            &out.provider_request_id,
        );
        Ok(Outcome::Decided(Box::new(decision)))
    }

    /// Conveniência com relógio real.
    pub async fn process_intent(
        &self,
        intent: &WorkflowIntent,
    ) -> Result<Outcome, crate::audit::Io> {
        self.process_intent_at(intent, now_ns()).await
    }
}

/// Classifica os erros do provider para testes de mapeamento.
pub fn reason_name(code: i32) -> &'static str {
    match code {
        0 => "RC_NONE",
        1 => "RC_INVALID_INPUT",
        2 => "RC_MODEL_UNAVAILABLE",
        3 => "RC_TIMEOUT",
        4 => "RC_SCHEMA_MISMATCH",
        5 => "RC_POLICY_DENIED",
        7 => "RC_EXPIRED",
        9 => "RC_OVERLOADED",
        12 => "RC_OUTPUT_INVALID",
        _ => "RC_IN_DOUBT",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::AuditSink;
    use crate::provider::{MockProvider, ProviderError};

    fn intent() -> WorkflowIntent {
        crate::wire::test_intent()
    }

    fn q12() -> Q12Decision {
        Q12Decision {
            qos_profile: "QI_BALANCED".into(),
            needs_planning: false,
            complexity: 1,
            urgency: 1,
            cap__rust_refactor: false,
            cap__python_refactor: false,
            cap__unit_testing: false,
            cap__security_audit: false,
            cap__code_review: false,
            cap__research: false,
            cap__summarization: false,
            cap__translation: false,
        }
    }

    #[tokio::test]
    async fn mock_decision_accepted_and_duplicate_abstains() {
        let r = DecisionRouter::new(
            RouterConfig::default(),
            MockProvider::new(q12()),
            AuditSink::disabled(),
        );
        let i = intent();
        let o = r.process_intent_at(&i, 5_000).await.unwrap();
        assert!(matches!(o, Outcome::Decided(_)));
        let o2 = r.process_intent_at(&i, 5_000).await.unwrap();
        assert_eq!(o2, Outcome::Abstained(AbstainReason::Duplicate));
    }

    #[tokio::test]
    async fn provider_timeout_becomes_typed_error_decision() {
        let r = DecisionRouter::new(
            RouterConfig::default(),
            MockProvider::failing(ProviderError::Timeout(30_000)),
            AuditSink::disabled(),
        );
        let o = r.process_intent_at(&intent(), 5_000).await.unwrap();
        match o {
            Outcome::ErrorDecision(d) => {
                assert_eq!(d.decision_status, 1);
                assert_eq!(d.reason_code, wire::reason::TIMEOUT);
            }
            other => panic!("esperava ErrorDecision, veio {other:?}"),
        }
    }

    #[tokio::test]
    async fn wrong_questions_revision_is_schema_mismatch_not_ok() {
        let r = DecisionRouter::new(
            RouterConfig::default(),
            MockProvider::new(q12()),
            AuditSink::disabled(),
        );
        let mut i = intent();
        i.questions_revision = 1;
        let o = r.process_intent_at(&i, 5_000).await.unwrap();
        match o {
            Outcome::ErrorDecision(d) => {
                assert_eq!(d.reason_code, wire::reason::SCHEMA_MISMATCH)
            }
            other => panic!("esperava schema mismatch, veio {other:?}"),
        }
    }

    #[tokio::test]
    async fn expired_intent_abstains_without_calling_provider() {
        let p = MockProvider::new(q12());
        let calls = p.calls.clone();
        let r = DecisionRouter::new(RouterConfig::default(), p, AuditSink::disabled());
        let o = r
            .process_intent_at(&intent(), 2_000_000_000_000)
            .await
            .unwrap();
        assert_eq!(o, Outcome::Abstained(AbstainReason::Expired));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    }
}
