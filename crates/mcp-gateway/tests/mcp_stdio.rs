//! Teste do transporte **stdio** de verdade: o gateway conecta num
//! processo servidor MCP real (o binário `mock-mcp-server` do próprio crate),
//! faz o handshake e executa uma tool.
//!
//! Sem rede e sem dependência externa: o servidor MCP é um binário Rust.

use std::time::Duration;

use mcp_gateway::mcp::{connect_registry, McpServerConfig};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn transporte_stdio_fala_com_um_servidor_mcp_de_verdade() {
    let config = McpServerConfig::new(env!("CARGO_BIN_EXE_mock-mcp-server"))
        .with_call_timeout(Duration::from_secs(10));

    let (registry, _client) = connect_registry(&config)
        .await
        .expect("conecta no servidor MCP");

    assert_eq!(
        registry.list_tools(),
        vec![
            "database.query".to_string(),
            "filesystem.read_file".to_string()
        ],
        "registry = tools anunciadas pelo servidor MCP (nome do barramento, com ponto)"
    );

    let saida = registry
        .dispatch("filesystem.read_file", r#"{"path":"a.txt"}"#)
        .await
        .expect("tools/call");
    assert_eq!(saida, "resultado de filesystem_read_file: a.txt");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn is_error_do_servidor_stdio_vira_erro() {
    let config = McpServerConfig::new(env!("CARGO_BIN_EXE_mock-mcp-server"))
        .with_call_timeout(Duration::from_secs(10));
    let (registry, _client) = connect_registry(&config)
        .await
        .expect("conecta no servidor MCP");

    let erro = registry
        .dispatch("filesystem.read_file", r#"{"path":"a.txt","fail":true}"#)
        .await
        .expect_err("isError deve falhar");

    assert_eq!(erro.code(), "MCP_TOOL_FAILED");
    assert!(
        !erro.to_string().contains("falha simulada"),
        "o texto do servidor não pode vazar no erro: {erro}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn programa_inexistente_vira_erro_de_spawn() {
    let config = McpServerConfig::new("mcp-gateway-programa-que-nao-existe-xyz")
        .with_call_timeout(Duration::from_secs(2));

    let erro = match connect_registry(&config).await {
        Ok(_) => panic!("programa inexistente deveria falhar ao iniciar"),
        Err(erro) => erro,
    };

    assert!(
        erro.to_string().contains("falha ao iniciar o servidor MCP"),
        "veio {erro}"
    );
}
