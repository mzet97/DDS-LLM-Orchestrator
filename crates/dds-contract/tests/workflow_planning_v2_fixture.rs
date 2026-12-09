//! FD-F1 — gate durável do contrato WorkflowPlanningV2 (Frontier DAG).
//!
//! Roda SEM a feature `dds` (leitura de arquivos + JSON + SHA-256) e congela:
//!
//! 1. IDL ↔ fixture `idl/WorkflowPlanningV2.schema.json`: ordem de campos,
//!    chaves, bounds de string/sequence e tipos.
//! 2. Os quatro tópicos/typenames/chaves do módulo `dds_llm_workflow_v2`.
//! 3. Vetores golden do encoding de digest em
//!    `idl/WorkflowPlanningV2.digest_vectors.json`, produzidos por
//!    `specs/frontier-dag-luna/tools/gen_v2_digest_vectors.py` e reproduzidos
//!    aqui em Rust (prova cross-language do encoding).
//! 4. Paridade mock ↔ fixture (build sem `dds`).
//!
//! O contrato v1 (`WorkflowPlanning.*`) NÃO é tocado por este teste.

use serde_json::Value;

fn manifest(relative: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("ler {}: {e}", path.display()))
}

fn schema() -> Value {
    serde_json::from_str(&manifest("idl/WorkflowPlanningV2.schema.json")).expect("schema fixture")
}

fn vectors() -> Value {
    serde_json::from_str(&manifest("idl/WorkflowPlanningV2.digest_vectors.json"))
        .expect("digest vectors fixture")
}

