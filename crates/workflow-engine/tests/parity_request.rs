//! Contrato de paridade da requisição (FIX17): o engine serializa as
//! mensagens no MESMO formato que os baselines Python, verificado contra a
//! fixture compartilhada `specs/experimental-readiness/evidence/parity_request_fixture.json`.

#![cfg(feature = "dds")]

use workflow_engine::runtime::{build_messages_json, build_user_messages};

#[test]
fn engine_messages_match_the_shared_parity_fixture() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixture_path =
        root.join("specs/experimental-readiness/evidence/parity_request_fixture.json");
    let fixture: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&fixture_path).expect("fixture"))
            .expect("json");

    let prompt_file = fixture["prompt_file"].as_str().expect("prompt_file");
    let prompt = std::fs::read_to_string(
        root.join("baselines/py/baselines/prompts")
            .join(prompt_file),
    )
    .expect("prompt do baseline");
    let entry = fixture["entry"].as_str().expect("entry");

    let user = build_user_messages(entry, &[]);
    let json = build_messages_json(Some(&prompt), &user);
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("json");
    let arr = parsed.as_array().expect("array");

    let roles: Vec<&str> = arr
        .iter()
        .map(|m| m["role"].as_str().unwrap_or(""))
        .collect();
    let expected_roles: Vec<&str> = fixture["expected_roles"]
        .as_array()
        .expect("roles")
        .iter()
        .map(|r| r.as_str().unwrap_or(""))
        .collect();
    assert_eq!(roles, expected_roles);
    assert_eq!(arr[0]["content"].as_str().unwrap_or(""), prompt);
    let prefix = fixture["expected_user_prefix"].as_str().unwrap_or("");
    assert_eq!(
        arr[1]["content"].as_str().unwrap_or(""),
        format!("{prefix}{entry}")
    );
}
