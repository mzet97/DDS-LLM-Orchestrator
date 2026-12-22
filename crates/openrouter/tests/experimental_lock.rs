//! Verifica o lockfile experimental gerado pela ferramenta de descoberta
//! (`specs/experimental-readiness/tools/discover_models.py`).
//!
//! Prova que a canonicalizacao do hash em Python bate com
//! `ExperimentalLockfile::compute_hash` em Rust. O teste é ignorado quando o
//! arquivo ainda não existe (o lockfile é artefato de evidence/).

use openrouter::ExperimentalLockfile;

#[test]
fn experimental_lockfile_evidence_verifies_when_present() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../specs/experimental-readiness/evidence/experimental_lock.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        eprintln!("lockfile ausente ({}); teste ignorado", path.display());
        return;
    };
    let lock: ExperimentalLockfile = serde_json::from_str(&text).expect("lockfile valido");
    lock.verify().expect("lockfile integro");
    // M5: endpoints fixados existem entre os descobertos e sem fallback.
    lock.validate_pinned().expect("endpoints fixados validos");

    // O catálogo do lockfile é o do repositório: sem fallback entre modelos.
    assert!(!lock.allow_model_fallback);
    assert!(!lock.allow_cross_tier_fallback);
    // Todo papel tem endpoint fixado, provedor e política sem fallback.
    assert!(lock.entries.iter().all(|e| e.pinned_endpoint_tag.is_some()));
    assert!(lock
        .entries
        .iter()
        .all(|e| e.fallback_policy.as_deref() == Some("no-fallback")));
    assert!(lock.entries.iter().all(|e| e.selection_rationale.is_some()));
    // Todo papel do catálogo está presente.
    for role in [
        "planner",
        "tier.low",
        "tier.medium",
        "tier.advanced",
        "tier.ultra",
    ] {
        assert!(
            lock.entries.iter().any(|e| e.role == role),
            "papel ausente: {role}"
        );
    }
}
