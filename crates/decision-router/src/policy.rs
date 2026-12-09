//! POLICY_V7 + QUESTIONS_V2 em Rust (REQ-FR-007, M3).
//!
//! Fonte histórica (somente leitura, nunca executada em runtime):
//! `_dataset_builds/unified_candidate_v5/scripts/policy_v7.py` e
//! `workers/laya-worker/src/laya_worker/questions.py`. Os textos abaixo são
//! transcrição byte a byte; o digest é a prova executável da paridade.

use crate::contract::{CAPABILITIES, QOS_PROFILES};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

/// Pin esperado de `questions_digest(2)` (prompt mestre §2). Se o teste
/// falhar, a serialização canónica divergiu do Python — fail-fast, não ajustar.
pub const EXPECTED_QUESTIONS_DIGEST_V2: &str =
    "3f8d8974f77130ce58899bdf98ce33d5ef41753022bb455cfaa8cca7418ad35a";

/// Texto canónico da política (`POLICY_V7_TEXT`, policy_v7.py:46-73).
pub const POLICY_V7_TEXT: &str = "Labeling Policy v7 (read the request text ALONE; extract verbatim evidence BEFORE deciding):
- qos_profile (5 mutually exclusive classes):
  * QI_CRITICAL: ONLY if the text states a CONCRETE failure consequence (production outage, SLA breach, financial/revenue loss, data loss, regulatory fine, or physical/clinical safety risk). Rhetorical emergency words ('urgent!', 'asap') or ordinary deadlines WITHOUT a stated failure consequence = NOT QI_CRITICAL (use QI_BALANCED + urgency).
  * QI_STREAM_LIKE: ONLY if the user explicitly asks to RECEIVE usable partial outputs incrementally as each piece finishes ('send each verified batch as soon as ready', 'stream each translated section as you go'). Progress bars, internal parallelism, internal streaming, or one consolidated result at the end = NOT QI_STREAM_LIKE.
  * QI_LOW_COST: explicit priority on cheapest tier, idle/off-peak capacity, or budget-capped batch processing over speed or polish.
  * QI_FAILOVER: explicit requirement to survive provider/node/service outages via fallback routes, retries with backoff, standby providers, or degraded-mode continuity.
  * QI_BALANCED: routine one-shot deliverable with balanced latency and resource use (including requests with normal intermediate deadlines that state no concrete failure harm).
- needs_planning (boolean):
  * true ONLY when the request requires multiple DEPENDENT subtasks where one output feeds the next or ordered artifacts must be produced in sequence.
  * Enumerations of independent items of the same kind = false. One single long atomic task = false.
- complexity (0..3 — DIFFICULTY, uncertainty, and technical risk; NEVER text length or step count):
  * 0: one trivial atomic operation (simple lookup, direct short translation/summary, trivial single edit).
  * 1: bounded routine work with obvious, well-understood steps — EVEN IF MANY (a 6-8 step trivial checklist = 1).
  * 2: real design trade-offs, cross-system dependencies, race conditions, data-integrity risk, security/cryptographic analysis, deep debugging, or genuine technical uncertainty (can be a short 2-3 sentence request).
  * 3: project-level multi-phase architectural overhaul or migration requiring validation gates, cross-team coordination, and an explicit rollback/revert plan.
