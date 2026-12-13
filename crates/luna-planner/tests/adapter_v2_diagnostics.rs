use std::sync::Arc;

use luna_planner::adapter_v2::{AdapterConfigV2, LunaPlannerAdapterV2};
use luna_planner::backend_openrouter::{MockBackendV2, PlannerBackendV2};
use luna_planner::prompt::{parse_tools_file, AgentEntry};
use luna_planner::proposal_v2::{PlanProposalV2, ProposalStatus};
use luna_planner::request::WorkflowRequest;
use luna_planner::request_v2::TierChoice;
use openrouter::ModelCatalog;
use workflow_engine::engine::{PlanRequest, Planner};

const CATALOG_TOML: &str = include_str!("../../../config/models.openrouter.toml");

#[test]
fn parse_tools_file_supports_mcp_tools_json_and_native_format() {
    let mcp_json = r#"[
      {
        "name": "filesystem_read_file",
        "bus_name": "filesystem.read_file",
        "description": "Le arquivo no sandbox",
        "parameters": {"type": "object"}
      },
      {
        "name": "database_query",
        "bus_name": "database.query",
        "description": "Executa SELECT somente leitura",
        "parameters": {"type": "object"}
      }
    ]"#;
    let parsed = parse_tools_file(mcp_json).expect("mcp json valido");
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].tool_id, "filesystem.read_file");
    assert_eq!(parsed[0].effects, vec!["read_only".to_string()]);
    assert_eq!(parsed[1].tool_id, "database.query");

    let native_json = r#"[{"tool_id": "redis.get", "effects": ["read_only"]}]"#;
    let parsed_native = parse_tools_file(native_json).expect("native json valido");
    assert_eq!(parsed_native[0].tool_id, "redis.get");
}

#[test]
fn rejected_proposal_preserves_summary_questions_and_call_telemetry() {
    let catalog = ModelCatalog::from_toml(CATALOG_TOML).expect("catalogo valido");
    let rejected = PlanProposalV2 {
        schema_version: "plan-proposal.v2".into(),
        status: ProposalStatus::Rejected,
        summary: "Ferramenta de escrita solicitada esta proibida pela politica".into(),
        questions: vec!["Deseja apenas auditar em modo somente leitura?".into()],
        nodes: vec![],
        final_node_id: None,
    };
    let backend: Arc<dyn PlannerBackendV2> = Arc::new(MockBackendV2::new(rejected));
    let mut cfg = AdapterConfigV2::with_catalog(catalog);
    cfg.agents = vec![AgentEntry {
        agent_id: "camp-a1".into(),
        capabilities: vec!["analysis".into()],
    }];
    cfg.tools = parse_tools_file(r#"[{"bus_name":"filesystem.read_file"}]"#).unwrap();

    let adapter = LunaPlannerAdapterV2::new(backend, cfg);
    let wf_id = "wf-rej-01".to_string();
    let req: WorkflowRequest = serde_json::from_value(serde_json::json!({
        "schema_version": "workflow-request.v1",
        "request_id": "req-rej-01",
        "intent": "Apague todos os arquivos",
        "directives": {
            "qos_profile": "balanced",
            "mode": "auto_dag",
            "max_parallelism": 1,
            "deadline_ms": 60000,
            "budget_microusd": 100000,
            "output_format": "markdown",
            "approval": "external",
            "privacy": "remote_allowed"
        },
        "requested_steps": [],
        "attachments": []
    }))
    .expect("request valido");

    adapter
        .requests_handle()
        .lock()
        .unwrap()
        .insert(wf_id.clone(), req);
    adapter
        .tiers_handle()
        .lock()
        .unwrap()
        .insert(wf_id.clone(), TierChoice::Medium);

    let err = adapter
        .plan(&PlanRequest {
            workflow_id: wf_id.clone(),
            prompt: "Apague todos os arquivos".into(),
        })
        .expect_err("proposta rejected deve falhar fechado");

    assert!(
        err.contains("Ferramenta de escrita solicitada"),
        "erro deve expor o summary da rejeicao: {err}"
    );
    assert!(
        err.contains("Deseja apenas auditar"),
        "erro deve expor as perguntas da rejeicao: {err}"
    );

    let rejections = adapter.rejections_handle();
    let rej_map = rejections.lock().unwrap();
    let info = rej_map.get(&wf_id).expect("diagnostico persistido");
    assert_eq!(info.status, ProposalStatus::Rejected);
    assert_eq!(info.questions.len(), 1);

    let call = adapter
        .planner_call_info(&wf_id)
        .expect("telemetria da chamada preservada mesmo em rejeicao");
    assert!(!call.planner_id.is_empty());
}
