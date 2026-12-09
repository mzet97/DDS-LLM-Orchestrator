//! Sonda live do planejador (F7): UMA chamada paga, orcada e auditada.
//!
//! Fail-closed por construcao:
//! - sem --allow-paid-api o binario RECUSA (gasto nunca automatico);
//! - sem --budget-micro-usd tambem recusa (orcamento zero = zero, nao ilimitado);
//! - a chave vem do ambiente ou do arquivo .env (nunca de argumento);
//! - o registro de auditoria nao carrega texto de prompt, intencao ou chave.
//!
//! O planejador apenas PROPOE: esta sonda nao executa nada nem publica Tasks.

use luna_planner::audit::{append_jsonl, PlannerAuditRecord};
use luna_planner::backend::{OpenAiLunaBackend, PlannerBackend, PlannerInput};
use luna_planner::prompt::{prompt_hash, Limits, RuntimeContext};
use luna_planner::proposal::SCHEMA_VERSION;
use luna_planner::request::{validate_request, WorkflowRequest};
use luna_planner::wire::FRONTIER_CATALOG_REVISION;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

fn hex(bytes: impl AsRef<[u8]>) -> String {
    let mut out = String::with_capacity(64);
    for b in bytes.as_ref() {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn usage() -> &'static str {
    "uso: luna-probe --intent-file <workflow-request.v1.json> --allow-paid-api \
     --budget-micro-usd <N> [--env-file .env] [--audit <jsonl>] [--model gpt-6-luna] \
     [--reasoning-effort none] [--max-retries 0] [--timeout-ms 60000] \
     [--max-output-tokens 2048]"
}

fn next_arg<I: Iterator<Item = String>>(it: &mut I, name: &str) -> String {
    match it.next() {
        Some(v) => v,
        None => {
            eprintln!("argumento {name} sem valor");
            std::process::exit(2);
        }
    }
}

fn main() -> std::process::ExitCode {
    let mut intent_file: Option<PathBuf> = None;
    let mut allow_paid = false;
    let mut budget: Option<u64> = None;
    let mut env_file = PathBuf::from(".env");
    let mut audit_path: Option<PathBuf> = None;
    let mut agents_file: Option<PathBuf> = None;
    let mut proposal_out: Option<PathBuf> = None;
    let mut model = "gpt-6-luna".to_string();
    let mut effort = "none".to_string();
    let mut max_retries = 0u32;
    let mut timeout_ms = 60_000u64;
    let mut max_output_tokens = 2_048u32;

    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--intent-file" => {
                intent_file = Some(PathBuf::from(next_arg(&mut args, "--intent-file")))
            }
            "--allow-paid-api" => allow_paid = true,
            "--budget-micro-usd" => {
                budget = next_arg(&mut args, "--budget-micro-usd").parse().ok();
            }
            "--env-file" => env_file = PathBuf::from(next_arg(&mut args, "--env-file")),
            "--audit" => audit_path = Some(PathBuf::from(next_arg(&mut args, "--audit"))),
            "--agents" => agents_file = Some(PathBuf::from(next_arg(&mut args, "--agents"))),
            "--proposal-out" => {
                proposal_out = Some(PathBuf::from(next_arg(&mut args, "--proposal-out")))
            }
            "--model" => model = next_arg(&mut args, "--model"),
            "--reasoning-effort" => effort = next_arg(&mut args, "--reasoning-effort"),
            "--max-retries" => {
                max_retries = next_arg(&mut args, "--max-retries").parse().unwrap_or(0)
            }
            "--timeout-ms" => {
                timeout_ms = next_arg(&mut args, "--timeout-ms")
                    .parse()
                    .unwrap_or(60_000)
            }
            "--max-output-tokens" => {
                max_output_tokens = next_arg(&mut args, "--max-output-tokens")
                    .parse()
                    .unwrap_or(2_048)
            }
            "--help" | "-h" => {
                println!("{}", usage());
                return std::process::ExitCode::SUCCESS;
            }
            other => {
                eprintln!("argumento desconhecido: {other}\n{}", usage());
                return std::process::ExitCode::from(2);
            }
        }
    }

    if !allow_paid {
        eprintln!("RECUSADO: falta --allow-paid-api (gasto nunca automatico)");
        return std::process::ExitCode::from(1);
    }
    let Some(budget_micro) = budget else {
        eprintln!("RECUSADO: falta --budget-micro-usd (orcamento zero = zero)");
        return std::process::ExitCode::from(1);
    };
    let Some(intent_file) = intent_file else {
        eprintln!("RECUSADO: falta --intent-file\n{}", usage());
        return std::process::ExitCode::from(1);
    };

    let raw = match std::fs::read_to_string(&intent_file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("nao foi possivel ler {}: {e}", intent_file.display());
            return std::process::ExitCode::from(2);
        }
    };
    let request: WorkflowRequest = match serde_json::from_str(&raw) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("workflow-request.v1 invalido: {e}");
            return std::process::ExitCode::from(2);
        }
    };
    if let Err(e) = validate_request(&request) {
        eprintln!("request rejeitado pelo gate: {e}");
        return std::process::ExitCode::from(2);
    }

    let catalog_labels: Vec<String> =
        workflow_engine::capability_catalog::catalog_for(FRONTIER_CATALOG_REVISION)
            .map(|c| c.labels.iter().map(|s| (*s).to_string()).collect())
            .unwrap_or_default();
    let catalog_hash = hex(Sha256::digest(catalog_labels.join(",").as_bytes()));
    let policy_version = "frontier-dag-policy.v1".to_string();
    let policy_hash = hex(Sha256::digest(policy_version.as_bytes()));

    // Catalogo de agentes autorizado (opcional): sem ele o modelo tende a
    // recusar com causa, que e o comportamento fail-closed esperado.
    let agents: Vec<luna_planner::prompt::AgentEntry> = match &agents_file {
        Some(path) => {
            let raw_agents = std::fs::read_to_string(path).unwrap_or_else(|e| {
                eprintln!("nao foi possivel ler {}: {e}", path.display());
                std::process::exit(2);
            });
            let parsed: Vec<serde_json::Value> =
                serde_json::from_str(&raw_agents).unwrap_or_else(|e| {
                    eprintln!("catalogo de agentes invalido: {e}");
                    std::process::exit(2);
                });
            parsed
                .into_iter()
                .map(|a| luna_planner::prompt::AgentEntry {
                    agent_id: a["agent_id"].as_str().unwrap_or_default().to_string(),
                    capabilities: a["capabilities"]
                        .as_array()
                        .map(|v| {
                            v.iter()
                                .filter_map(|c| c.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .collect()
        }
        None => vec![],
    };

    let ctx = RuntimeContext {
        workflow_request: request.clone(),
        agents,
        tools: vec![],
        resources: vec!["text".into(), "json".into(), "artifact_ref".into()],
        limits: Limits::default(),
        policy_version,
        policy_hash: policy_hash.clone(),
        catalog_hash: catalog_hash.clone(),
    };

    let cfg = frontier_openai::ResponsesConfig {
        model: model.clone(),
        reasoning_effort: effort,
        timeout: std::time::Duration::from_millis(timeout_ms),
        max_output_tokens,
        max_retries,
        budget_micro_usd: budget_micro,
        ..frontier_openai::ResponsesConfig::default()
    };

    let backend = match OpenAiLunaBackend::from_env_or_dotenv(cfg, &env_file) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("backend indisponivel: {e}");
            return std::process::ExitCode::from(1);
        }
    };

    let input = PlannerInput::from_context(&ctx);
    let started = std::time::Instant::now();
    let result = block_on(backend.propose(&input));
    let elapsed_ms = started.elapsed().as_millis() as u64;

    let record = match &result {
        Ok(outcome) => PlannerAuditRecord {
            ts_unix_ns: PlannerAuditRecord::now_ns(),
            workflow_id: String::new(),
            request_id: request.request_id.clone(),
            prompt_hash: prompt_hash(),
            schema_version: SCHEMA_VERSION.to_string(),
            policy_hash: policy_hash.clone(),
            catalog_hash: catalog_hash.clone(),
            planner_model: model.clone(),
            model_reported: outcome.model_reported.clone(),
            provider_request_id: outcome.provider_request_id.clone(),
            input_tokens: outcome.input_tokens,
            output_tokens: outcome.output_tokens,
            cost_microusd: outcome.cost_microusd,
            latency_ms: outcome.latency_ms,
            status: "ok",
            error_code: None,
            attempt: 1,
        },
        Err(err) => PlannerAuditRecord {
            ts_unix_ns: PlannerAuditRecord::now_ns(),
            workflow_id: String::new(),
            request_id: request.request_id.clone(),
            prompt_hash: prompt_hash(),
            schema_version: SCHEMA_VERSION.to_string(),
            policy_hash: policy_hash.clone(),
            catalog_hash: catalog_hash.clone(),
            planner_model: model.clone(),
            model_reported: String::new(),
            provider_request_id: String::new(),
            input_tokens: 0,
            output_tokens: 0,
            cost_microusd: backend.spent_micro(),
            latency_ms: elapsed_ms,
            status: "error",
            error_code: Some(err.code().to_string()),
            attempt: 1,
        },
    };
    if let Some(path) = &audit_path {
        if let Err(e) = append_jsonl(path, &record) {
            eprintln!("falha ao gravar auditoria: {e}");
        }
    }

    match result {
        Ok(outcome) => {
            let proposal = &outcome.proposal;
            if let Some(path) = &proposal_out {
                match serde_json::to_string_pretty(proposal) {
                    Ok(text) => {
                        if let Some(dir) = path.parent() {
                            let _ = std::fs::create_dir_all(dir);
                        }
                        if let Err(e) = std::fs::write(path, text) {
                            eprintln!("falha ao gravar proposta: {e}");
                        }
                    }
                    Err(e) => eprintln!("falha ao serializar proposta: {e}"),
                }
            }
            println!(
                "{}",
                serde_json::json!({
                    "status": "ok",
                    "model_reported": outcome.model_reported,
                    "proposal_status": proposal.status,
                    "nodes": proposal.nodes.len(),
                    "final_node_id": proposal.final_node_id,
                    "summary": proposal.summary,
                    "input_tokens": outcome.input_tokens,
                    "output_tokens": outcome.output_tokens,
                    "cost_microusd": outcome.cost_microusd,
                    "latency_ms": outcome.latency_ms,
                    "budget_microusd": budget_micro,
                    "prompt_hash": prompt_hash(),
                    "catalog_hash": catalog_hash,
                    "policy_hash": policy_hash,
                })
            );
            std::process::ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!(
                "{}",
                serde_json::json!({
                    "status": "error",
                    "error_code": err.code(),
                    "detail": err.to_string(),
                    "spent_microusd": backend.spent_micro(),
                    "latency_ms": elapsed_ms,
                })
            );
            std::process::ExitCode::from(1)
        }
    }
}

/// Executa o futuro num runtime current_thread (uma unica chamada HTTP).
fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime current_thread")
        .block_on(fut)
}
