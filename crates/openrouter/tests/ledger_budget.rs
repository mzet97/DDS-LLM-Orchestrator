//! Budget ligado ao ledger da campanha (REQ-FINOPS-001..004).

use openrouter::{Budget, Ledger, LedgerConfig};

fn temp_db(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ledger-budget-{tag}-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("campaign.db");
    let _ = std::fs::remove_file(&path);
    path
}

fn cfg(path: &std::path::Path) -> LedgerConfig {
    LedgerConfig {
        path: path.to_path_buf(),
        campaign_id: "c1".into(),
        profile: "development".into(),
        process_id: format!("p{}", std::process::id()),
        holder: "agente-teste".into(),
        framework: "dds".into(),
    }
}

fn seed(path: &std::path::Path, authorized: u64) {
    let mut l = Ledger::open(path).expect("abre ledger");
    l.create_campaign("c1", authorized).unwrap();
    l.authorize("c1", "development", authorized, "autor")
        .unwrap();
}

#[test]
fn ledger_backed_budget_reserves_and_reconciles() {
    let path = temp_db("ok");
    seed(&path, 1_000);
    let budget = Budget::with_ledger(500, cfg(&path)).expect("budget com ledger");

    budget.try_reserve(200).expect("reserva");
    let st = budget.ledger_status().unwrap().unwrap();
    assert_eq!(st.outstanding_micro_usd, 200);
    assert_eq!(st.confirmed_micro_usd, 0);

    budget.settle(200, Some(120));
    let st = budget.ledger_status().unwrap().unwrap();
    assert_eq!(st.confirmed_micro_usd, 120);
    assert_eq!(st.outstanding_micro_usd, 0);
    assert_eq!(st.remaining_micro_usd(), 880);
}

#[test]
fn ledger_refuses_reservation_above_the_campaign_budget() {
    let path = temp_db("over");
    seed(&path, 300);
    // teto local folgado: quem recusa é o LEDGER (autoritativo)
    let budget = Budget::with_ledger(1_000, cfg(&path)).expect("budget com ledger");
    let err = budget.try_reserve(400).unwrap_err();
    assert_eq!(err.code(), "RC_LEDGER");
    // nada foi reservado localmente
    assert_eq!(budget.reserved_micro(), 0);
}

#[test]
fn unknown_cost_keeps_the_reservation_outstanding() {
    let path = temp_db("unknown");
    seed(&path, 1_000);
    let budget = Budget::with_ledger(500, cfg(&path)).expect("budget com ledger");
    budget.try_reserve(200).unwrap();
    budget.settle(200, None);
    let st = budget.ledger_status().unwrap().unwrap();
    assert_eq!(
        st.confirmed_micro_usd, 0,
        "custo desconhecido nunca vira zero"
    );
    assert_eq!(st.outstanding_micro_usd, 200);
    assert_eq!(st.unknown_reservations, 1);
}

#[test]
fn budget_without_ledger_keeps_the_local_behaviour() {
    let budget = Budget::new(300);
    budget.try_reserve(200).unwrap();
    assert!(budget.try_reserve(200).is_err());
    budget.settle(200, Some(150));
    assert_eq!(budget.spent_micro(), 150);
    assert!(budget.ledger_status().is_none());
}

#[test]
fn with_ledger_is_fail_closed_when_the_ledger_is_unavailable() {
    let bad = std::env::temp_dir()
        .join("diretorio-que-nao-existe-ledger")
        .join("c.db");
    assert!(Budget::with_ledger(100, cfg(&bad)).is_err());
}