- urgency (0..2 — TEMPORAL evidence in the text alone):
  * 0: NO concrete deadline and NO live incident. Rhetorical speed words ('quick question', 'asap if convenient', 'é urgente!' without deadline or active outage) = 0.
  * 1: concrete intermediate deadline tied to THIS request (by Friday, in 2 days, this sprint, before Thursday's demo/audit).
  * 2: active live incident happening RIGHT NOW (production down, users blocked now, minutes matter).
- caps (8 independent operational booleans — mark true ONLY if the request operationally REQUIRES doing that work; ignore mere mentions, essays/explanations, or already completed work):
  * rust_refactor: restructure EXISTING Rust code (split module, lifetimes, traits, remove unsafe). Brand-new Rust code from scratch = false.
  * python_refactor: restructure EXISTING Python code (split monolith, legacy cleanup, typing migration). Brand-new Python code from scratch = false.
  * unit_testing: write automated unit or regression tests for EXISTING code. Explaining/discussing testing strategy = false.
  * security_audit: review EXISTING code/config/architecture for vulnerabilities, authz flaws, secrets, compliance, or safety.
  * code_review: review EXISTING code/PR for quality, readability, maintainability, or non-security bugs (pure security focus belongs to security_audit).
  * research: investigate options, survey sources/state-of-the-art, or compare evidence to produce a recommendation.
  * summarization: condense an EXISTING long document, log, thread, or report into a summary or executive digest.
  * translation: translate EXISTING text or documentation between human languages.";

/// SHA-256 do texto da política (`policy_sha256()`).
pub fn policy_sha256() -> String {
    hex(Sha256::digest(POLICY_V7_TEXT.as_bytes()))
}

pub(crate) fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

const QOS_CRITERIA_V2: [(&str, &str); 5] = [
    ("QI_BALANCED", "routine one-shot deliverable with balanced latency and resource use; deadlines without concrete outage, SLA, financial, or safety harm belong here"),
    ("QI_CRITICAL", "explicit concrete failure consequence (production outage, SLA breach, revenue or data loss, regulatory fine, safety risk); rhetorical emergency words alone do NOT qualify"),
    ("QI_STREAM_LIKE", "user explicitly asks to receive usable partial outputs incrementally as each piece completes; progress bars or internal parallelism with one final deliverable do NOT qualify"),
    ("QI_LOW_COST", "explicit priority on cheapest tier, idle/off-peak capacity, or budget-capped batch execution over speed"),
    ("QI_FAILOVER", "explicit continuity requirement through provider or node outages (fallback route, retries with backoff, degraded-mode survival)"),
];

const COMPLEXITY_CRITERIA_V2: [&str; 4] = [
    "0: trivial atomic task",
    "1: bounded routine work with obvious steps (even a multi-item trivial checklist)",
    "2: real design trade-offs, cross-system dependencies, race conditions, data-integrity risk, or deep debugging",
    "3: multi-phase architectural/migration project requiring validation gates and rollback plan",
];

const URGENCY_CRITERIA_V2: [&str; 3] = [
    "0: no real deadline (rhetorical speed words like 'quick'/'asap if convenient' = 0)",
    "1: concrete intermediate deadline for this request (days, this week, sprint, scheduled event)",
    "2: active live incident, production down, or users blocked right now (minutes matter)",
];

const CAPABILITY_INSTRUCTIONS_V2: [(&str, &str); 8] = [
    ("rust_refactor", "Does this request require restructuring EXISTING Rust code (splitting modules, lifetimes, traits, removing unsafe)? Writing brand-new Rust code from scratch = No."),
    ("python_refactor", "Does this request require restructuring EXISTING Python code (legacy cleanup, typing migration, splitting monolith)? Writing brand-new Python features from scratch = No."),
    ("unit_testing", "Does this request require writing automated unit or regression tests for EXISTING code? Merely discussing or explaining testing strategy = No."),
    ("security_audit", "Does this request require reviewing EXISTING code, config, or architecture for security vulnerabilities, authz flaws, compliance, or safety? Quality review without security focus = No."),
    ("code_review", "Does this request require reviewing EXISTING code or a PR for readability, maintainability, design coherence, or non-security bugs? Pure security audits belong to security_audit."),
    ("research", "Does this request require investigating options, surveying sources or state-of-the-art, or comparing evidence to produce a recommendation?"),
    ("summarization", "Does this request require condensing an EXISTING long document, log, thread, or report into a summary or executive digest?"),
    ("translation", "Does this request require translating EXISTING text or documentation from one human language to another?"),
];

/// Bloco Q12 da revisão 2, campo a campo igual a `q12_for_revision(2)`.
pub fn q12_v2() -> Value {
    let mut criteria = Map::new();
    for (k, v) in QOS_CRITERIA_V2 {
        criteria.insert(k.to_string(), Value::String(v.to_string()));
    }
    let mut q = Map::new();
    q.insert(
        "qos_profile".into(),
        json!({"type": "choice", "instructions": "Which QoS objective best fits this workload based ONLY on explicit evidence in the request?", "criteria": Value::Object(criteria)}),
    );
    q.insert(
        "needs_planning".into(),
        json!({"type": "noul", "instructions": "Does the request require multiple DEPENDENT subtasks where one output feeds the next or ordered artifacts must be produced sequentially? Enumerations of independent items or one single long task = No."}),
    );
    q.insert(
        "complexity".into(),
        json!({"type": "score", "instructions": "Judge technical DIFFICULTY, uncertainty, and risk (NOT text length or count of trivial checklist items).", "criteria": COMPLEXITY_CRITERIA_V2}),
    );
    q.insert(
        "urgency".into(),
        json!({"type": "noul", "instructions": "Judge TEMPORAL urgency from explicit deadline or live-incident evidence in the request alone.", "criteria": URGENCY_CRITERIA_V2}),
    );
    // Nota: urgency em QUESTIONS_V2 é "score"; corrigido abaixo em q12_v2_typed.
    q12_v2_fix(q)
}

fn q12_v2_fix(mut q: Map<String, Value>) -> Value {
    if let Some(u) = q.get_mut("urgency") {
        u["type"] = json!("score");
    }
    for (cap, instr) in CAPABILITY_INSTRUCTIONS_V2 {
        q.insert(
            format!("cap__{cap}"),
            json!({"type": "noul", "instructions": instr}),
        );
    }
    Value::Object(q)
}

/// Serialização idêntica a `json.dumps(..., sort_keys=True,
/// ensure_ascii=False)` do Python: chaves ordenadas recursivamente,
/// separadores `, ` e `: `, UTF-8 sem escape ASCII.
pub fn python_json_dumps(v: &Value) -> String {
    let mut out = String::new();
    write_python_json(v, &mut out);
    out
}

fn write_python_json(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => write_python_string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_python_json(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_python_string(k, out);
                out.push_str(": ");
                write_python_json(&map[*k], out);
            }
            out.push('}');
        }
    }
}

