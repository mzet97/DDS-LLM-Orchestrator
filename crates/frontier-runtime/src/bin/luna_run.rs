//! luna-run — runtime do caminho de fronteira (feature dds).
//!
//! Mesmo loop do wf-run, com o planejador Luna e a politica de admissao de
//! fronteira. Com --intent-file, publica tambem o Workflow.Request v2, a
//! Workflow.Intent v1 e a Routing.Decision deterministica derivada da tag de
//! QoS (nenhum modelo escolhe QoS).
//!
//! Fail-closed: modo Luna exige --allow-paid-api e --budget-micro-usd; sem
//! --calibration-pin a decisao fica em shadow e NADA e materializado.

use anyhow::Result;
use dds_dataspace::workflow_space::dds_impl::DdsWorkflowSpace;
use dds_dataspace::workflow_space::WorkflowSpaceLimits;
use dds_dataspace::workflow_space_v2::dds_impl::DdsWorkflowSpaceV2;
use dds_dataspace::workflow_space_v2::WorkflowSpaceV2Limits;
use dds_dataspace::workflow_space_v3::dds_impl::DdsWorkflowSpaceV3;
use dds_dataspace::workflow_space_v3::WorkflowSpaceV3Limits;
use dds_dataspace::DataSpace;
use frontier_runtime::{run_frontier, FrontierRunConfig, FrontierSeed, PlannerKind};
use luna_planner::proposal::PlanProposal;
use luna_planner::proposal_v2::PlanProposalV2;
use luna_planner::request::{AdminPolicy, WorkflowRequest};
use luna_planner::request_v2::TierChoice;
use luna_planner::tags::parse;
use luna_planner::wire::{tag_decision, to_intent, to_v2_request, CALIBRATION_REVISION};
use std::path::PathBuf;
use std::sync::Arc;

/// Proposta v2 (caminho ativo): tier por nó; o modelo de cada nó é
/// resolvido pelo CATÁLOGO, nunca pelo texto da proposta.
const MOCK_PROPOSAL_V2: &str = r#"{
  "schema_version": "plan-proposal.v2",
  "status": "ready",
  "summary": "proposta mock v2 de dois nos",
  "questions": [],
  "nodes": [
    {"node_id":"audit","title":"Auditar","instruction":"Audite estaticamente.",
     "action":"llm","capability":"analysis","tool_id":null,"depends_on":[],
     "input_refs":[{"name":"pedido","source":"user","node_id":null,"output_key":"intent"}],
     "outputs":[{"key":"findings","type":"json"}],
     "difficulty_tier":"advanced","tier_rationale":"analise multietapa"},
    {"node_id":"report","title":"Relatorio","instruction":"Consolide em Markdown.",
     "action":"llm","capability":"summarization","tool_id":null,"depends_on":["audit"],
     "input_refs":[{"name":"achados","source":"node","node_id":"audit","output_key":"findings"}],
     "outputs":[{"key":"report","type":"text"}],
     "difficulty_tier":"low","tier_rationale":null}
  ],
  "final_node_id": "report"
}"#;

/// Proposta v1 (caminho legado/histórico, sem tier).
const MOCK_PROPOSAL: &str = r#"{
  "schema_version": "plan-proposal.v1",
  "status": "ready",
  "summary": "proposta mock de dois nos",
  "questions": [],
  "nodes": [
    {"node_id":"audit","title":"Auditar","instruction":"Audite estaticamente.",
     "action":"llm","capability":"security_audit","tool_id":null,"depends_on":[],
     "input_refs":[{"name":"pedido","source":"user","node_id":null,"output_key":"intent"}],
     "outputs":[{"key":"findings","type":"json"}]},
    {"node_id":"report","title":"Relatorio","instruction":"Consolide em Markdown.",
     "action":"llm","capability":"summarization","tool_id":null,"depends_on":["audit"],
     "input_refs":[{"name":"achados","source":"node","node_id":"audit","output_key":"findings"}],
     "outputs":[{"key":"report","type":"text"}]}
  ],
  "final_node_id": "report"
}"#;

