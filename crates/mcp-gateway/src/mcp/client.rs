//! Cliente MCP: `initialize` → `notifications/initialized` → `tools/list` →
//! `tools/call`, em JSON-RPC 2.0 delimitado por linha.
//!
//! ## Mapeamento de nomes (barramento DDS ↔ servidor MCP)
//!
//! O barramento DDS usa nome com ponto (`filesystem.read_file`); o servidor
//! MCP usa nome com underscore (`filesystem_read_file`). A conversão canônica
//! é `dds_to_mcp_name`: troca `.` por `_`. O caminho inverso
//! (`mcp_to_dds_name`) troca o **primeiro** `_` por `.` — o nome MCP
//! anuncia o namespace como prefixo (`filesystem_read_file` →
//! `filesystem.read_file`), e é essa forma pontuada que o agente publica
//! no tópico.
//!
//! O nome MCP original announceado pelo servidor é SEMPRE preservado no
//! handler: ele é o que vai no `tools/call`. O nome pontuado é só a chave de
//! registro no `ToolRegistry` (o que o agente usa no barramento).

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::error::ToolError;
use crate::handler::{ToolFuture, ToolHandler, ToolRegistry};

use super::error::McpError;
use super::transport::{McpServerConfig, McpTransport, StdioTransport};

/// Versão do protocolo MCP negociada no `initialize`.
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// Timeout padrão por chamada ao servidor MCP (60 s).
pub const DEFAULT_MCP_CALL_TIMEOUT: Duration = Duration::from_secs(60);

/// Nome do cliente MCP anunciado no `initialize`.
pub const MCP_CLIENT_NAME: &str = "mcp-gateway";

/// **Regra única de nomes** (barramento DDS ↔ servidor MCP).
///
/// Nome MCP = nome do barramento com **TODOS** os pontos trocados por
/// sublinhado: `filesystem.read_file` → `filesystem_read_file`,
/// `redis.get` → `redis_get`.
pub fn dds_to_mcp_name(tool_name: &str) -> String {
    tool_name.replace('.', "_")
}

/// **Regra única de nomes** (barramento DDS ↔ servidor MCP), sentido inverso.
///
/// Nome no barramento = nome MCP com o **PRIMEIRO** sublinhado trocado por
/// ponto: `filesystem_read_file` → `filesystem.read_file`,
/// `database_query` → `database.query`, `redis_get` → `redis.get`.
/// Nome MCP **sem** sublinhado (`ping`) fica igual.
pub fn mcp_to_dds_name(tool_name: &str) -> String {
    match tool_name.find('_') {
        Some(index) => format!("{}.{}", &tool_name[..index], &tool_name[index + 1..]),
        None => tool_name.to_string(),
    }
}

/// Identificação do servidor MCP (resposta do `initialize`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpServerInfo {
    /// `protocolVersion` devolvido pelo servidor.
    pub protocol_version: String,
    /// `serverInfo.name`.
    pub server_name: String,
    /// `serverInfo.version`.
    pub server_version: String,
}

/// Ferramenta anunciada por `tools/list`.
#[derive(Debug, Clone)]
pub struct McpTool {
    /// Nome no servidor MCP (ex.: `filesystem_read_file`).
    pub name: String,
    /// Descrição human-readable (opcional).
    pub description: Option<String>,
    /// JSON Schema dos argumentos (opcional).
    pub input_schema: Option<Value>,
}

/// Item de `content[]` na resposta de `tools/call`.
#[derive(Debug, Clone)]
pub struct McpToolContent {
    /// Tipo do item (`text`, `image`, ...).
    pub kind: String,
    /// Texto do item (só `type == "text"`).
    pub text: Option<String>,
}

/// Resultado de `tools/call`.
#[derive(Debug, Clone, Default)]
pub struct McpToolResult {
    /// Conteúdo devolvido pelo servidor.
    pub content: Vec<McpToolContent>,
    /// `isError` do servidor (`true` = a ferramenta falhou).
    pub is_error: bool,
}

impl McpToolResult {
    /// Concatena os itens de texto (separados por `\\n`).
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|item| item.text.as_deref())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Cliente MCP sobre um `McpTransport`.
pub struct McpClient {
    transport: Box<dyn McpTransport>,
    next_id: u64,
    call_timeout: Duration,
    client_name: String,
    initialized: bool,
}

impl McpClient {
    /// Cria um cliente sobre o transporte dado.
    pub fn new(transport: Box<dyn McpTransport>, call_timeout: Duration) -> Self {
        Self {
            transport,
            next_id: 0,
            call_timeout,
            client_name: MCP_CLIENT_NAME.to_string(),
            initialized: false,
        }
    }

    /// Sobrescreve o `clientInfo.name` anunciado no `initialize`.
    #[must_use]
    pub fn with_client_name(mut self, name: impl Into<String>) -> Self {
        self.client_name = name.into();
        self
    }

