//! Contrato cruzado do ledger: banco criado pelo lado PYTHON, lido pelo Rust.
//!
//! A evidência é gerada por
//! `baselines/py/tools/ledger_contract_evidence.py`; o teste é ignorado quando
//! o arquivo não existe.

use openrouter::Ledger;

#[test]
fn python_created_ledger_is_readable_by_rust_with_the_same_invariant() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../specs/experimental-readiness/evidence/ledger_python_contract.db");
    let Ok(_) = std::fs::metadata(&path) else {
        eprintln!("evidencia ausente ({}); teste ignorado", path.display());
        return;
    };
    let ledger = Ledger::open(&path).expect("abre o banco criado pelo Python");
    let st = ledger.status("contrato").expect("campanha");
    assert_eq!(st.authorized_micro_usd, 1_000);
    assert_eq!(st.confirmed_micro_usd, 250);
    assert_eq!(st.outstanding_micro_usd, 0);
    assert!(st.confirmed_micro_usd + st.outstanding_micro_usd <= st.authorized_micro_usd);
}
