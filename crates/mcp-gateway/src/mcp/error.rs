//! Erros do cliente MCP (transporte stdio + JSON-RPC 2.0).
//!
//! As mensagens são deliberadamente **curtas e sem conteúdo**: o texto que
//! chega em `error_message` no tópico `ToolCall.Request` é observável por
//! qualquer participante do barramento, então nunca carrega argumentos da
//! chamada, conteúdo de arquivo ou material de credencial. O servidor MCP
//! pode devolver texto arbitrário em `content[]` — esse texto NÃO entra na
//! mensagem de erro (só o resultado de sucesso vira `result_json`).

use std::time::Duration;

/// Falha na comunicação com o servidor MCP.
#[derive(Debug, thiserror::Error)]
pub enum McpError {
    /// Falha de E/S no pipes do processo filho.
    #[error("falha de E/S no transporte MCP: {0}")]
    Io(#[from] std::io::Error),

    /// O servidor MCP encerrou a saída (EOF) — processo morreu ou fechou o pipe.
    #[error("servidor MCP encerrou a saida (EOF)")]
    Eof,

    /// Resposta que não é JSON-RPC 2.0 válido.
    #[error("resposta MCP invalida: {0}")]
    Protocol(String),

    /// Resposta JSON-RPC com o campo `error` preenchido.
    #[error("erro do servidor MCP (code {code}): {message}")]
    Server {
        /// Código JSON-RPC do erro.
        code: i64,
        /// Mensagem do servidor (truncada).
        message: String,
    },

    /// O servidor não respondeu dentro do timeout da chamada.
    #[error("timeout de {0:?} aguardando o servidor MCP")]
    Timeout(Duration),

    /// `tools/list` não devolveu a lista de ferramentas.
    #[error("resposta MCP invalida: {0}")]
    InvalidResult(String),

    /// O programa do servidor MCP não pôde ser iniciado.
    #[error("falha ao iniciar o servidor MCP: {0}")]
    Spawn(String),
}
