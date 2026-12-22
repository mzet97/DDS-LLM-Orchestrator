//! Schema de telemetria padronizada (SDD §29 / REQ-TELEM-001, gate ER22).
//!
//! O emissor atual (`engine_cloud::record_telemetry`) escreve uma linha JSONL
//! por inferência com allowlist própria. Este módulo declara o **schema
//! canônico** do SDD §29, o mapa de alias do emissor e um validador que
//! rejeita campo desconhecido, campo proibido (segredo/credencial) e tipo
//! numérico inválido.
//!
//! Nada aqui altera o que é emitido: o validador serve ao teste de
//! conformidade e a quem consolida o manifesto de campanha.

use serde_json::Value;
use thiserror::Error;

/// Campos canônicos do SDD §29 (REQ-TELEM-001), na ordem do plano de dados.
pub const SDD29_FIELDS: &[&str] = &[
    "campaign_id",
    "experiment_id",
    "benchmark_id",
    "benchmark_case_id",
    "run_id",
    "framework",
    "framework_version",
    "git_commit",
    "dataset_revision",
    "workflow_id",
    "task_id",
    "node_id",
    "agent_id",
    "request_id",
    "generation_id",
    "attempt_id",
    "trace_id",
    "requested_model",
    "resolved_model",
    "provider",
    "endpoint",
    "catalog_revision",
    "prompt_hash",
    "execution_plan_hash",
    "input_tokens",
    "output_tokens",
    "reasoning_tokens",
    "cached_tokens",
    "cost_micro_usd",
    "cost_status",
    "start_time",
    "end_time",
    "duration",
    "ttft",
    "itl",
    "queue_time",
    "claim_time",
    "coordination_time",
    "retry_count",
    "finish_reason",
    "status",
    "error_class",
];

/// Alias do emissor atual → campo canônico do §29.
pub const EMITTER_ALIASES: &[(&str, &str)] = &[
    ("model_resolved", "resolved_model"),
    ("prompt_tokens", "input_tokens"),
    ("completion_tokens", "output_tokens"),
    ("cost_microusd", "cost_micro_usd"),
    ("ttft_ms", "ttft"),
    ("total_ms", "duration"),
    ("itl_max_us", "itl"),
    ("itl_mean_us", "itl"),
];

/// Campos que o emissor acrescenta fora do §29 (documentados e permitidos).
pub const EMITTER_EXTRA_FIELDS: &[&str] = &["event", "source", "ts_unix_ns", "chunks", "failure"];

/// Campos que, quando presentes, precisam ser numéricos.
pub const NUMERIC_FIELDS: &[&str] = &[
    "input_tokens",
    "output_tokens",
    "reasoning_tokens",
    "cached_tokens",
    "cost_micro_usd",
    "start_time",
    "end_time",
    "duration",
    "ttft",
    "itl",
    "queue_time",
    "claim_time",
    "coordination_time",
    "retry_count",
    "prompt_tokens",
    "completion_tokens",
    "cost_microusd",
    "ttft_ms",
    "total_ms",
    "itl_max_us",
    "itl_mean_us",
    "chunks",
    "ts_unix_ns",
];

/// Padrões de nome que nunca podem aparecer (allowlist de segredo).
const FORBIDDEN_PATTERNS: &[&str] = &[
    "api_key",
    "apikey",
    "secret",
    "password",
    "credential",
    "authorization",
    "bearer",
    "access_token",
    "auth_token",
    "private_key",
];

/// Violação do schema de telemetria.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TelemetryError {
    /// A linha não é um objeto JSON.
    #[error("linha de telemetria nao e um objeto JSON")]
    NotAnObject,
    /// Campo fora do §29, dos alias do emissor e dos extras documentados.
    #[error("campo desconhecido: {0}")]
    UnknownField(String),
    /// Campo que carregaria segredo ou credencial.
    #[error("campo proibido (segredo/credencial): {0}")]
    ForbiddenField(String),
    /// Campo numérico com valor não numérico.
    #[error("campo {0} deveria ser numerico")]
    NotNumeric(String),
}

/// Nome canônico do §29 para um alias do emissor (ou o próprio nome).
pub fn canonical_field(name: &str) -> Option<&'static str> {
    if let Some((_, canonical)) = EMITTER_ALIASES.iter().find(|(alias, _)| *alias == name) {
        return Some(canonical);
    }
    SDD29_FIELDS.iter().copied().find(|field| *field == name)
}

