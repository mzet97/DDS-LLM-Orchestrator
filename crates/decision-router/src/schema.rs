//! JSON Schema estrito dos Structured Outputs (REQ-FR-003).
//!
//! Objeto (nunca string) embutido em `text.format.schema` do request.
//! Todas as 12 chaves obrigatórias, `additionalProperties: false`, enums
//! exatos; capabilities como booleanos individuais (nunca `caps_agg`).

use serde_json::{json, Value};

/// Nome do schema na Responses API.
pub const SCHEMA_NAME: &str = "dds_workflow_decision_q12_v2";

/// Schema JSON (objeto) da decisão Q12 v2.
pub fn q12_json_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": [
            "qos_profile", "needs_planning", "complexity", "urgency",
            "cap__rust_refactor", "cap__python_refactor", "cap__unit_testing",
            "cap__security_audit", "cap__code_review", "cap__research",
            "cap__summarization", "cap__translation"
        ],
        "properties": {
            "qos_profile": {
                "type": "string",
                "enum": ["QI_BALANCED", "QI_CRITICAL", "QI_STREAM_LIKE", "QI_LOW_COST", "QI_FAILOVER"]
            },
            "needs_planning": {"type": "boolean"},
            "complexity": {"type": "integer", "enum": [1, 2, 3]},
            "urgency": {"type": "integer", "enum": [0, 1, 2]},
            "cap__rust_refactor": {"type": "boolean"},
            "cap__python_refactor": {"type": "boolean"},
            "cap__unit_testing": {"type": "boolean"},
            "cap__security_audit": {"type": "boolean"},
            "cap__code_review": {"type": "boolean"},
            "cap__research": {"type": "boolean"},
            "cap__summarization": {"type": "boolean"},
            "cap__translation": {"type": "boolean"}
        }
    })
}

/// SHA-256 do schema serializado (compacto) — vai no audit.
pub fn schema_sha256() -> String {
    use sha2::{Digest, Sha256};
    crate::policy::hex(Sha256::digest(
        serde_json::to_string(&q12_json_schema())
            .expect("schema serializável")
            .as_bytes(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_is_strict_object_with_12_required() {
        let s = q12_json_schema();
        assert_eq!(s["type"], "object");
        assert_eq!(s["additionalProperties"], false);
        let req = s["required"].as_array().unwrap();
        assert_eq!(req.len(), 12);
        let props = s["properties"].as_object().unwrap();
        assert_eq!(props.len(), 12);
        assert!(!props.contains_key("caps_agg"));
        assert!(!props.contains_key("confidence"));
    }

    #[test]
    fn schema_enums_are_exact() {
        let s = q12_json_schema();
        assert_eq!(s["properties"]["complexity"]["enum"], json!([1, 2, 3]));
        assert_eq!(s["properties"]["urgency"]["enum"], json!([0, 1, 2]));
        assert_eq!(
            s["properties"]["qos_profile"]["enum"]
                .as_array()
                .unwrap()
                .len(),
            5
        );
    }
}