    /// `true` depois do handshake `initialize` + `notifications/initialized`.
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Timeout aplicado a cada requisição.
    pub fn call_timeout(&self) -> Duration {
        self.call_timeout
    }

    /// Handshake MCP: `initialize` (protocolVersion `2024-11-05`,
    /// capabilities vazias, clientInfo) seguido da notificação
    /// `notifications/initialized`.
    pub async fn initialize(&mut self) -> Result<McpServerInfo, McpError> {
        let params = json!({
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {
                "name": self.client_name,
                "version": env!("CARGO_PKG_VERSION"),
            },
        });
        let result = self.request("initialize", params).await?;
        let notification = Self::notification_frame("notifications/initialized", json!({}));
        self.transport.send_line(&notification).await?;
        self.initialized = true;
        Ok(McpServerInfo {
            protocol_version: result
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            server_name: result
                .get("serverInfo")
                .and_then(|info| info.get("name"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            server_version: result
                .get("serverInfo")
                .and_then(|info| info.get("version"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        })
    }

    /// Lista as ferramentas anunciadas pelo servidor (`tools/list`).
    pub async fn list_tools(&mut self) -> Result<Vec<McpTool>, McpError> {
        let result = self.request("tools/list", json!({})).await?;
        let tools = result
            .get("tools")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                McpError::InvalidResult("tools/list sem a lista de ferramentas".to_string())
            })?;
        Ok(tools
            .iter()
            .filter_map(|tool| {
                let name = tool.get("name").and_then(Value::as_str)?.to_string();
                Some(McpTool {
                    name,
                    description: tool
                        .get("description")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    input_schema: tool.get("inputSchema").cloned(),
                })
            })
            .collect())
    }

    /// Executa uma ferramenta no servidor MCP (`tools/call`).
    ///
    /// `arguments` é o objeto JSON de argumentos (o `arguments_json` do
    /// `ToolCall.Request` já decodificado).
    pub async fn call_tool(
        &mut self,
        name: &str,
        arguments: Value,
    ) -> Result<McpToolResult, McpError> {
        let params = json!({ "name": name, "arguments": arguments });
        let result = self.request("tools/call", params).await?;
        let content = result
            .get("content")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|item| McpToolContent {
                        kind: item
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or("text")
                            .to_string(),
                        text: item.get("text").and_then(Value::as_str).map(str::to_string),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let is_error = result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(McpToolResult { content, is_error })
    }

    /// Encerra o transporte (fecha o stdin e encerra o processo filho).
    pub async fn shutdown(&mut self) -> Result<(), McpError> {
        self.transport.shutdown().await
    }

    /// Envelope JSON-RPC 2.0 de requisição (com `id` incremental).
    fn request_frame(&mut self, method: &str, params: Value) -> (u64, String) {
        self.next_id += 1;
        let id = self.next_id;
        let frame = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        })
        .to_string();
        (id, frame)
    }

    /// Envelope JSON-RPC 2.0 de notificação (sem `id`).
    fn notification_frame(method: &str, params: Value) -> String {
        json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        })
        .to_string()
    }

    /// Envia a requisição e espera a resposta correspondente (com timeout).
    async fn request(&mut self, method: &str, params: Value) -> Result<Value, McpError> {
        let (id, frame) = self.request_frame(method, params);
        self.transport.send_line(&frame).await?;
        match tokio::time::timeout(self.call_timeout, self.await_response(id)).await {
            Ok(result) => result,
            Err(_) => Err(McpError::Timeout(self.call_timeout)),
        }
    }

    /// Aguarda a resposta com o `id` esperado, ignorando notificações do
    /// servidor e respostas de chamadas anteriores (ex.: expiradas por timeout).
    async fn await_response(&mut self, id: u64) -> Result<Value, McpError> {
        loop {
            let line = self.transport.recv_line().await?;
            let message: Value = serde_json::from_str(&line).map_err(|error| {
                McpError::Protocol(format!("JSON invalido do servidor MCP: {error}"))
            })?;
            let Some(message_id) = message.get("id") else {
                // Notificacao do servidor (sem id): nao e a resposta esperada.
                continue;
            };
            if !id_matches(message_id, id) {
                continue;
            }
            if let Some(error) = message.get("error") {
                let code = error
                    .get("code")
                    .and_then(Value::as_i64)
                    .unwrap_or_default();
                let text = error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("erro desconhecido");
                return Err(McpError::Server {
                    code,
                    message: truncate(text, 200),
                });
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

/// `true` se o `id` da mensagem corresponde ao esperado (número ou string).
fn id_matches(message_id: &Value, id: u64) -> bool {
    message_id.as_u64() == Some(id) || message_id.as_str() == Some(id.to_string().as_str())
}

/// Trunca texto de erro do servidor (nunca inclui conteúdo de arquivo).
fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut truncated: String = text.chars().take(max).collect();
    truncated.push('…');
    truncated
}

/// Handler que encaminha uma tool do barramento DDS para o servidor MCP.
pub struct McpToolHandler {
    dds_name: String,
    mcp_name: String,
    client: Arc<Mutex<McpClient>>,
}

impl McpToolHandler {
    /// Cria o handler para a tool MCP `mcp_name` (o nome pontuado do
    /// barramento é derivado dela).
    pub fn new(client: Arc<Mutex<McpClient>>, mcp_name: impl Into<String>) -> Self {
        let mcp_name = mcp_name.into();
        let dds_name = mcp_to_dds_name(&mcp_name);
        Self {
            dds_name,
            mcp_name,
            client,
        }
    }

    /// Nome da tool no barramento DDS (com ponto).
    pub fn dds_name(&self) -> &str {
        &self.dds_name
    }

    /// Nome da tool **anunciado** pelo servidor MCP (com underscore).
    pub fn mcp_name(&self) -> &str {
        &self.mcp_name
    }

    /// Nome MCP derivado do nome do barramento (regra única: todos os pontos
    /// viram sublinhado). É este nome que vai no `tools/call`.
    pub fn mcp_name_for(&self, bus_name: &str) -> String {
        dds_to_mcp_name(bus_name)
    }
}

impl ToolHandler for McpToolHandler {
    fn name(&self) -> &str {
        &self.dds_name
    }

    fn handle<'a>(&'a self, arguments_json: &'a str) -> ToolFuture<'a> {
        let client = Arc::clone(&self.client);
        // Regra única de nomes: o nome do BARRAMENTO (com ponto) é convertido
        // para o nome MCP (todos os pontos viram sublinhado) antes do
        // tools/call. O ToolRegistry despacha por nome EXATO, então o nome
        // recebido do ToolCall.Request é exatamente self.dds_name.
        let mcp_name = dds_to_mcp_name(&self.dds_name);
        Box::pin(async move {
            let arguments = parse_arguments(arguments_json)?;
            let mut client = client.lock().await;
            match client.call_tool(&mcp_name, arguments).await {
                Ok(result) if result.is_error => Err(ToolError::McpToolFailed(format!(
                    "ferramenta MCP '{mcp_name}' retornou isError=true"
                ))),
                Ok(result) => Ok(result.text()),
                Err(error) => Err(ToolError::Mcp(error.to_string())),
            }
        })
    }
}

/// Decodifica o `arguments_json` do `ToolCall.Request` em objeto JSON.
fn parse_arguments(arguments_json: &str) -> Result<Value, ToolError> {
    let trimmed = arguments_json.trim();
    if trimmed.is_empty() {
        return Ok(json!({}));
    }
    let value: Value = serde_json::from_str(trimmed)
        .map_err(|error| ToolError::InvalidArguments(format!("JSON invalido: {error}")))?;
    if !value.is_object() {
        return Err(ToolError::InvalidArguments(
            "argumentos devem ser um objeto JSON".to_string(),
        ));
    }
    Ok(value)
}

/// Conecta em um servidor MCP (stdio) e monta o `ToolRegistry` com APENAS as
/// tools anunciadas por `tools/list`.
///
/// As tools nativas (`filesystem.*`) e os stubs externos (`github.*`,
/// `web.*`, `database.*`, `cicd.*`) NÃO são registrados neste modo.
pub async fn connect_registry(
    config: &McpServerConfig,
) -> Result<(ToolRegistry, Arc<Mutex<McpClient>>), McpError> {
    let transport = StdioTransport::spawn(&config.program, &config.args).await?;
    let client = McpClient::new(Box::new(transport), config.call_timeout);
    registry_from_client(client).await
}

/// Monta o `ToolRegistry` a partir de um cliente já construído (handshake +
/// `tools/list`). Usado pelo modo stdio e pelos testes com transporte falso.
pub async fn registry_from_client(
    mut client: McpClient,
) -> Result<(ToolRegistry, Arc<Mutex<McpClient>>), McpError> {
    let info = client.initialize().await?;
    let tools = client.list_tools().await?;
    tracing::info!(
        mcp_server = %info.server_name,
        mcp_protocol = %info.protocol_version,
        tools = tools.len(),
        "conectado ao servidor MCP"
    );
    let client = Arc::new(Mutex::new(client));
    let registry = ToolRegistry::new();
    for tool in tools {
        let handler = McpToolHandler::new(Arc::clone(&client), tool.name);
        if handler.mcp_name_for(handler.dds_name()) != handler.mcp_name() {
            // O nome anunciado pelo servidor nao fecha a regra unica de
            // nomes (o par barramento/MCP nao e invertivel). Nao Tentamos
            // adivinhar: avisamos e seguimos a regra.
            tracing::warn!(
                mcp_tool = %handler.mcp_name(),
                dds_tool = %handler.dds_name(),
                "nome anunciado pelo servidor MCP nao fecha a regra de nomes (ponto/underscore)"
            );
        }
        registry.register(handler);
    }
    Ok((registry, client))
}
