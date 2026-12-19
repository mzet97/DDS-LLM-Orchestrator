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

/// P0-2 (review 2026-12-18): um servidor MCP que para de ler stdin enchia o
/// pipe e deixava **todo** chamador concorrente preso em `writer.lock().await`
/// para sempre — sem timeout, sem erro e sem log. Agora a escrita tem timeout
/// e o filho é encerrado, destravando os chamadores enfileirados.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn servidor_que_nao_le_stdin_nao_trava_o_gateway() {
    use mcp_gateway::mcp::{McpError, MultiplexedMcpClient, StdioTransport};
    use serde_json::json;

    let transport = StdioTransport::spawn(
        env!("CARGO_BIN_EXE_mock-mcp-server"),
        &["--no-drain".to_string()],
    )
    .await
    .expect("spawn do servidor MCP");
    let client =
        MultiplexedMcpClient::from_stdio(transport, Duration::from_secs(2)).expect("from_stdio");

    // Payload grande: estoura o buffer do pipe (~64 KiB) e a escrita bloqueia.
    let grande = "a".repeat(1_000_000);
    let t0 = std::time::Instant::now();
    let resultado = tokio::time::timeout(
        Duration::from_secs(30),
        client.call_tool("filesystem_read_file", json!({ "path": grande })),
    )
    .await
    .expect("nao pode travar para sempre");
    let erro = resultado.expect_err("servidor sem drenar stdin deve falhar");
    assert!(
        matches!(erro, McpError::Timeout(_)),
        "esperava timeout da escrita, veio {erro:?}"
    );
    assert!(
        t0.elapsed() < Duration::from_secs(30),
        "a falha tem de ser por timeout, nao por travamento"
    );

    // Chamada seguinte: o filho foi encerrado pelo timeout de ESCRITA, então
    // falha rápido com `Eof` em vez de herdar o pipe cheio. Exigir `Eof` (e não
    // `Timeout`) é o que prova que o caminho exercitado foi o da escrita — se
    // fosse só o timeout de resposta, o cliente continuaria vivo.
    let segunda = tokio::time::timeout(
        Duration::from_secs(30),
        client.call_tool("filesystem_read_file", json!({ "path": "a.txt" })),
    )
    .await
    .expect("segunda chamada nao pode travar")
    .expect_err("cliente encerrado deve falhar");
    assert!(
        matches!(segunda, McpError::Eof),
        "esperava Eof (filho encerrado pelo timeout de escrita), veio {segunda:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chamadas_concorrentes_multiplexam_fora_de_ordem_no_stdio() {
    let config = McpServerConfig::new(env!("CARGO_BIN_EXE_mock-mcp-server"))
        .with_call_timeout(Duration::from_secs(10));
    let (registry, _client) = connect_registry(&config)
        .await
        .expect("conecta no servidor MCP");

    let registry = std::sync::Arc::new(registry);
    let r1 = std::sync::Arc::clone(&registry);
    let r2 = std::sync::Arc::clone(&registry);

    let t0 = std::time::Instant::now();
    let slow = tokio::spawn(async move {
        let out = r1
            .dispatch(
                "filesystem.read_file",
                r#"{"path":"slow.txt","delay_ms":140}"#,
            )
            .await
            .expect("slow ok");
        (out, t0.elapsed())
    });
    // Pequeno atraso para garantir que a requisição lenta saia primeiro no pipe.
    tokio::time::sleep(Duration::from_millis(15)).await;
    let fast = tokio::spawn(async move {
        let out = r2
            .dispatch("database.query", r#"{"sql":"SELECT 1","delay_ms":10}"#)
            .await
            .expect("fast ok");
        (out, t0.elapsed())
    });

    let (slow_res, fast_res) = tokio::join!(slow, fast);
    let (slow_out, slow_at) = slow_res.expect("join slow");
    let (fast_out, fast_at) = fast_res.expect("join fast");

    assert_eq!(slow_out, "resultado de filesystem_read_file: slow.txt");
    assert_eq!(fast_out, "resultado de database_query: SELECT 1");
    assert!(
        fast_at < slow_at,
        "chamada rapida ({fast_at:?}) deveria terminar antes da lenta ({slow_at:?}) sem head-of-line blocking"
    );
}

/// P2 (review de 2026-12-18): `recv_line` é cancelável no MEIO de uma linha.
///
/// O servidor escreve a primeira resposta em dois pedaços separados por uma
/// pausa; a leitura é cancelada (timeout curto) depois do primeiro pedaço. O
/// pedaço já lido tem de ficar no transporte: a leitura seguinte devolve a
/// linha INTEIRA. Com o buffer local de antes, ela devolvia só a segunda
/// metade — JSON truncado, stream dessincronizado.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn linha_partida_sobrevive_ao_cancelamento_no_meio_da_leitura() {
    use mcp_gateway::mcp::{McpTransport, StdioTransport};

    let mut transport = StdioTransport::spawn(
        env!("CARGO_BIN_EXE_mock-mcp-server"),
        &["--split-first-response".to_string(), "400".to_string()],
    )
    .await
    .expect("sobe o mock-mcp-server");

    transport
        .send_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#)
        .await
        .expect("envia");

    // Cancela a leitura enquanto a linha está pela metade (o servidor ainda
    // vai levar ~400 ms para escrever o resto).
    let cancelada = tokio::time::timeout(Duration::from_millis(100), transport.recv_line()).await;
    assert!(cancelada.is_err(), "a leitura não devia ter terminado");

    // De onde parou: a linha inteira, com o JSON válido.
    let line = tokio::time::timeout(Duration::from_secs(10), transport.recv_line())
        .await
        .expect("a segunda metade chega")
        .expect("linha completa");
    let message: serde_json::Value = serde_json::from_str(&line)
        .unwrap_or_else(|error| panic!("JSON truncado: {error}; linha: {line}"));
    assert_eq!(message["id"], 1);
    assert_eq!(message["result"]["serverInfo"]["name"], "mock-mcp-server");

    // E o stream segue sincronizado: a próxima resposta é outra linha inteira.
    transport
        .send_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#)
        .await
        .expect("envia");
    let line = tokio::time::timeout(Duration::from_secs(10), transport.recv_line())
        .await
        .expect("tools/list chega")
        .expect("linha completa");
    let message: serde_json::Value = serde_json::from_str(&line)
        .unwrap_or_else(|error| panic!("JSON truncado: {error}; linha: {line}"));
    assert_eq!(message["id"], 2);

    let _ = transport.shutdown().await;
}