fn write_python_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `questions_digest(2)` do Python.
pub fn questions_digest_v2() -> String {
    hex(Sha256::digest(python_json_dumps(&q12_v2()).as_bytes()))
}

/// Prompt de sistema determinístico: política verbatim + instrução de saída.
/// O texto do usuário NUNCA é interpolado aqui (vai como dado não confiável).
pub fn render_system_prompt() -> String {
    format!(
        "{POLICY_V7_TEXT}\n\nYou are a strict classifier. Answer with exactly one JSON object matching the provided JSON Schema: the 12 axes (qos_profile, needs_planning, complexity, urgency, and the 8 independent cap__* booleans). complexity in the output must be 1, 2 or 3 (use 1 for trivial atomic work). Do not add fields, explanations or evidence."
    )
}

/// Invariantes mandatórias de `verify_policy_q12_invariants` (fail-fast).
pub fn verify_invariants() -> Vec<(&'static str, bool)> {
    let q = q12_v2();
    let obj = q.as_object().expect("q12 object");
    let mut expected: Vec<String> = vec![
        "qos_profile".into(),
        "needs_planning".into(),
        "complexity".into(),
        "urgency".into(),
    ];
    expected.extend(CAPABILITIES.iter().map(|c| format!("cap__{c}")));
    let crit = |p: &str, c: &str| -> bool {
        q["qos_profile"]["criteria"][c]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .contains(p)
    };
    vec![
        (
            "has_exactly_12_keys",
            obj.len() == 12 && expected.iter().all(|k| obj.contains_key(k)),
        ),
        (
            "qos_order_matches",
            QOS_CRITERIA_V2.map(|(k, _)| k) == QOS_PROFILES,
        ),
        (
            "critical_requires_concrete_harm",
            crit("concrete failure consequence", "QI_CRITICAL"),
        ),
        (
            "balanced_absorbs_noncritical_deadlines",
            crit("deadlines without concrete", "QI_BALANCED"),
        ),
        (
            "stream_excludes_progress_bar",
            crit("progress bars", "QI_STREAM_LIKE"),
        ),
        (
            "complexity_is_difficulty_not_length",
            q["complexity"]["instructions"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .contains("difficulty")
                && q["complexity"]["instructions"]
                    .as_str()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains("not text length")
                && q["complexity"]["criteria"].as_array().map(|a| a.len()) == Some(4),
        ),
        (
            "urgency_avoids_normal_default_bias",
            !URGENCY_CRITERIA_V2
                .join(" ")
                .to_lowercase()
                .contains("normal")
                && URGENCY_CRITERIA_V2[0]
                    .to_lowercase()
                    .contains("no real deadline")
                && URGENCY_CRITERIA_V2.len() == 3,
        ),
        (
            "planning_excludes_independent_lists",
            q["needs_planning"]["instructions"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .contains("independent"),
        ),
        (
            "refactor_caps_require_existing_code",
            q["cap__rust_refactor"]["instructions"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .contains("existing rust")
                && q["cap__python_refactor"]["instructions"]
                    .as_str()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains("existing python"),
        ),
        (
            "security_vs_code_review_separated",
            q["cap__security_audit"]["instructions"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .contains("without security focus")
                && q["cap__code_review"]["instructions"]
                    .as_str()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains("security_audit"),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_digest_v2_matches_pin() {
        assert_eq!(questions_digest_v2(), EXPECTED_QUESTIONS_DIGEST_V2);
    }

    #[test]
    fn all_policy_invariants_pass() {
        let checks = verify_invariants();
        assert_eq!(checks.len(), 10);
        for (name, ok) in &checks {
            assert!(ok, "invariante falhou: {name}");
        }
    }

    #[test]
    fn policy_sha_is_stable_hex64() {
        let h = policy_sha256();
        assert_eq!(h.len(), 64);
        assert_eq!(h, policy_sha256());
    }

    #[test]
    fn q12_has_exactly_the_12_keys() {
        let q = q12_v2();
        let obj = q.as_object().unwrap();
        assert_eq!(obj.len(), 12);
        for c in CAPABILITIES {
            assert!(obj.contains_key(&format!("cap__{c}")), "falta cap__{c}");
        }
    }

    #[test]
    fn python_dumps_uses_python_separators_and_sorting() {
        let v = json!({"b": 1, "a": [1, 2], "c": "é"});
        assert_eq!(python_json_dumps(&v), r#"{"a": [1, 2], "b": 1, "c": "é"}"#);
    }
}
