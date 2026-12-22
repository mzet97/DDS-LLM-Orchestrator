//! # mcp-gateway
//!
//! Port Rust de `src/orchestrator/mcp_gateway/` (~836 LOC Python): o gateway que
//! expõe **ferramentas** ao barramento DDS via tópico `ToolCall.Request`, com
//! governança por política antes da execução.
//!
//! ## Escopo do port (honesto)
//! - **`FilesystemTool` de verdade** (`filesystem.read_file` / `write_file` /
//!   `list_directory`): substitui o servidor MCP oficial
//!   (`npx @modelcontextprotocol/server-filesystem`) que o Python chamava via
//!   stdio. Mesma semântica de sandbox: tudo restrito a uma raiz, com
//!   `canonicalize` + prefix check contra path traversal (inclui symlinks).
//! - **Framework** `ToolHandler` / `ToolRegistry` / despacho por `tool_name`.
//! - **Governança** fail-closed por snapshot/update DDS versionado.
//! - **Ferramentas externas** (github/web/database/ci-cd): handlers registrados
//!   que retornam `ToolError::NotConfigured` documentando o que falta — as
//!   chamadas de API (httpx/psycopg/bs4) são follow-up, não foram inventadas.
//!
//! ## Modo CLIENTE MCP (`--mcp-server`)
//!
//! Com `--mcp-server PROGRAMA`, o gateway deixa de executar as tools nativas
//! e passa a ser **cliente de um servidor MCP real** (ver `crate::mcp`):
//! o registro passa a ser composto APENAS pelas tools anunciadas por
//! `tools/list`, e cada `ToolCall.Request` aceito vira um `tools/call`
//! (JSON-RPC 2.0 por stdio, timeout por chamada). Sem a flag, o comportamento
//! acima fica intacto. O nome no barramento (`filesystem.read_file`) mapeia no
//! nome MCP (`filesystem_read_file`) trocando `.` por `_`.
//!
//! ## Ciclo request→result (paridade com `main.py` Python)
//! 1. Assina `ToolCall.Request`; ignora tudo que não for `status == PENDING`.
//! 2. Política: se negada → `DENIED` + `"Negado pela politica de seguranca local"`.
//! 3. Senão, escreve `EXECUTING` na **mesma instância** (chave = `call_id`).
//! 4. Despacha para o handler: sucesso → `COMPLETED` + `result_json =
//!    {"result": <string>}`; erro → `FAILED` + `error_message`.
//! 5. Escreve o resultado na mesma instância, com `completed_at_ns` estampado.
//!
//! Compile com `--features dds` para o serviço sobre o CycloneDDS real.

pub mod claim;
pub mod error;
pub mod handler;
pub mod mcp;
pub mod policy;
pub mod service;
pub mod tools;

#[cfg(feature = "dds")]
pub mod dds;

pub use claim::{ClaimDecision, ClaimError, ClaimStore, FileClaimStore, MemoryClaimStore, OwnerId};
pub use error::ToolError;
pub use handler::{ToolHandler, ToolRegistry};
pub use mcp::{
    dds_to_mcp_name, mcp_to_dds_name, McpClient, McpError, McpServerConfig, McpToolHandler,
    McpTransport, StdioTransport,
};
pub use policy::{DenialReason, DistributedPolicy, PolicyDecision, PolicyIngestError};
pub use service::{ServiceError, ToolCallService};
pub use tools::{ExternalTool, FilesystemTool};
