//! Servidor MCP de exemplo (stdio, JSON-RPC 2.0 delimitado por linha).
//!
//! Serve de **fixture de teste** do transporte stdio do `mcp-gateway` e de
//! referência para subir o gateway contra um servidor MCP de verdade:
//!
//! ```bash
//! # terminal 1 — o servidor MCP
//! cargo run -p mcp-gateway --bin mock-mcp-server
//!
//! # terminal 2 — o gateway como CLIENTE desse servidor
//! cargo run -p mcp-gateway --features dds --bin mcp-gateway -- \
//!     --dds-domain 0 --mcp-server target/debug/mock-mcp-server
//! ```
//!
//! Tools anunciadas: `filesystem_read_file` e `database_query` (no barramento
//! DDS: `filesystem.read_file` e `database.query`). A tool
//! `filesystem_read_file` devolve `isError: true` quando recebe o argumento
//! `{"fail": true}` — usado para exercitar o caminho FAILED.

#![forbid(unsafe_code)]

use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

/// Resultado do `initialize`.
fn initialize_result() -> Value {
    json!({
        "protocolVersion": "2024-11-05",
        "capabilities": {"tools": {}},
        "serverInfo": {
            "name": "mock-mcp-server",
            "version": env!("CARGO_PKG_VERSION"),
        },
    })
}

/// Resultado do `tools/list`.
fn tools_list_result() -> Value {
    json!({
        "tools": [
            {
                "name": "filesystem_read_file",
                "description": "Lê um arquivo e devolve o conteudo",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string"},
                        "fail": {"type": "boolean"},
                    },
                    "required": ["path"],
                },
            },
            {
                "name": "database_query",
                "description": "Executa uma consulta SQL",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "sql": {"type": "string"},
                        "fail": {"type": "boolean"},
                    },
                    "required": ["sql"],
                },
            },
        ]
    })
}

/// Resultado do `tools/call`.
fn tools_call_result(name: &str, arguments: &Value) -> Value {
    let fail = arguments
        .get("fail")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if fail {
        return json!({
            "content": [{"type": "text", "text": format!("falha simulada em {name}")}],
            "isError": true,
        });
    }
    let subject = arguments
        .get("path")
        .or_else(|| arguments.get("sql"))
        .and_then(Value::as_str)
        .unwrap_or("");
    json!({
        "content": [{"type": "text", "text": format!("resultado de {name}: {subject}")}],
        "isError": false,
    })
}

/// Escreve uma resposta JSON-RPC e flusha (o cliente lê linha a linha).
fn respond(output: &mut impl Write, id: &Value, result: Value) {
    let frame = json!({"jsonrpc": "2.0", "id": id, "result": result});
    let _ = writeln!(output, "{frame}");
    let _ = output.flush();
}

/// Escreve uma resposta JSON-RPC de erro.
fn respond_error(output: &mut impl Write, id: &Value, code: i64, message: &str) {
    let frame = json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message},
    });
    let _ = writeln!(output, "{frame}");
    let _ = output.flush();
}

fn main() {
    // Modo de teste (P0-2 do review de 2026-12-18): servidor que NÃO lê stdin.
    // Reproduz o servidor MCP travado que enche o pipe e prenderia todos os
    // chamadores no lock de escrita do gateway.
    if std::env::args().any(|arg| arg == "--no-drain") {
        std::thread::sleep(std::time::Duration::from_secs(600));
        return;
    }

    let stdin = std::io::stdin();
    let stdout = Arc::new(Mutex::new(std::io::stdout()));

    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let id = message.get("id").cloned();

        match method {
            "initialize" => {
                if let Some(id) = &id {
                    let mut out = stdout.lock().expect("stdout lock");
                    respond(&mut *out, id, initialize_result());
                }
            }
            // Notificação: sem resposta.
            "notifications/initialized" => {}
            "tools/list" => {
                if let Some(id) = &id {
                    let mut out = stdout.lock().expect("stdout lock");
                    respond(&mut *out, id, tools_list_result());
                }
            }
            "tools/call" => {
                if let Some(id) = id {
                    let name = message
                        .pointer("/params/name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let arguments = message
                        .pointer("/params/arguments")
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    let delay_ms = arguments
                        .get("delay_ms")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    if delay_ms > 0 {
                        let stdout_clone = Arc::clone(&stdout);
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(delay_ms));
                            let result = tools_call_result(&name, &arguments);
                            let mut out = stdout_clone.lock().expect("stdout lock");
                            respond(&mut *out, &id, result);
                        });
                    } else {
                        let result = tools_call_result(&name, &arguments);
                        let mut out = stdout.lock().expect("stdout lock");
                        respond(&mut *out, &id, result);
                    }
                }
            }
            _ => {
                if let Some(id) = &id {
                    let mut out = stdout.lock().expect("stdout lock");
                    respond_error(&mut *out, id, -32601, "method not found");
                }
            }
        }
    }
}