fn next_arg<I: Iterator<Item = String>>(it: &mut I, name: &str) -> String {
    match it.next() {
        Some(v) => v,
        None => {
            eprintln!("argumento {name} sem valor");
            std::process::exit(2);
        }
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() -> Result<()> {
    let mut domain = 216u32;
    let mut planner = String::from("luna");
    let mut intent_file: Option<PathBuf> = None;
    let mut cfg = FrontierRunConfig {
        journal_dir: PathBuf::from("/tmp/luna-run-journal"),
        ..Default::default()
    };
    let mut agents_file: Option<PathBuf> = None;
    let mut tools_file: Option<PathBuf> = None;
    let mut proposal_file: Option<PathBuf> = None;
    let mut seed: Option<FrontierSeed> = None;

    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--domain" => domain = next_arg(&mut args, "--domain").parse()?,
            "--planner" => planner = next_arg(&mut args, "--planner"),
            "--intent-file" => {
                intent_file = Some(PathBuf::from(next_arg(&mut args, "--intent-file")))
            }
            "--agents" => agents_file = Some(PathBuf::from(next_arg(&mut args, "--agents"))),
            "--tools-file" => {
                tools_file = Some(PathBuf::from(next_arg(&mut args, "--tools-file")))
            }
            "--calibration-pin" => {
                cfg.calibration_pin = Some(next_arg(&mut args, "--calibration-pin"))
            }
            "--catalog-revision" => {
                cfg.catalog_revision = next_arg(&mut args, "--catalog-revision").parse()?
            }
            "--budget-micro-usd" => {
                cfg.budget_micro_usd = next_arg(&mut args, "--budget-micro-usd").parse()?
            }
            "--allow-paid-api" => cfg.allow_paid = true,
            "--env-file" => cfg.env_file = PathBuf::from(next_arg(&mut args, "--env-file")),
            "--model" => cfg.model = next_arg(&mut args, "--model"),
            "--reasoning-effort" => {
                cfg.reasoning_effort = next_arg(&mut args, "--reasoning-effort")
            }
            "--max-retries" => cfg.max_retries = next_arg(&mut args, "--max-retries").parse()?,
            "--timeout-ms" => cfg.timeout_ms = next_arg(&mut args, "--timeout-ms").parse()?,
            "--journal-dir" => {
                cfg.journal_dir = PathBuf::from(next_arg(&mut args, "--journal-dir"))
            }
            "--timeout-s" => cfg.timeout_s = next_arg(&mut args, "--timeout-s").parse()?,
            "--expect" => cfg.expect = next_arg(&mut args, "--expect").parse()?,
            "--catalog" => cfg.catalog_path = PathBuf::from(next_arg(&mut args, "--catalog")),
            "--proposal-file" => {
                proposal_file = Some(PathBuf::from(next_arg(&mut args, "--proposal-file")))
            }
            "--tier" => {
                cfg.user_tier = match next_arg(&mut args, "--tier").as_str() {
                    "auto" => TierChoice::Auto,
                    "low" => TierChoice::Low,
                    "medium" => TierChoice::Medium,
                    "advanced" => TierChoice::Advanced,
                    "ultra" => TierChoice::Ultra,
                    other => {
                        anyhow::bail!("--tier {other} invalido (auto|low|medium|advanced|ultra)")
                    }
                }
            }
            "--max-prompt-bytes" => {
                cfg.max_prompt_bytes = Some(next_arg(&mut args, "--max-prompt-bytes").parse()?)
            }
            "--max-parallelism" => {
                cfg.max_parallelism = Some(next_arg(&mut args, "--max-parallelism").parse()?)
            }
            // Teto AGREGADO de tokens do workflow (executor_max_tokens). O
            // driver dos baselines usa o mesmo valor nos bracos Python para a
            // comparacao ser valida.
            "--max-tokens" => cfg.max_tokens = Some(next_arg(&mut args, "--max-tokens").parse()?),
            // Teto EXPLICITO de saida por no (REQ-TOKEN-001): substitui a
            // derivacao implicita (agregado - planner)/nos. Se nao couber no
            // agregado, a compilacao FALHA — nunca reduz em silencio.
            "--node-max-tokens" => {
                cfg.node_max_tokens = Some(next_arg(&mut args, "--node-max-tokens").parse()?)
            }
            // Perfil de geracao (REQ-TOKEN-002): standard-16k | standard-32k |
            // extended-64k | stress-128k | model-max.
            "--generation-profile" => {
                cfg.generation_profile = Some(next_arg(&mut args, "--generation-profile"))
            }
            // M1: ledger financeiro da campanha (autoritativo e fail-closed).
            "--ledger" => cfg.ledger_path = Some(PathBuf::from(next_arg(&mut args, "--ledger"))),
            "--campaign-id" => cfg.campaign_id = next_arg(&mut args, "--campaign-id"),
            "--ledger-profile" => cfg.ledger_profile = next_arg(&mut args, "--ledger-profile"),
            other => anyhow::bail!("argumento desconhecido: {other}"),
        }
    }

    if let Some(path) = &agents_file {
        let raw = std::fs::read_to_string(path)?;
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&raw)?;
        cfg.agents = parsed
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
            .collect();
    }

    if let Some(path) = &tools_file {
        let raw = std::fs::read_to_string(path)?;
        cfg.tools = luna_planner::prompt::parse_tools_file(&raw)
            .map_err(|e| anyhow::anyhow!("--tools-file {}: {e}", path.display()))?;
    }

    cfg.planner = match planner.as_str() {
        "luna" => PlannerKind::Luna,
        "mock" => {
            // Proposta v2 do arquivo (paridade/harness) ou a embutida.
            let json = match &proposal_file {
                Some(p) => std::fs::read_to_string(p)?,
                None => MOCK_PROPOSAL_V2.to_string(),
            };
            PlannerKind::MockV2(
                PlanProposalV2::from_json_str(&json).expect("proposta mock v2 valida"),
            )
        }
        "mock-v1" => PlannerKind::MockV1(
            PlanProposal::from_json_str(MOCK_PROPOSAL).expect("proposta mock v1 valida"),
        ),
        other => anyhow::bail!("--planner {other} invalido (luna|mock|mock-v1)"),
    };

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let dataspace = Arc::new(DataSpace::new(domain, DataSpace::STRENGTH_CLIENT)?);
    let wspace = Arc::new(DdsWorkflowSpace::new(
        domain,
        WorkflowSpaceLimits::default(),
    )?);
    let v2space = Arc::new(DdsWorkflowSpaceV2::new(
        domain,
        WorkflowSpaceV2Limits::default(),
    )?);
    // W4: overlay de tier/modelo (Workflow.TierDirective + Workflow.NodeTiers).
    let v3space = Arc::new(DdsWorkflowSpaceV3::new(
        domain,
        WorkflowSpaceV3Limits::default(),
    )?);

    // Publica o pedido canonico + intencao + decisao deterministica.
    if let Some(path) = &intent_file {
        let raw = std::fs::read_to_string(path)?;
        let request: WorkflowRequest = serde_json::from_str(&raw)?;
        let mut policy = AdminPolicy::default();
        if let Some(mt) = cfg.max_tokens {
            policy.executor_max_tokens = mt;
        }
        if let Some(node) = cfg.node_max_tokens {
            policy.max_output_tokens_per_node = Some(node);
        } else if let Some(name) = cfg.generation_profile.as_deref() {
            let profile = luna_planner::token_policy::GenerationProfile::from_name(name)
                .ok_or_else(|| anyhow::anyhow!("perfil de geracao desconhecido: {name}"))?;
            if let Some(limit) = profile.max_output_tokens() {
                policy.max_output_tokens_per_node = Some(limit);
            }
        }
        // valida o envelope e a tag de QoS (o gate do parser nao se aplica a
        // um arquivo ja canonico: a validacao e a de request)
        luna_planner::request::validate_request(&request)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos() as u64;
        let intent = to_intent(&request, &policy, now);
        let decision = tag_decision(&intent, request.directives.qos_profile, now);
        let wire_request = to_v2_request(&request, now);
        // A semente é publicada por `run_frontier` DEPOIS das assinaturas:
        // publicar antes faz o runtime perder a intenção/decisão (KeepLast(1)
        // sem DurabilityService nos tópicos da fase 900).
        seed = Some(FrontierSeed {
            wire_request,
            intent,
            decision,
            tier: cfg.user_tier,
        });
    } else {
        let _ = parse("---\n#qos:balanced\n---\n"); // sanity do parser
        tracing::warn!("sem --intent-file: apenas observando a malha");
    }

    if cfg.calibration_pin.is_none() {
        tracing::warn!(
            pin = CALIBRATION_REVISION,
            "sem --calibration-pin a decisao fica em SHADOW e nada e materializado"
        );
    }

    let rows = run_frontier(dataspace, wspace, v2space, v3space, cfg, seed).await?;
    for row in rows {
        println!("{row}");
    }
    Ok(())
}
