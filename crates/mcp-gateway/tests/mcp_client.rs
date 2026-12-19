//! Testes do cliente MCP: handshake, `tools/list`, mapeamento de nomes,
//! `tools/call` (sucesso / `isError` / timeout / servidor morto).
//!
//! Tudo aqui roda sem rede e sem servidor externo: o transporte é a
//! `FakeTransport` (respostas roteirizadas em memória).

use std::time::Duration;

use mcp_gateway::mcp::testing::FakeTransport;
use mcp_gateway::mcp::{
    dds_to_mcp_name, mcp_to_dds_name, registry_from_client, McpClient, McpError, McpToolHandler,
    MCP_PROTOCOL_VERSION,
};
use mcp_gateway::{ToolError, ToolHandler};
use serde_json::{json, Value};

/// Resposta JSON-RPC de sucesso para o `id` dado.
fn ok(id: u64, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

/// Resultado do `initialize`.
fn initialize_result() -> Value {
    json!({
        "protocolVersion": "2024-11-05",
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "mock-mcp-server", "version": "0.1.0"},
    })
}

/// Resultado do `tools/list` com duas tools.
fn tools_list_result() -> Value {
    json!({
        "tools": [
            {
                "name": "filesystem_read_file",
                "description": "lê um arquivo",
                "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}},
            },
            {
                "name": "database_query",
                "description": "consulta o banco",
                "inputSchema": {"type": "object", "properties": {"sql": {"type": "string"}}},
            },
        ]
    })
}

/// Respostas do handshake + tools/list (ids 1 e 2 na ordem do cliente).
fn handshake_responses() -> Vec<String> {
    vec![ok(1, initialize_result()), ok(2, tools_list_result())]
}

fn client_with(transport: FakeTransport, timeout: Duration) -> McpClient {
    McpClient::new(Box::new(transport), timeout)
}

#[tokio::test]
async fn initialize_faz_handshake_e_anuncia_protocolo_e_client_info() {
    let transport = FakeTransport::new(vec![ok(1, initialize_result())]);
    let probe = transport.clone();
    let mut client = client_with(transport, Duration::from_secs(5));

    let info = client.initialize().await.expect("initialize");

    assert_eq!(info.server_name, "mock-mcp-server");
    assert_eq!(info.protocol_version, MCP_PROTOCOL_VERSION);

    let sent = probe.sent_json();
    assert_eq!(sent.len(), 2, "initialize + notifications/initialized");

    let initialize = &sent[0];
    assert_eq!(initialize["jsonrpc"], "2.0");
    assert_eq!(initialize["method"], "initialize");
    assert_eq!(initialize["params"]["protocolVersion"], "2024-11-05");
    assert_eq!(
        initialize["params"]["capabilities"],
        json!({}),
        "capabilities do cliente é vazio"
    );
    assert_eq!(initialize["params"]["clientInfo"]["name"], "mcp-gateway");
    assert!(initialize["id"].is_number(), "requisição precisa de id");

    let initialized = &sent[1];
    assert_eq!(initialized["method"], "notifications/initialized");
    assert!(
        initialized.get("id").is_none(),
        "notificação não leva id: {initialized}"
    );
}

#[tokio::test]
async fn tools_list_devolve_as_tools_anunciadas() {
    let transport = FakeTransport::new(handshake_responses());
    let probe = transport.clone();
    let mut client = client_with(transport, Duration::from_secs(5));

    client.initialize().await.expect("initialize");
    let tools = client.list_tools().await.expect("tools/list");

    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(names, vec!["filesystem_read_file", "database_query"]);
    assert_eq!(
        tools[0].description.as_deref(),
        Some("lê um arquivo"),
        "descrição vai junto"
    );
    assert!(tools[0].input_schema.is_some(), "inputSchema vai junto");

    let sent = probe.sent_json();
    assert_eq!(sent[2]["method"], "tools/list");
}

#[test]
fn mapeamento_de_nome_segue_a_regra_unica() {
    assert_eq!(
        dds_to_mcp_name("filesystem.read_file"),
        "filesystem_read_file"
    );
    assert_eq!(dds_to_mcp_name("database.query"), "database_query");
    assert_eq!(
        mcp_to_dds_name("filesystem_read_file"),
        "filesystem.read_file"
    );
    assert_eq!(mcp_to_dds_name("database_query"), "database.query");
    assert_eq!(
        mcp_to_dds_name("cicd_list_workflows"),
        "cicd.list_workflows",
        "só o PRIMEIRO underscore vira ponto (namespace)"
    );

    // Ida e volta preserva o nome para a família canônica.
    for name in [
        "filesystem_read_file",
        "database_query",
        "github_search_code",
    ] {
        assert_eq!(dds_to_mcp_name(&mcp_to_dds_name(name)), name);
    }
}

