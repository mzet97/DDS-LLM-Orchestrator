//! Cliente MCP (Model Context Protocol) por stdio.
//!
//! Antes desta mudança o binário `mcp-gateway` **executava** as tools nativas
//! (`filesystem.read_file|write_file|list_directory`) e registrava stubs
//! externos (`github.*`, `web.*`, `database.*`, `cicd.*`) que sempre
//! falhavam com `NotConfigured`. Agora o gateway pode ser um **cliente** de
//! um servidor MCP real: o processo filho speaks JSON-RPC 2.0 delimitado por
//! linha e o gateway só encaminha `ToolCall.Request` → `tools/call`.
//!
//! ## Regra única de nomes (barramento DDS ↔ servidor MCP)
//!
//! - **nome no barramento** = nome MCP com o **PRIMEIRO** sublinhado trocado
//!   por ponto (`filesystem_read_file` → `filesystem.read_file`,
//!   `database_query` → `database.query`, `redis_get` → `redis.get`);
//!   nome MCP sem sublinhado (`ping`) fica igual.
//! - **nome MCP** = nome do barramento com **TODOS** os pontos trocados por
//!   sublinhado (`filesystem.read_file` → `filesystem_read_file`).
//!
//! O registro usa a primeira regra (a partir do `tools/list`); o
//! `tools/call` usa a segunda (a partir do `tool_name` do
//! `ToolCall.Request`). Nome fora do registro não é adivinhado: a call
//! falha com `FAILED` + "ferramenta desconhecida".
//!
//! ## Divisão de responsabilidades
//!
//! - `transport`: trait `McpTransport` (enviar/receber UMA linha JSON) +
//!   implementação stdio sobre `tokio::process`;
//! - `client`: o protocolo (handshake, `tools/list`, `tools/call`) e o
//!   mapeamento de nomes entre o barramento DDS e o servidor MCP;
//! - `testing`: transporte falso em memória (usado pelos testes).
//!
//! ## Semântica
//!
//! No modo stdio (`connect_registry`), [`MultiplexedMcpClient`] divide `stdin`/`stdout`
//! em escrita serializada de curta duração + task leitora dedicada que demultiplexa
//! respostas JSON-RPC 2.0 por `id` via `DashMap`, eliminando head-of-line blocking
//! entre chamadas concorrentes. O timeout (`--mcp-call-timeout-ms`, 60 s por padrão)
//! é aplicado independentemente a cada requisição.

mod client;
mod error;
pub mod testing;
mod transport;

pub use client::{
    connect_registry, dds_to_mcp_name, mcp_to_dds_name, registry_from_client, McpClient,
    McpServerInfo, McpTool, McpToolContent, McpToolHandler, McpToolResult, MultiplexedMcpClient,
    MultiplexedMcpToolHandler, DEFAULT_MCP_CALL_TIMEOUT, MCP_CLIENT_NAME, MCP_PROTOCOL_VERSION,
};
pub use error::McpError;
pub use transport::{
    McpServerConfig, McpTransport, StdioReader, StdioTransport, StdioWriter, TransportRecvFuture,
    TransportSendFuture,
};