/// `true` quando o nome do campo carregaria segredo ou credencial.
pub fn is_forbidden(name: &str) -> bool {
    let lowered = name.to_ascii_lowercase();
    FORBIDDEN_PATTERNS
        .iter()
        .any(|pattern| lowered.contains(pattern))
}

/// Valida uma linha de telemetria contra o schema do §29.
///
/// Regras: objeto JSON; nenhum campo proibido; todo campo conhecido
/// (canônico, alias do emissor ou extra documentado); campos numéricos com
/// valor numérico (ou nulo, quando o emissor ainda não os preenche).
pub fn validate_line(value: &Value) -> Result<(), TelemetryError> {
    let object = value.as_object().ok_or(TelemetryError::NotAnObject)?;
    for (key, field_value) in object {
        if is_forbidden(key) {
            return Err(TelemetryError::ForbiddenField(key.clone()));
        }
        let known = SDD29_FIELDS.contains(&key.as_str())
            || EMITTER_ALIASES.iter().any(|(alias, _)| alias == key)
            || EMITTER_EXTRA_FIELDS.contains(&key.as_str());
        if !known {
            return Err(TelemetryError::UnknownField(key.clone()));
        }
        if NUMERIC_FIELDS.contains(&key.as_str())
            && !field_value.is_number()
            && !field_value.is_null()
        {
            return Err(TelemetryError::NotNumeric(key.clone()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Linha exatamente como `engine_cloud::record_telemetry` emite hoje.
    fn emitter_line() -> Value {
        json!({
            "event": "cloud_inference",
            "source": "agent",
            "ts_unix_ns": 1_700_000_000_000_000_000u64,
            "request_id": "req-1",
            "generation_id": "gen-1",
            "model_resolved": "z-ai/glm-5.3",
            "prompt_tokens": 10,
            "completion_tokens": 5,
            "cost_microusd": 0,
            "ttft_ms": 12,
            "total_ms": 40,
            "itl_max_us": 900,
            "itl_mean_us": 450,
            "chunks": 3,
            "failure": null,
        })
    }

    #[test]
    fn emitter_line_is_valid() {
        assert_eq!(validate_line(&emitter_line()), Ok(()));
    }

    #[test]
    fn canonical_line_is_valid() {
        let line = json!({
            "campaign_id": "c1",
            "run_id": "r1",
            "request_id": "req-1",
            "generation_id": "gen-1",
            "resolved_model": "z-ai/glm-5.3",
            "input_tokens": 10,
            "output_tokens": 5,
            "cost_micro_usd": 0,
            "ttft": 12,
            "duration": 40,
            "status": "ok",
        });
        assert_eq!(validate_line(&line), Ok(()));
    }

    #[test]
    fn unknown_field_is_rejected() {
        let mut line = emitter_line();
        line["campo_inventado"] = json!(1);
        assert_eq!(
            validate_line(&line),
            Err(TelemetryError::UnknownField("campo_inventado".into()))
        );
    }

    #[test]
    fn forbidden_field_is_rejected() {
        let mut line = emitter_line();
        line["api_key"] = json!("segredo");
        assert_eq!(
            validate_line(&line),
            Err(TelemetryError::ForbiddenField("api_key".into()))
        );
    }

    #[test]
    fn non_object_is_rejected() {
        assert_eq!(
            validate_line(&json!([1, 2])),
            Err(TelemetryError::NotAnObject)
        );
    }

    #[test]
    fn numeric_field_with_text_is_rejected() {
        let mut line = emitter_line();
        line["ttft_ms"] = json!("rapido");
        assert_eq!(
            validate_line(&line),
            Err(TelemetryError::NotNumeric("ttft_ms".into()))
        );
    }

    #[test]
    fn aliases_map_to_canonical_fields() {
        assert_eq!(canonical_field("prompt_tokens"), Some("input_tokens"));
        assert_eq!(canonical_field("cost_microusd"), Some("cost_micro_usd"));
        assert_eq!(canonical_field("model_resolved"), Some("resolved_model"));
        assert_eq!(canonical_field("request_id"), Some("request_id"));
        assert_eq!(canonical_field("nao_existe"), None);
    }

    #[test]
    fn sdd29_fields_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for field in SDD29_FIELDS {
            assert!(seen.insert(field), "campo duplicado: {field}");
        }
    }
}