fn strip_comments(src: &str) -> String {
    src.lines()
        .map(|l| match l.find("//") {
            Some(i) => &l[..i],
            None => l,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Ordem declarada de literais por enum, lida do IDL.
fn idl_enums(idl: &str) -> Vec<(String, Vec<String>)> {
    let re = regex::Regex::new(r"enum\s+(\w+)\s*\{([^}]*)\}").unwrap();
    re.captures_iter(idl)
        .map(|c| {
            let literals = c[2]
                .split(',')
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect();
            (c[1].to_string(), literals)
        })
        .collect()
}

type IdlField = (String, String, bool);

fn idl_struct_fields(idl: &str) -> Vec<(String, Vec<IdlField>)> {
    let re = regex::Regex::new(r"(?s)struct\s+(\w+)\s*\{(.*?)\};").unwrap();
    re.captures_iter(idl)
        .map(|c| {
            let name = c[1].to_string();
            let mut fields = Vec::new();
            let mut key_pending = false;
            for raw in c[2].lines() {
                let line = raw.trim();
                if line.is_empty() {
                    continue;
                }
                let (line, key_here) = match line.strip_prefix("@key") {
                    Some(rest) => (rest.trim(), true),
                    None => (line, false),
                };
                if line.starts_with('@') || line.is_empty() {
                    if key_here {
                        key_pending = true;
                    }
                    continue;
                }
                let key = key_pending || key_here;
                key_pending = false;
                let mut parts = line
                    .trim_end_matches(';')
                    .trim()
                    .rsplitn(2, char::is_whitespace);
                let fname = parts.next().unwrap().trim().to_string();
                let tdecl = parts.next().unwrap_or("").trim().to_string();
                fields.push((fname, tdecl, key));
            }
            (name, fields)
        })
        .collect()
}

fn idl_type_of(f: &Value) -> String {
    let t = f["type"].as_str().unwrap();
    match t {
        "string" => match f.get("bound") {
            Some(b) => format!("string<{}>", b.as_u64().unwrap()),
            None => "string".to_string(),
        },
        "seq" => {
            let elem = idl_type_of(&f["elem"]);
            match f.get("bound") {
                Some(b) => format!("sequence<{elem}, {}>", b.as_u64().unwrap()),
                None => format!("sequence<{elem}>"),
            }
        }
        "enum" => f["enum"].as_str().unwrap().to_string(),
        "struct" => f["struct"].as_str().unwrap().to_string(),
        "u16" => "unsigned short".to_string(),
        "u32" => "unsigned long".to_string(),
        "u64" => "unsigned long long".to_string(),
        "i32" => "long".to_string(),
        "f64" => "double".to_string(),
        "bool" => "boolean".to_string(),
        other => panic!("tipo da fixture desconhecido: {other}"),
    }
}

#[test]
fn schema_fixture_matches_idl_source() {
    let idl = strip_comments(&manifest("idl/WorkflowPlanningV2.idl"));
    let schema = schema();

    let module_re = regex::Regex::new(r"module\s+(\w+)\s*\{").unwrap();
    let module = module_re.captures(&idl).expect("module no IDL")[1].to_string();
    assert_eq!(module, schema["module"].as_str().unwrap());
    assert_eq!(module, "dds_llm_workflow_v2");

    // Nenhum enum é declarado no v2 (campos enum-like usam long + ordinal).
    let idl_enums = idl_enums(&idl);
    let fixture_enums = schema["enums"].as_object().unwrap();
    assert_eq!(idl_enums.len(), 0, "v2 não declara enums");
    assert_eq!(fixture_enums.len(), 0, "fixture v2 sem enums");

    let idl_structs = idl_struct_fields(&idl);
    let fixture_structs = schema["structs"].as_object().unwrap();
    assert_eq!(
        idl_structs.len(),
        fixture_structs.len(),
        "quantidade de structs divergiu entre IDL e fixture"
    );
    for (name, fields) in &idl_structs {
        let fspec = fixture_structs[name]["fields"].as_array().unwrap();
        assert_eq!(
            fields.len(),
            fspec.len(),
            "quantidade de campos de {name} divergiu (IDL {} vs fixture {})",
            fields.len(),
            fspec.len()
        );
        for ((fname, tdecl, is_key), fspec) in fields.iter().zip(fspec) {
            assert_eq!(
                fname,
                fspec["name"].as_str().unwrap(),
                "ordem/nome em {name}"
            );
            assert_eq!(
                tdecl,
                &idl_type_of(fspec),
                "tipo do campo {name}.{fname} (IDL `{tdecl}` vs fixture `{}`)",
                idl_type_of(fspec)
            );
            assert_eq!(
                *is_key,
                fspec.get("key").and_then(|k| k.as_bool()).unwrap_or(false),
                "flag @key de {name}.{fname}"
            );
        }
    }
}

#[test]
fn four_topics_freeze_the_frontier_contract() {
    let schema = schema();
    let expected: [(&str, &str, &[&str]); 4] = [
        (
            "Workflow.Request",
            "dds_llm_workflow_v2::WorkflowRequest",
            &["request_id"],
        ),
        (
            "Workflow.PlanMeta",
            "dds_llm_workflow_v2::WorkflowPlanMeta",
            &["workflow_id", "plan_revision"],
        ),
        (
            "Workflow.Approval",
            "dds_llm_workflow_v2::WorkflowApproval",
            &["workflow_id", "plan_revision"],
        ),
        (
            "Workflow.Result",
            "dds_llm_workflow_v2::WorkflowResult",
            &["workflow_id", "plan_revision"],
        ),
    ];
    let topics = schema["topics"].as_array().unwrap();
    assert_eq!(topics.len(), 4);
    for (spec, topic) in expected.iter().zip(topics) {
        assert_eq!(topic["topic"].as_str().unwrap(), spec.0);
        assert_eq!(topic["typename"].as_str().unwrap(), spec.1);
        let keys = topic["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k.as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(keys, spec.2, "chaves do tópico {}", spec.0);
        let struct_name = topic["struct"].as_str().unwrap();
        assert!(schema["structs"][struct_name].is_object());
    }

    // Todo tipo de tópico carrega schema_version (u16) obrigatório 1.
    for topic in topics {
        let struct_name = topic["struct"].as_str().unwrap();
        let fields = schema["structs"][struct_name]["fields"].as_array().unwrap();
        let sv = fields
            .iter()
            .find(|f| f["name"].as_str() == Some("schema_version"))
            .unwrap_or_else(|| panic!("{struct_name} sem schema_version"));
        assert_eq!(sv["type"].as_str().unwrap(), "u16");
    }

    // O contrato v1 continua congelado e separado.
    let v1 = serde_json::from_str::<Value>(&manifest("idl/WorkflowPlanning.schema.json")).unwrap();
    assert_eq!(v1["module"].as_str().unwrap(), "dds_llm_workflow_v1");
    assert_eq!(v1["topics"].as_array().unwrap().len(), 5);
}

fn enc_typed(tv: &Value, schema: &Value, out: &mut Vec<u8>) {
    let t = tv["t"].as_str().unwrap();
    let v = &tv["v"];
    match t {
        "string" => {
            let b = v.as_str().unwrap().as_bytes();
            out.extend_from_slice(&(b.len() as u32).to_be_bytes());
            out.extend_from_slice(b);
        }
        "u16" => out.extend_from_slice(&(v.as_u64().unwrap() as u16).to_be_bytes()),
        "u32" => out.extend_from_slice(&(v.as_u64().unwrap() as u32).to_be_bytes()),
        "u64" => out.extend_from_slice(&v.as_u64().unwrap().to_be_bytes()),
        "i32" => out.extend_from_slice(&(v.as_i64().unwrap() as i32).to_be_bytes()),
        "bool" => out.push(u8::from(v.as_bool().unwrap())),
        "f64" => {
            let f = v.as_f64().unwrap();
            assert!(f.is_finite(), "NaN/infinito é rejeitado no digest");
            let f = if f == 0.0 { 0.0 } else { f };
            out.extend_from_slice(&f.to_be_bytes());
        }
        "seq" => {
            let items = v.as_array().unwrap();
            out.extend_from_slice(&(items.len() as u32).to_be_bytes());
            for item in items {
                enc_typed(item, schema, out);
            }
        }
        "struct" => {
            let fields = schema["structs"][tv["struct"].as_str().unwrap()]["fields"]
                .as_array()
                .unwrap();
            for f in fields {
                enc_typed(&v[f["name"].as_str().unwrap()], schema, out);
            }
        }
        other => panic!("tipo tipado desconhecido: {other}"),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn digest_vectors_reproduce_in_rust() {
    use sha2::{Digest, Sha256};

    let schema = schema();
    let all = vectors();
    let vectors = all["vectors"].as_array().unwrap();

    // Invariante análogo ao v1: um vetor por struct da fixture.
    let struct_vectors = vectors
        .iter()
        .filter(|v| v["value"]["t"].as_str() == Some("struct"))
        .count();
    assert_eq!(
        struct_vectors,
        schema["structs"].as_object().unwrap().len(),
        "cada struct da fixture precisa de um vetor golden"
    );

    for vec in vectors {
        let id = vec["id"].as_str().unwrap();
        let skip = vec["skip_field"].as_str().unwrap_or("");
        let mut out = Vec::new();
        if vec["value"]["t"].as_str().unwrap() == "struct" {
            let fields = schema["structs"][vec["value"]["struct"].as_str().unwrap()]["fields"]
                .as_array()
                .unwrap();
            for f in fields {
                if !skip.is_empty() && f["name"].as_str().unwrap() == skip {
                    continue;
                }
                enc_typed(
                    &vec["value"]["v"][f["name"].as_str().unwrap()],
                    &schema,
                    &mut out,
                );
            }
        } else {
            enc_typed(&vec["value"], &schema, &mut out);
        }
        assert_eq!(
            hex(&out),
            vec["preimage_hex"].as_str().unwrap(),
            "preimage do vetor {id}"
        );
        let sha = Sha256::digest(&out);
        assert_eq!(
            hex(&sha),
            vec["sha256"].as_str().unwrap(),
            "sha256 do vetor {id} (cross-language Python==Rust)"
        );
    }
}

#[cfg(not(feature = "dds"))]
fn top_level_json_keys(json: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut depth = 0usize;
    let chars: Vec<char> = json.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '"' if depth == 1 => {
                let prev = if i > 0 { chars[i - 1] } else { '{' };
                if prev == '{' || prev == ',' {
                    let mut key = String::new();
                    i += 1;
                    while i < chars.len() && chars[i] != '"' {
                        key.push(chars[i]);
                        i += 1;
                    }
                    keys.push(key);
                }
            }
            _ => {}
        }
        i += 1;
    }
    keys
}

#[cfg(not(feature = "dds"))]
#[test]
fn mock_workflow_v2_types_match_idl_fixture() {
    use dds_contract::workflow_v2::dds_llm_workflow_v2 as m;

    let schema = schema();
    let cases: Vec<(&str, String)> = vec![
        (
            "RequestedStep",
            serde_json::to_string(&m::RequestedStep::default()).unwrap(),
        ),
        (
            "Attachment",
            serde_json::to_string(&m::Attachment::default()).unwrap(),
        ),
        (
            "PlanInputRef",
            serde_json::to_string(&m::PlanInputRef::default()).unwrap(),
        ),
        (
            "PlanOutputDecl",
            serde_json::to_string(&m::PlanOutputDecl::default()).unwrap(),
        ),
        (
            "PlanNodeMeta",
            serde_json::to_string(&m::PlanNodeMeta::default()).unwrap(),
        ),
        (
            "NodeResult",
            serde_json::to_string(&m::NodeResult::default()).unwrap(),
        ),
        (
            "WorkflowError",
            serde_json::to_string(&m::WorkflowError::default()).unwrap(),
        ),
        (
            "WorkflowMetrics",
            serde_json::to_string(&m::WorkflowMetrics::default()).unwrap(),
        ),
        (
            "WorkflowRequest",
            serde_json::to_string(&m::WorkflowRequest::default()).unwrap(),
        ),
        (
            "WorkflowPlanMeta",
            serde_json::to_string(&m::WorkflowPlanMeta::default()).unwrap(),
        ),
        (
            "WorkflowApproval",
            serde_json::to_string(&m::WorkflowApproval::default()).unwrap(),
        ),
        (
            "WorkflowResult",
            serde_json::to_string(&m::WorkflowResult::default()).unwrap(),
        ),
    ];
    assert_eq!(cases.len(), schema["structs"].as_object().unwrap().len());

    for (name, json) in cases {
        let want: Vec<&str> = schema["structs"][name]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap())
            .collect();
        let got = top_level_json_keys(&json);
        assert_eq!(
            got, want,
            "mock {name} divergiu da fixture do IDL (campos/ordem)"
        );
    }
}

#[test]
fn v2_topics_and_typenames_are_exported() {
    use dds_contract::{typenames, workflow_v2_topics};

    assert_eq!(workflow_v2_topics::ALL.len(), 4);
    assert_eq!(workflow_v2_topics::WORKFLOW_REQUEST, "Workflow.Request");
    assert_eq!(workflow_v2_topics::WORKFLOW_PLAN_META, "Workflow.PlanMeta");
    assert_eq!(workflow_v2_topics::WORKFLOW_APPROVAL, "Workflow.Approval");
    assert_eq!(workflow_v2_topics::WORKFLOW_RESULT, "Workflow.Result");
    assert_eq!(
        typenames::WORKFLOW_REQUEST,
        "dds_llm_workflow_v2::WorkflowRequest"
    );
    // Os 19 canônicos e os 5 da fase 900 seguem congelados.
    assert_eq!(dds_contract::topics::ALL.len(), 19);
    assert_eq!(dds_contract::workflow_topics::ALL.len(), 5);
}
