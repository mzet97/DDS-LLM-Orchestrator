//! Teste de ponta a ponta do gateway no modo **cliente MCP**: um
//! `ToolCall.Request` chega pelo barramento (DataSpace em memória), é
//! encaminhado como `tools/call` ao servidor MCP e o desfecho volta no MESMO
//! formato de sempre (`COMPLETED` + `result_json = {"result": ...}` ou
//! `FAILED` + `error_message`).

use std::sync::Arc;
use std::time::Duration;

use dds_contract::generated::dds_llm_orchestrator::{SecurityPolicySnapshot, ToolCallRequest};
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::in_memory::InMemoryDataSpace;
use mcp_gateway::mcp::testing::FakeTransport;
use mcp_gateway::mcp::{registry_from_client, McpClient};
use mcp_gateway::policy::DistributedPolicy;
use mcp_gateway::service::{status, ToolCallService};
use serde_json::{json, Value};

fn ok(id: u64, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

fn initialize_result() -> Value {
    json!({
        "protocolVersion": "2024-11-05",
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "mock-mcp-server", "version": "0.1.0"},
    })
}

fn tools_list_result() -> Value {
    json!({
        "tools": [
            {"name": "filesystem_read_file", "description": "lê um arquivo"},
            {"name": "database_query", "description": "consulta o banco"},
        ]
    })
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Política que permite `filesystem.read_file` para `agent-a`.
fn allowed_policy() -> Arc<DistributedPolicy> {
    let policy = Arc::new(DistributedPolicy::new("default", Duration::from_secs(60)));
    let document = json!({
        "version": 1,
        "rules": {
            "llm_inference": {
                "allowed_agents": ["agent-a"],
                "agent_policies": {
                    "agent-a": {"allowed_security_levels": ["PUBLIC"]}
                }
            },
            "tool_call": {
                "agent_tool_allowlist": {"agent-a": [
                    "filesystem.read_file",
                    "filesystem.write_file",
                    "filesystem_read_file"
                ]},
                "high_risk_tools": [],
                "default_action": "DENY"
            }
        }
    });
    policy
        .ingest_snapshot(&SecurityPolicySnapshot {
            policy_id: "default".into(),
            version: 1,
            policy_json: document.to_string(),
            published_by: "test".into(),
            timestamp_ns: now_ns(),
        })
        .expect("valid policy");
    policy
}

fn request(call_id: &str, tool_name: &str) -> ToolCallRequest {
    ToolCallRequest {
        call_id: call_id.into(),
        request_id: "req-1".into(),
        requester_id: "agent-a".into(),
        tool_name: tool_name.into(),
        arguments_json: r#"{"path":"a.txt"}"#.into(),
        security_level: 0,
        status: status::PENDING,
        created_at_ns: now_ns(),
        ..Default::default()
    }
}

/// Registry MCP alimentado por respostas roteirizadas.
async fn registry(
    responses: Vec<String>,
    timeout: Duration,
) -> (
    mcp_gateway::ToolRegistry,
    std::sync::Arc<tokio::sync::Mutex<McpClient>>,
    FakeTransport,
) {
    let transport = FakeTransport::new(responses);
    let probe = transport.clone();
    let client = McpClient::new(Box::new(transport), timeout);
    let (registry, client) = registry_from_client(client).await.expect("registry");
    (registry, client, probe)
}

fn handshake() -> Vec<String> {
    vec![ok(1, initialize_result()), ok(2, tools_list_result())]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tool_call_aceita_vira_completed_com_o_mesmo_formato_de_result_json() {
    let mut responses = handshake();
    responses.push(ok(
        3,
        json!({
            "content": [{"type": "text", "text": "conteudo do arquivo"}],
            "isError": false,
        }),
    ));
    let (registry, _client, probe) = registry(responses, Duration::from_secs(5)).await;

    let data_space = InMemoryDataSpace::new();
    let service = ToolCallService::with_policy(data_space, registry, allowed_policy());

    let call = service
        .process_one(&request("call-1", "filesystem.read_file"))
        .await
        .expect("process_one");

    assert_eq!(call.status, status::COMPLETED);
    assert_eq!(
        call.result_json, r#"{"result":"conteudo do arquivo"}"#,
        "mesmo formato de result_json do modo nativo"
    );
    assert!(call.error_message.is_empty());
    assert!(call.completed_at_ns > 0);

    // A instância publicada na malha é a mesma (chave = call_id).
    let published = service
        .data_space()
        .read_tool_call("call-1")
        .await
        .expect("read")
        .expect("instância publicada");
    assert_eq!(published.status, status::COMPLETED);
    assert_eq!(published.result_json, r#"{"result":"conteudo do arquivo"}"#);

    // O nome enviado ao servidor MCP é o underscore do barramento com ponto.
    let chamada = probe.last_sent_json().expect("envelope de tools/call");
    assert_eq!(chamada["method"], "tools/call");
    assert_eq!(chamada["params"]["name"], "filesystem_read_file");
    assert_eq!(chamada["params"]["arguments"]["path"], "a.txt");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn is_error_do_servidor_mcp_vira_failed_com_error_message() {
    let mut responses = handshake();
    responses.push(ok(
        3,
        json!({
            "content": [{"type": "text", "text": "segredo do servidor"}],
            "isError": true,
        }),
    ));
    let (registry, _client, _probe) = registry(responses, Duration::from_secs(5)).await;

    let service =
        ToolCallService::with_policy(InMemoryDataSpace::new(), registry, allowed_policy());
    let call = service
        .process_one(&request("call-2", "filesystem.read_file"))
        .await
        .expect("process_one");

    assert_eq!(call.status, status::FAILED);
    assert!(
        !call.error_message.is_empty(),
        "FAILED precisa de error_message"
    );
    assert!(
        !call.error_message.contains("segredo do servidor"),
        "o texto do servidor não pode vazar: {}",
        call.error_message
    );
    assert!(call.result_json.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn timeout_da_chamada_mcp_vira_failed() {
    // Responde o handshake e trava na tools/call: a chamada estoura o timeout.
    let transport = FakeTransport::hanging_after(handshake());
    let probe = transport.clone();
    let client = McpClient::new(Box::new(transport), Duration::from_millis(80));
    let (registry, _client) = registry_from_client(client).await.expect("registry");

    let service =
        ToolCallService::with_policy(InMemoryDataSpace::new(), registry, allowed_policy());
    let call = service
        .process_one(&request("call-3", "filesystem.read_file"))
        .await
        .expect("process_one");

    assert_eq!(call.status, status::FAILED);
    assert!(
        call.error_message.contains("timeout"),
        "error_message deve citar timeout: {}",
        call.error_message
    );
    assert!(probe.sent_json().len() >= 3, "a chamada foi enviada");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tool_que_o_servidor_mcp_nao_anuncia_vira_failed() {
    let mut responses = handshake();
    responses.push(ok(
        3,
        json!({
            "content": [{"type": "text", "text": "conteudo do arquivo"}],
            "isError": false,
        }),
    ));
    let (registry, _client, _probe) = registry(responses, Duration::from_secs(5)).await;

    let service =
        ToolCallService::with_policy(InMemoryDataSpace::new(), registry, allowed_policy());
    let call = service
        .process_one(&request("call-4", "filesystem.read_file"))
        .await
        .expect("process_one");

    assert_eq!(call.status, status::COMPLETED);

    // Uma tool fora do announce não existe no registry do modo cliente MCP
    // (o dispatch falha antes de qualquer chamada ao servidor).
    let call = service
        .process_one(&request("call-5", "filesystem.write_file"))
        .await
        .expect("process_one");
    assert_eq!(call.status, status::FAILED);
    assert!(
        call.error_message.contains("desconhecida"),
        "error_message: {}",
        call.error_message
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nome_sem_ponto_sem_correspondencia_no_registro_vira_failed_sem_chamar_o_servidor() {
    let mut responses = handshake();
    responses.push(ok(
        3,
        json!({
            "content": [{"type": "text", "text": "conteudo do arquivo"}],
            "isError": false,
        }),
    ));
    let (registry, _client, probe) = registry(responses, Duration::from_secs(5)).await;

    let service =
        ToolCallService::with_policy(InMemoryDataSpace::new(), registry, allowed_policy());
    // O agente publicou o nome MCP (sem ponto). O registro tem o nome do
    // barramento (com ponto): não há correspondência e nada é adivinhado.
    let call = service
        .process_one(&request("call-6", "filesystem_read_file"))
        .await
        .expect("process_one");

    assert_eq!(call.status, status::FAILED);
    assert!(
        call.error_message.contains("desconhecida"),
        "error_message: {}",
        call.error_message
    );
    assert!(
        call.error_message.contains("filesystem_read_file"),
        "a mensagem deve dizer qual nome não foi encontrado: {}",
        call.error_message
    );
    let chamadas = probe
        .sent_json()
        .iter()
        .filter(|frame| frame["method"] == "tools/call")
        .count();
    assert_eq!(chamadas, 0, "não deve chamar o servidor MCP");
}