#[tokio::test]
async fn registry_registra_somente_as_tools_anunciadas_pelo_servidor_mcp() {
    let transport = FakeTransport::new(handshake_responses());
    let client = client_with(transport, Duration::from_secs(5));

    let (registry, _client) = registry_from_client(client).await.expect("registry");

    assert_eq!(
        registry.list_tools(),
        vec![
            "database.query".to_string(),
            "filesystem.read_file".to_string()
        ],
        "o nome no barramento é o nome MCP com ponto"
    );
    // As tools nativas e os stubs externos NÃO são registrados neste modo.
    for ausente in [
        "filesystem.write_file",
        "filesystem.list_directory",
        "github.search_code",
        "web.fetch",
        "database.execute",
        "cicd.trigger_workflow",
    ] {
        assert!(
            !registry.contains(ausente),
            "{ausente} não pode estar registrado no modo cliente MCP"
        );
    }
}

#[tokio::test]
async fn tools_call_bem_sucedido_devolve_o_texto_da_tool() {
    let mut responses = handshake_responses();
    responses.push(ok(
        3,
        json!({
            "content": [{"type": "text", "text": "conteudo do arquivo"}],
            "isError": false,
        }),
    ));
    let transport = FakeTransport::new(responses);
    let probe = transport.clone();
    let client = client_with(transport, Duration::from_secs(5));
    let (registry, _client) = registry_from_client(client).await.expect("registry");

    let saida = registry
        .dispatch("filesystem.read_file", r#"{"path":"a.txt"}"#)
        .await
        .expect("tools/call");

    assert_eq!(saida, "conteudo do arquivo");

    // O nome enviado ao servidor MCP é o underscore (não o do barramento).
    let chamada = probe.last_sent_json().expect("envelope de tools/call");
    assert_eq!(chamada["method"], "tools/call");
    assert_eq!(chamada["params"]["name"], "filesystem_read_file");
    assert_eq!(chamada["params"]["arguments"]["path"], "a.txt");
}

#[tokio::test]
async fn tools_call_usa_o_nome_mcp_derivado_do_nome_do_barramento() {
    // O servidor anuncia redis_get; no barramento a tool é redis.get.
    let mut responses = vec![
        ok(1, initialize_result()),
        ok(2, json!({"tools": [{"name": "redis_get"}]})),
    ];
    responses.push(ok(
        3,
        json!({
            "content": [{"type": "text", "text": "valor"}],
            "isError": false,
        }),
    ));
    let transport = FakeTransport::new(responses);
    let probe = transport.clone();
    let client = client_with(transport, Duration::from_secs(5));
    let (registry, _client) = registry_from_client(client).await.expect("registry");

    assert_eq!(
        registry.list_tools(),
        vec!["redis.get".to_string()],
        "o nome no barramento deriva do nome MCP pelo primeiro sublinhado"
    );

    let saida = registry
        .dispatch("redis.get", r#"{"key":"k"}"#)
        .await
        .expect("tools/call");
    assert_eq!(saida, "valor");

    let chamada = probe.last_sent_json().expect("envelope de tools/call");
    assert_eq!(
        chamada["params"]["name"], "redis_get",
        "o tools/call usa o nome MCP derivado do nome do barramento"
    );
}

#[tokio::test]
async fn tools_call_normaliza_o_nome_mcp_pela_regra_do_barramento() {
    // O nome MCP é SEMPRE o nome do barramento com todos os pontos trocados
    // por sublinhado (o nome MCP do protocolo é underscore-only). Mesmo que o
    // servidor anuncie um nome com ponto, quem é chamado no tools/call é o
    // nome derivado pela regra — não o nome anunciado.
    let mut responses = vec![
        ok(1, initialize_result()),
        ok(2, json!({"tools": [{"name": "ping.read"}]})),
    ];
    responses.push(ok(
        3,
        json!({
            "content": [{"type": "text", "text": "conteudo"}],
            "isError": false,
        }),
    ));
    let transport = FakeTransport::new(responses);
    let probe = transport.clone();
    let client = client_with(transport, Duration::from_secs(5));
    let (registry, _client) = registry_from_client(client).await.expect("registry");

    assert_eq!(
        registry.list_tools(),
        vec!["ping.read".to_string()],
        "sem sublinhado no nome MCP, o nome do barramento fica igual"
    );

    registry
        .dispatch("ping.read", "{}")
        .await
        .expect("tools/call");

    let chamada = probe.last_sent_json().expect("envelope de tools/call");
    assert_eq!(
        chamada["params"]["name"], "ping_read",
        "nome MCP = nome do barramento com todos os pontos trocados por sublinhado"
    );
}

#[tokio::test]
async fn nome_sem_ponto_sem_correspondencia_no_registro_nao_e_adivinhado() {
    let transport = FakeTransport::new(handshake_responses());
    let probe = transport.clone();
    let client = client_with(transport, Duration::from_secs(5));
    let (registry, _client) = registry_from_client(client).await.expect("registry");

    // O agente poderia publicar filesystem_read_file (sem ponto). O registro
    // tem filesystem.read_file — não há correspondência: não se adivinha.
    let erro = registry
        .dispatch("filesystem_read_file", "{}")
        .await
        .expect_err("nome sem ponto não pode ser adivinhado");

    assert!(matches!(erro, ToolError::UnknownTool(_)), "veio {erro:?}");
    assert_eq!(erro.code(), "UNKNOWN_TOOL");
    assert!(
        erro.to_string().contains("filesystem_read_file"),
        "a mensagem deve dizer qual nome não foi encontrado: {erro}"
    );
    let chamadas = probe
        .sent_json()
        .iter()
        .filter(|frame| frame["method"] == "tools/call")
        .count();
    assert_eq!(chamadas, 0, "não deve chamar o servidor MCP");
}

#[tokio::test]
async fn is_error_do_servidor_vira_erro_do_handler() {
    let mut responses = handshake_responses();
    responses.push(ok(
        3,
        json!({
            "content": [{"type": "text", "text": "falha interna"}],
            "isError": true,
        }),
    ));
    let transport = FakeTransport::new(responses);
    let client = client_with(transport, Duration::from_secs(5));
    let (registry, _client) = registry_from_client(client).await.expect("registry");

    let erro = registry
        .dispatch("filesystem.read_file", "{}")
        .await
        .expect_err("isError deve falhar");

    assert!(matches!(erro, ToolError::McpToolFailed(_)), "veio {erro:?}");
    assert_eq!(erro.code(), "MCP_TOOL_FAILED");
    assert!(
        !erro.to_string().contains("falha interna"),
        "o texto do servidor não pode vazar no erro: {erro}"
    );
}

#[tokio::test]
async fn timeout_da_chamada_vira_erro() {
    // Responde o handshake e trava na tools/call: a chamada estoura o timeout.
    let transport = FakeTransport::hanging_after(handshake_responses());
    let client = client_with(transport, Duration::from_millis(80));
    let (registry, _client) = registry_from_client(client).await.expect("registry");

    let erro = registry
        .dispatch("filesystem.read_file", "{}")
        .await
        .expect_err("timeout deve falhar");

    assert!(matches!(erro, ToolError::Mcp(_)), "veio {erro:?}");
    assert_eq!(erro.code(), "MCP_ERROR");
    assert!(
        erro.to_string().contains("timeout"),
        "mensagem deve citar timeout: {erro}"
    );
}

#[tokio::test]
async fn servidor_que_nao_responde_vira_erro() {
    // O servidor fecha a saída depois do handshake: o `tools/call` leva EOF.
    let mut responses = handshake_responses();
    responses.push(ok(3, json!({"content": [], "isError": false})));
    let transport = FakeTransport::new(responses);
    let client = client_with(transport, Duration::from_secs(5));
    let (registry, _client) = registry_from_client(client).await.expect("registry");

    // Esgota a resposta roteirizada: a próxima leitura devolve EOF.
    let _ = registry
        .dispatch("filesystem.read_file", "{}")
        .await
        .expect("primeira chamada");
    let erro = registry
        .dispatch("filesystem.read_file", "{}")
        .await
        .expect_err("EOF deve falhar");

    assert!(matches!(erro, ToolError::Mcp(_)), "veio {erro:?}");
    assert!(
        erro.to_string().contains("EOF"),
        "mensagem deve citar EOF: {erro}"
    );
}

#[tokio::test]
async fn error_json_rpc_do_servidor_vira_erro_com_codigo() {
    let mut responses = handshake_responses();
    responses.push(
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "error": {"code": -32601, "message": "method not found"},
        })
        .to_string(),
    );
    let transport = FakeTransport::new(responses);
    let client = client_with(transport, Duration::from_secs(5));
    let (registry, _client) = registry_from_client(client).await.expect("registry");

    let erro = registry
        .dispatch("filesystem.read_file", "{}")
        .await
        .expect_err("erro JSON-RPC deve falhar");

    assert!(matches!(erro, ToolError::Mcp(_)), "veio {erro:?}");
    assert!(
        erro.to_string().contains("-32601"),
        "mensagem deve citar o código: {erro}"
    );
}

