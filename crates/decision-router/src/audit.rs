//! Audit JSONL estruturado (REQ-FR-009/010). Nunca contém segredo nem, por
//! padrão, o texto do prompt — só `prompt_hash`.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::sync::Mutex;

use crate::policy::hex;

/// Um evento de decisão (uma linha JSONL).
#[derive(Debug, Clone, Serialize)]
pub struct AuditEvent {
    pub timestamp_utc: String,
    pub intent_id: String,
    pub request_id: String,
    pub workflow_id: String,
    pub model_requested: String,
    pub model_reported: String,
    pub policy_sha256: String,
    pub schema_sha256: String,
    pub questions_revision: u32,
    pub questions_digest: String,
    pub prompt_hash: String,
    pub latency_ms: u64,
    pub status: String,
    pub reason_code: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
    pub cost_usd_micro: u64,
    pub response_hash: String,
    pub provider_request_id: String,
    pub shadow_only: bool,
}

/// Hash do prompt (nunca o texto) para o audit.
pub fn prompt_hash(prompt: &str) -> String {
    hex(Sha256::digest(prompt.as_bytes()))
}

/// Sink JSONL append-only; erros de escrita propagam (nunca silenciosos).
pub struct AuditSink {
    inner: Mutex<Option<std::fs::File>>,
    path: Option<std::path::PathBuf>,
}

impl AuditSink {
    /// Sem arquivo: eventos só vão para `tracing`.
    pub fn disabled() -> Self {
        Self {
            inner: Mutex::new(None),
            path: None,
        }
    }

    pub fn open(path: &std::path::Path) -> Result<Self, AuditError> {
        let f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| Io(e.to_string()))?;
        Ok(Self {
            inner: Mutex::new(Some(f)),
            path: Some(path.to_path_buf()),
        })
    }

    pub fn record(&self, ev: &AuditEvent) -> Result<(), AuditError> {
        let line = serde_json::to_string(ev).map_err(|e| Io(e.to_string()))?;
        tracing::info!(target: "decision_router_audit", "{line}");
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(f) = guard.as_mut() {
            writeln!(f, "{line}").map_err(|e| Io(e.to_string()))?;
            f.flush().map_err(|e| Io(e.to_string()))?;
        }
        Ok(())
    }

    pub fn path(&self) -> Option<&std::path::Path> {
        self.path.as_deref()
    }
}

/// Falha de audit (visível ao chamador — decisão sem audit não é silenciosa).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("falha de audit: {0}")]
pub struct Io(pub String);
type AuditError = Io;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_event_serializes_without_secret_fields() {
        let ev = AuditEvent {
            timestamp_utc: "2026-12-08T00:00:00Z".into(),
            intent_id: "req-1".into(),
            request_id: "req-1".into(),
            workflow_id: "wf-1".into(),
            model_requested: "gpt-6-luna".into(),
            model_reported: "gpt-6-luna".into(),
            policy_sha256: "a".repeat(64),
            schema_sha256: "b".repeat(64),
            questions_revision: 2,
            questions_digest: "c".repeat(64),
            prompt_hash: prompt_hash("texto sensível"),
            latency_ms: 10,
            status: "DECIDED".into(),
            reason_code: "RC_NONE".into(),
            input_tokens: 100,
            output_tokens: 20,
            cached_tokens: 0,
            cost_usd_micro: 20,
            response_hash: "d".repeat(64),
            provider_request_id: "resp_1".into(),
            shadow_only: true,
        };
        let s = serde_json::to_string(&ev).unwrap();
        assert!(!s.contains("texto sensível"));
        assert!(!s.to_lowercase().contains("api_key"));
        assert!(!s.contains("Authorization"));
    }
}
