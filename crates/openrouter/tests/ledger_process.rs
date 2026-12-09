//! Concorrência entre PROCESSOS no ledger (M1): cada filho abre sua própria
//! conexão no mesmo arquivo e tenta reservar. O invariante tem de valer.

use openrouter::Ledger;
use std::process::Command;

fn db_path(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ledger-proc-{tag}-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("campaign.db");
    let _ = std::fs::remove_file(&path);
    path
}

#[test]
fn child_reserves() {
    let Ok(path) = std::env::var("LEDGER_PATH") else {
        return; // executado apenas como filho
    };
    let Ok(mut ledger) = Ledger::open(&path) else {
        return;
    };
    let mut ok = 0u32;
    for _ in 0..25 {
        if ledger
            .reserve("c1", "development", "child", "agente", 100)
            .is_ok()
        {
            ok += 1;
        }
    }
    println!("CHILD_OK={ok}");
}

#[test]
fn cross_process_reservations_never_exceed_the_authorized_budget() {
    if std::env::var("LEDGER_PATH").is_ok() {
        return; // não recursa
    }
    let path = db_path("cross");
    {
        let mut ledger = Ledger::open(&path).expect("abre");
        ledger.create_campaign("c1", 10_000).unwrap();
        ledger
            .authorize("c1", "development", 10_000, "autor")
            .unwrap();
    }

    let exe = std::env::current_exe().expect("binario de teste");
    let mut children = Vec::new();
    for _ in 0..4 {
        children.push(
            Command::new(&exe)
                .args([
                    "--exact",
                    "child_reserves",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env("LEDGER_PATH", &path)
                .spawn()
                .expect("spawn"),
        );
    }
    for mut child in children {
        let status = child.wait().expect("wait");
        assert!(status.success(), "filho falhou");
    }

    let ledger = Ledger::open(&path).unwrap();
    let st = ledger.status("c1").unwrap();
    // 10 000 / 100 = 100 reservas cabem; 4 processos x 25 tentativas = 100.
    assert_eq!(st.outstanding_micro_usd, 10_000);
    assert!(st.confirmed_micro_usd + st.outstanding_micro_usd <= st.authorized_micro_usd);
}