#[tokio::test]
async fn arguments_json_invalido_vira_invalid_arguments() {
    let transport = FakeTransport::new(handshake_responses());
    let client = client_with(transport, Duration::from_secs(5));
    let (registry, _client) = registry_from_client(client).await.expect("registry");

    let erro = registry
        .dispatch("filesystem.read_file", "{nao é json}")
        .await
        .expect_err("JSON inválido deve falhar");

    assert!(
        matches!(erro, ToolError::InvalidArguments(_)),
        "veio {erro:?}"
    );
    assert_eq!(erro.code(), "INVALID_ARGUMENTS");
}

#[tokio::test]
async fn tool_inesistente_no_servidor_mcp_vira_unknown_tool() {
    let transport = FakeTransport::new(handshake_responses());
    let client = client_with(transport, Duration::from_secs(5));
    let (registry, _client) = registry_from_client(client).await.expect("registry");

    let erro = registry
        .dispatch("filesystem.write_file", "{}")
        .await
        .expect_err("tool fora do announce");

    assert!(matches!(erro, ToolError::UnknownTool(_)), "veio {erro:?}");
    assert_eq!(erro.code(), "UNKNOWN_TOOL");
}

#[tokio::test]
async fn handler_expoe_o_nome_ponto_no_barramento_e_o_underscore_no_mcp() {
    let handler = McpToolHandler::new(
        std::sync::Arc::new(tokio::sync::Mutex::new(client_with(
            FakeTransport::hanging(),
            Duration::from_millis(10),
        ))),
        "filesystem_read_file",
    );
    assert_eq!(handler.name(), "filesystem.read_file");
    assert_eq!(handler.mcp_name(), "filesystem_read_file");
    assert_eq!(handler.dds_name(), "filesystem.read_file");
}

#[tokio::test]
async fn cliente_com_timeout_curto_nao_entra_em_loop_infinito() {
    let transport = FakeTransport::hanging();
    let mut client = client_with(transport, Duration::from_millis(50));

    let erro = client
        .initialize()
        .await
        .expect_err("initialize sem resposta deve estourar o timeout");

    assert!(matches!(erro, McpError::Timeout(_)), "veio {erro:?}");
}

/// P2 (review de 2026-12-18): a ESCRITA também tem timeout no cliente legado.
/// Sem ele, um servidor MCP que para de ler o stdin enche o pipe e o chamador
/// fica preso em `send_line` para sempre — fora do timeout da chamada.
#[tokio::test]
async fn escrita_que_trava_estoura_timeout_e_o_cliente_fica_morto() {
    let transport = FakeTransport::write_hanging();
    let mut client = client_with(transport, Duration::from_millis(50));
    let started = std::time::Instant::now();

    // Sem o timeout de escrita, `initialize` nunca voltaria.
    let erro = tokio::time::timeout(Duration::from_secs(5), client.initialize())
        .await
        .expect("initialize tem de voltar")
        .expect_err("escrita travada deve estourar o timeout");

    assert!(matches!(erro, McpError::Timeout(_)), "veio {erro:?}");
    assert!(started.elapsed() < Duration::from_secs(4));
    assert!(
        client.is_write_dead(),
        "o cliente esta morto depois do estouro"
    );

    // Morto não escreve de novo: falha na hora, sem esperar timeout.
    let started = std::time::Instant::now();
    let erro2 = tokio::time::timeout(Duration::from_secs(5), client.initialize())
        .await
        .expect("initialize morto tem de voltar")
        .expect_err("cliente morto");
    assert!(matches!(erro2, McpError::Eof), "veio {erro2:?}");
    assert!(started.elapsed() < Duration::from_millis(400));
}

/// A notificação `notifications/initialized` também passa pelo timeout de
/// escrita — e o cliente só fica `initialized` depois de ela ser enviada.
#[tokio::test]
async fn notificacao_do_handshake_tambem_tem_timeout_de_escrita() {
    // A 1ª escrita (o `initialize`) passa; o pipe enche antes da notificação.
    let transport = FakeTransport::write_hanging_after(1, vec![ok(1, initialize_result())]);
    let mut client = client_with(transport, Duration::from_millis(50));

    let erro = tokio::time::timeout(Duration::from_secs(5), client.initialize())
        .await
        .expect("initialize tem de voltar")
        .expect_err("a notificação trava no pipe cheio");

    assert!(matches!(erro, McpError::Timeout(_)), "veio {erro:?}");
    assert!(!client.is_initialized());
    assert!(client.is_write_dead());
}
