//! Loop de turnos com ferramentas (function calling) do agente.
//!
//! Um turno = uma chamada NÃO-streaming ao modelo com `tools`; se o modelo
//! pedir `tool_calls`, cada chamada vira um `ToolCall.Request` no barramento
//! (via [`ToolExecutor`]), o resultado volta como mensagem `tool` e o
//! modelo é consultado de novo. O laço termina quando o modelo responde sem
//! pedir ferramentas, ou quando o teto de turnos é atingido.
//!
//! A execução REAL da ferramenta (publicar no DDS, aguardar o gateway,
//! devolver o resultado) fica fora deste módulo: aqui só o protocolo de
//! turnos, que é testável sem rede e sem DDS.

use crate::engine::EngineError;
use openrouter::{ChatMessage, ToolCall, ToolDefinition};
use std::future::Future;
use std::pin::Pin;

/// Mensagem do turno extra (sem tools) quando o turno final volta vazio.
pub const FINAL_NUDGE: &str = "Voce ja fez as leituras necessarias. Escreva AGORA a resposta final no formato pedido, com as evidencias que voce ja tem, SEM chamar ferramentas. Se algo nao foi verificado, declare que nao foi.";

/// Teto do laço de turnos com ferramentas.
#[derive(Debug, Clone)]
pub struct ToolLoopConfig {
    /// Máximo de chamadas ao modelo por task (cada turno pode pedir N tools).
    pub max_turns: u32,
    /// Teto de tempo de uma chamada de ferramenta (publicar → resultado).
    pub call_timeout_ms: u64,
    /// Concorrência máxima ao executar múltiplas `tool_calls` retornadas no
    /// MESMO turno (`1` = sequencial, paridade estrita com `ToolLoopPort`
    /// Python; `> 1` = execução concorrente preservando a ordem dos índices).
    pub tool_concurrency: usize,
}

impl ToolLoopConfig {
    /// Construtor conveniente mantendo `tool_concurrency = 1` por padrão.
    pub fn sequential(max_turns: u32, call_timeout_ms: u64) -> Self {
        Self {
            max_turns,
            call_timeout_ms,
            tool_concurrency: 1,
        }
    }
}

/// Contexto da task, repassado ao modelo a cada turno.
#[derive(Debug, Clone, Default)]
pub struct TurnContext {
    /// Identificador da TENTATIVA (`{task_id}#{retry_count}`); compõe o
    /// `call_id` das ferramentas e o id de telemetria de cada turno.
    pub request_id: String,
    pub model_name: String,
    pub temperature: f32,
    pub max_tokens: u32,
}

/// Saída de um turno do modelo.
#[derive(Debug, Clone, Default)]
pub struct TurnOutput {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    /// Tokens reportados pelo provedor NESTE turno (0 = desconhecido).
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

/// Registro sanitizado de uma chamada de ferramenta (sem argumentos nem
/// resultado: só nome, estado e duração).
#[derive(Debug, Clone)]
pub struct ToolCallRecord {
    pub call_id: String,
    pub tool_name: String,
    pub ok: bool,
    pub duration_ms: u64,
    pub error: Option<String>,
}

/// Resultado do laço: texto final, turnos gastos e chamadas executadas.
#[derive(Debug, Clone, Default)]
pub struct ToolLoopOutcome {
    pub content: String,
    pub turns: u32,
    pub calls: Vec<ToolCallRecord>,
    /// Soma dos tokens de TODOS os turnos (os turnos que só pediram
    /// ferramenta também consumiram).
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    /// O teto de turnos foi atingido e a resposta veio do turno final sem
    /// tools (graceful) — o conteúdo pode estar incompleto.
    pub cap_hit: bool,
}

/// Modelo consultado a cada turno (uma chamada não-streaming com `tools`).
pub trait TurnModel: Send + Sync {
    fn turn<'a>(
        &'a self,
        ctx: &'a TurnContext,
        messages: &'a [ChatMessage],
        tools: &'a [ToolDefinition],
        turn_index: u32,
    ) -> Pin<Box<dyn Future<Output = Result<TurnOutput, EngineError>> + Send + 'a>>;
}

/// Executor de uma ferramenta: `Ok(resultado)` ou `Err(mensagem)`.
pub trait ToolExecutor: Send + Sync {
    fn call<'a>(
        &'a self,
        call_id: &'a str,
        tool_name: &'a str,
        arguments_json: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>>;
}

/// Conduz o laço de turnos até o modelo responder sem pedir ferramentas.
///
/// O `call_id` de cada chamada é determinístico dentro da tentativa:
/// `{ctx.request_id}#t{turno}#c{indice}`. Ids diferentes (outra tentativa)
/// REEXECUTAM a ferramenta — o claim do gateway é por id; por isso as tools
/// da campanha são somente leitura.
pub async fn run_tool_loop<M: TurnModel + ?Sized, X: ToolExecutor + ?Sized>(
    model: &M,
    executor: &X,
    cfg: &ToolLoopConfig,
    ctx: &TurnContext,
    mut messages: Vec<ChatMessage>,
    tools: &[ToolDefinition],
) -> Result<ToolLoopOutcome, EngineError> {
    let mut calls: Vec<ToolCallRecord> = Vec::new();
    let mut prompt_tokens = 0u64;
    let mut completion_tokens = 0u64;
    for turn in 0..cfg.max_turns {
        let out = model.turn(ctx, &messages, tools, turn).await?;
        prompt_tokens = prompt_tokens.saturating_add(out.prompt_tokens);
        completion_tokens = completion_tokens.saturating_add(out.completion_tokens);
        if out.tool_calls.is_empty() {
            // Turno final VAZIO (o modelo só raciocinou, ou o conteúdo veio
            // truncado): UMA chamada extra SEM tools pedindo a resposta
            // consolidada. Paridade com o ToolLoopPort dos braços Python.
            if out.content.trim().is_empty() {
                messages.push(ChatMessage {
                    role: "assistant".into(),
                    content: String::new(),
                    tool_calls: None,
                    tool_call_id: None,
                });
                messages.push(ChatMessage {
                    role: "user".into(),
                    content: FINAL_NUDGE.to_string(),
                    tool_calls: None,
                    tool_call_id: None,
                });
                let extra = model.turn(ctx, &messages, &[], turn + 1).await?;
                prompt_tokens = prompt_tokens.saturating_add(extra.prompt_tokens);
                completion_tokens = completion_tokens.saturating_add(extra.completion_tokens);
                return Ok(ToolLoopOutcome {
                    content: extra.content,
                    turns: turn + 2,
                    calls,
                    prompt_tokens,
                    completion_tokens,
                    cap_hit: false,
                });
            }
            return Ok(ToolLoopOutcome {
                content: out.content,
                turns: turn + 1,
                calls,
                prompt_tokens,
                completion_tokens,
                cap_hit: false,
            });
        }
        let tool_calls = out.tool_calls;
        messages.push(ChatMessage {
            role: "assistant".into(),
            content: out.content,
            tool_calls: Some(tool_calls.clone()),
            tool_call_id: None,
        });
        let concurrency = cfg.tool_concurrency.max(1);
        if concurrency == 1 || tool_calls.len() <= 1 {
            for (idx, call) in tool_calls.into_iter().enumerate() {
                let call_id = format!("{}#t{}#c{}", ctx.request_id, turn, idx);
                let started = std::time::Instant::now();
                let result = executor
                    .call(&call_id, &call.function.name, &call.function.arguments)
                    .await;
                let duration_ms = started.elapsed().as_millis() as u64;
                let (content, ok, error) = match result {
                    Ok(text) => (text, true, None),
                    Err(msg) => (format!("ERRO: {msg}"), false, Some(msg)),
                };
                calls.push(ToolCallRecord {
                    call_id,
                    tool_name: call.function.name,
                    ok,
                    duration_ms,
                    error,
                });
                messages.push(ChatMessage {
                    role: "tool".into(),
                    content,
                    tool_calls: None,
                    tool_call_id: Some(call.id),
                });
            }
        } else {
            use futures_util::StreamExt;
            let batch_results: Vec<_> =
                futures_util::stream::iter(tool_calls.into_iter().enumerate().map(
                    |(idx, call)| async move {
                        let call_id = format!("{}#t{}#c{}", ctx.request_id, turn, idx);
                        let started = std::time::Instant::now();
                        let result = executor
                            .call(&call_id, &call.function.name, &call.function.arguments)
                            .await;
                        let duration_ms = started.elapsed().as_millis() as u64;
                        (call_id, call, result, duration_ms)
                    },
                ))
                .buffered(concurrency)
                .collect()
                .await;

            for (call_id, call, result, duration_ms) in batch_results {
                let (content, ok, error) = match result {
                    Ok(text) => (text, true, None),
                    Err(msg) => (format!("ERRO: {msg}"), false, Some(msg)),
                };
                calls.push(ToolCallRecord {
                    call_id,
                    tool_name: call.function.name,
                    ok,
                    duration_ms,
                    error,
                });
                messages.push(ChatMessage {
                    role: "tool".into(),
                    content,
                    tool_calls: None,
                    tool_call_id: Some(call.id),
                });
            }
        }
    }
    // Teto de turnos atingido: em vez de FALHAR a task, um turno final SEM
    // tools pede a resposta com o que já foi lido (graceful). O chamador
    // sabe disso por `cap_hit` — paridade com o ToolLoopPort dos braços
    // Python.
    messages.push(ChatMessage {
        role: "user".into(),
        content: FINAL_NUDGE.to_string(),
        tool_calls: None,
        tool_call_id: None,
    });
    let extra = model.turn(ctx, &messages, &[], cfg.max_turns).await?;
    prompt_tokens = prompt_tokens.saturating_add(extra.prompt_tokens);
    completion_tokens = completion_tokens.saturating_add(extra.completion_tokens);
    Ok(ToolLoopOutcome {
        content: extra.content,
        turns: cfg.max_turns + 1,
        calls,
        prompt_tokens,
        completion_tokens,
        cap_hit: true,
    })
}

/// Converte `messages_json` em mensagens de chat PRESERVANDO as mensagens de
/// ferramenta (`assistant.tool_calls` e `tool.tool_call_id`) — o
/// `parse_messages` do engine cloud só carrega role/content.
pub fn parse_conversation(messages_json: &str) -> Result<Vec<ChatMessage>, EngineError> {
    let raw: serde_json::Value = serde_json::from_str(messages_json)
        .map_err(|e| EngineError::InferenceFailed(format!("messages_json invalido: {e}")))?;
    let arr = raw
        .as_array()
        .ok_or_else(|| EngineError::InferenceFailed("messages_json nao e array".into()))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let role = item
            .get("role")
            .and_then(|v| v.as_str())
            .unwrap_or("user")
            .to_string();
        let content = item
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let tool_calls = item
            .get("tool_calls")
            .and_then(|v| v.as_array())
            .map(|calls| {
                calls
                    .iter()
                    .filter_map(|c| {
                        let f = c.get("function")?;
                        let name = f.get("name").and_then(|v| v.as_str())?.to_string();
                        let arguments = match f.get("arguments") {
                            Some(serde_json::Value::String(s)) => s.clone(),
                            Some(other) => other.to_string(),
                            None => String::new(),
                        };
                        Some(ToolCall {
                            id: c
                                .get("id")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            kind: c
                                .get("type")
                                .and_then(|v| v.as_str())
                                .unwrap_or("function")
                                .to_string(),
                            function: openrouter::ToolCallFunction { name, arguments },
                        })
                    })
                    .collect::<Vec<_>>()
            });
        let tool_call_id = item
            .get("tool_call_id")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        out.push(ChatMessage {
            role,
            content,
            tool_calls,
            tool_call_id,
        });
    }
    if out.is_empty() {
        return Err(EngineError::InferenceFailed("sem mensagens".into()));
    }
    Ok(out)
}

/// Especificação de uma ferramenta oferecida ao modelo (do `--tools-file`).
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ToolSpec {
    /// Nome que o MODELO vê (nome MCP, com sublinhado).
    pub name: String,
    /// Nome no barramento DDS (`ToolCall.Request.tool_name`, com ponto).
    /// Ausente = o próprio `name`.
    #[serde(default)]
    pub bus_name: Option<String>,
    pub description: String,
    pub parameters: serde_json::Value,
}

impl ToolSpec {
    /// Nome a publicar no `ToolCall.Request`.
    pub fn bus_name(&self) -> &str {
        self.bus_name.as_deref().unwrap_or(&self.name)
    }

    /// Definição no formato de tools da API de chat.
    pub fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            kind: "function".to_string(),
            function: openrouter::FunctionDefinition {
                name: self.name.clone(),
                description: self.description.clone(),
                parameters: self.parameters.clone(),
            },
        }
    }
}

/// Lê o `--tools-file`: um array JSON de [`ToolSpec`].
pub fn load_tool_specs(json: &str) -> Result<Vec<ToolSpec>, EngineError> {
    let specs: Vec<ToolSpec> = serde_json::from_str(json)
        .map_err(|e| EngineError::InferenceFailed(format!("tools-file invalido: {e}")))?;
    if specs.is_empty() {
        return Err(EngineError::InferenceFailed("tools-file vazio".into()));
    }
    Ok(specs)
}

/// Mapa nome-do-modelo → nome-no-barramento, derivado das specs.
pub fn bus_name_map(specs: &[ToolSpec]) -> std::collections::HashMap<String, String> {
    specs
        .iter()
        .map(|s| (s.name.clone(), s.bus_name().to_string()))
        .collect()
}

/// Executor que traduz o nome que o modelo usou para o nome do barramento
/// antes de delegar ao executor real.
pub struct MappingExecutor<X> {
    pub inner: X,
    pub map: std::collections::HashMap<String, String>,
}

impl<X: ToolExecutor> MappingExecutor<X> {
    pub fn new(inner: X, map: std::collections::HashMap<String, String>) -> Self {
        Self { inner, map }
    }
}

impl<X: ToolExecutor> ToolExecutor for MappingExecutor<X> {
    fn call<'a>(
        &'a self,
        call_id: &'a str,
        tool_name: &'a str,
        arguments_json: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        let bus = self
            .map
            .get(tool_name)
            .map(String::as_str)
            .unwrap_or(tool_name);
        self.inner.call(call_id, bus, arguments_json)
    }
}

/// Estado de um `ToolCall.Request` lido do mesh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolCallState {
    /// Ainda sem dono (PENDING) ou status desconhecido.
    Pending,
    /// Negado pela política do gateway.
    Denied(String),
    /// Assumido pelo gateway e em execução.
    Executing,
    /// Concluído: `result_json` cru da instância.
    Completed(String),
    /// Falhou: mensagem do gateway.
    Failed(String),
}

/// Classifica o status de um `ToolCall.Request` (PENDING 0, DENIED 2,
/// EXECUTING 3, COMPLETED 4, FAILED 5). Status desconhecido é tratado como
/// pendente: nunca vira terminal por engano.
pub fn classify_tool_call(
    call: &dds_contract::generated::dds_llm_orchestrator::ToolCallRequest,
) -> ToolCallState {
    match call.status {
        2 => ToolCallState::Denied(if call.error_message.is_empty() {
            "negado pela politica do gateway".to_string()
        } else {
            call.error_message.clone()
        }),
        3 => ToolCallState::Executing,
        4 => ToolCallState::Completed(call.result_json.clone()),
        5 => ToolCallState::Failed(if call.error_message.is_empty() {
            "falha sem mensagem do gateway".to_string()
        } else {
            call.error_message.clone()
        }),
        _ => ToolCallState::Pending,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Modelo roteirizado: devolve uma saída por turno, na ordem.
    struct ScriptedModel {
        turns: Mutex<Vec<TurnOutput>>,
    }

    impl ScriptedModel {
        fn new(turns: Vec<TurnOutput>) -> Self {
            Self {
                turns: Mutex::new(turns),
            }
        }
    }

    impl TurnModel for ScriptedModel {
        fn turn<'a>(
            &'a self,
            _ctx: &'a TurnContext,
            _messages: &'a [ChatMessage],
            _tools: &'a [ToolDefinition],
            _turn_index: u32,
        ) -> Pin<Box<dyn Future<Output = Result<TurnOutput, EngineError>> + Send + 'a>> {
            Box::pin(async move {
                let mut guard = self.turns.lock().expect("lock");
                if guard.is_empty() {
                    return Err(EngineError::InferenceFailed(
                        "sem turnos roteirizados".into(),
                    ));
                }
                Ok(guard.remove(0))
            })
        }
    }

    /// Executor que registra as chamadas e devolve um resultado roteirizado.
    struct RecordingExecutor {
        calls: Mutex<Vec<(String, String, String)>>,
        result: Result<String, String>,
    }

    impl RecordingExecutor {
        fn ok(result: &str) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                result: Ok(result.to_string()),
            }
        }

        fn err(message: &str) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                result: Err(message.to_string()),
            }
        }
    }

    impl ToolExecutor for RecordingExecutor {
        fn call<'a>(
            &'a self,
            call_id: &'a str,
            tool_name: &'a str,
            arguments_json: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
            self.calls.lock().expect("lock").push((
                call_id.to_string(),
                tool_name.to_string(),
                arguments_json.to_string(),
            ));
            let result = self.result.clone();
            Box::pin(async move { result })
        }
    }

    fn tool_call(id: &str, name: &str, args: &str) -> ToolCall {
        ToolCall {
            id: id.to_string(),
            kind: "function".to_string(),
            function: openrouter::ToolCallFunction {
                name: name.to_string(),
                arguments: args.to_string(),
            },
        }
    }

    fn cfg() -> ToolLoopConfig {
        ToolLoopConfig::sequential(4, 1_000)
    }

    fn ctx() -> TurnContext {
        TurnContext {
            request_id: "task-1#0".into(),
            model_name: "m".into(),
            temperature: 0.0,
            max_tokens: 64,
        }
    }

    /// Modelo que registra (turno, nº de tools, última mensagem) por chamada.
    struct RecordingModel {
        turns: Mutex<Vec<TurnOutput>>,
        seen: Mutex<Vec<(u32, usize, String)>>,
    }

    impl RecordingModel {
        fn new(turns: Vec<TurnOutput>) -> Self {
            Self {
                turns: Mutex::new(turns),
                seen: Mutex::new(Vec::new()),
            }
        }
    }

    impl TurnModel for RecordingModel {
        fn turn<'a>(
            &'a self,
            _ctx: &'a TurnContext,
            messages: &'a [ChatMessage],
            tools: &'a [ToolDefinition],
            turn_index: u32,
        ) -> Pin<Box<dyn Future<Output = Result<TurnOutput, EngineError>> + Send + 'a>> {
            let last = messages
                .last()
                .map(|m| format!("{}:{}", m.role, m.content))
                .unwrap_or_default();
            self.seen
                .lock()
                .expect("lock")
                .push((turn_index, tools.len(), last));
            Box::pin(async move {
                let mut guard = self.turns.lock().expect("lock");
                if guard.is_empty() {
                    return Err(EngineError::InferenceFailed(
                        "sem turnos roteirizados".into(),
                    ));
                }
                Ok(guard.remove(0))
            })
        }
    }

    fn tool_def() -> ToolDefinition {
        ToolDefinition {
            kind: "function".into(),
            function: openrouter::FunctionDefinition {
                name: "filesystem_read_file".into(),
                description: "le".into(),
                parameters: serde_json::json!({"type": "object"}),
            },
        }
    }

    /// Turno final VAZIO (o modelo só raciocinou) dispara UMA chamada extra
    /// SEM tools pedindo a resposta consolidada — paridade com o ToolLoopPort
    /// dos braços Python.
    #[tokio::test]
    async fn empty_final_content_triggers_one_nudge_turn_without_tools() {
        let model = RecordingModel::new(vec![
            TurnOutput {
                content: String::new(),
                tool_calls: vec![],
                ..Default::default()
            },
            TurnOutput {
                content: "resposta consolidada".into(),
                tool_calls: vec![],
                ..Default::default()
            },
        ]);
        let exec = RecordingExecutor::ok("nao deve ser chamado");
        let out = run_tool_loop(
            &model,
            &exec,
            &cfg(),
            &ctx(),
            vec![ChatMessage {
                role: "user".into(),
                content: "oi".into(),
                ..Default::default()
            }],
            &[tool_def()],
        )
        .await
        .expect("loop ok");
        assert_eq!(out.content, "resposta consolidada");
        assert_eq!(out.turns, 2);
        let seen = model.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].1, 1, "primeiro turno leva as tools");
        assert_eq!(seen[1].1, 0, "o turno extra nao leva tools");
        assert!(
            seen[1].2.contains("SEM chamar ferramentas"),
            "nudge ausente: {}",
            seen[1].2
        );
    }

    #[tokio::test]
    async fn returns_content_when_the_model_asks_for_no_tools() {
        let model = ScriptedModel::new(vec![TurnOutput {
            content: "resposta final".into(),
            tool_calls: vec![],
            ..Default::default()
        }]);
        let exec = RecordingExecutor::ok("nao deve ser chamado");
        let out = run_tool_loop(
            &model,
            &exec,
            &cfg(),
            &ctx(),
            vec![ChatMessage {
                role: "user".into(),
                content: "oi".into(),
                ..Default::default()
            }],
            &[],
        )
        .await
        .expect("loop ok");
        assert_eq!(out.content, "resposta final");
        assert_eq!(out.turns, 1);
        assert!(out.calls.is_empty());
        assert!(exec.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn executes_the_tool_call_and_feeds_the_result_back() {
        let model = ScriptedModel::new(vec![
            TurnOutput {
                content: String::new(),
                tool_calls: vec![tool_call(
                    "call_1",
                    "filesystem_read_file",
                    "{\"path\":\"a.txt\"}",
                )],
                ..Default::default()
            },
            TurnOutput {
                content: "conteudo analisado".into(),
                tool_calls: vec![],
                ..Default::default()
            },
        ]);
        let exec = RecordingExecutor::ok("linha 1\nlinha 2");
        let out = run_tool_loop(
            &model,
            &exec,
            &cfg(),
            &ctx(),
            vec![ChatMessage {
                role: "user".into(),
                content: "leia".into(),
                ..Default::default()
            }],
            &[],
        )
        .await
        .expect("loop ok");

        assert_eq!(out.content, "conteudo analisado");
        assert_eq!(out.turns, 2);
        assert_eq!(out.calls.len(), 1);
        assert!(out.calls[0].ok);
        assert_eq!(out.calls[0].tool_name, "filesystem_read_file");

        let calls = exec.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1, "filesystem_read_file");
        assert_eq!(calls[0].2, "{\"path\":\"a.txt\"}");
        // call_id determinístico e único por turno/índice.
        assert_eq!(calls[0].0, "task-1#0#t0#c0");
    }

    #[tokio::test]
    async fn tool_error_is_fed_back_and_the_loop_continues() {
        let model = ScriptedModel::new(vec![
            TurnOutput {
                content: String::new(),
                tool_calls: vec![tool_call("call_1", "database_query", "{}")],
                ..Default::default()
            },
            TurnOutput {
                content: "sem dados".into(),
                tool_calls: vec![],
                ..Default::default()
            },
        ]);
        let exec = RecordingExecutor::err("permissao negada");
        let out = run_tool_loop(&model, &exec, &cfg(), &ctx(), vec![], &[])
            .await
            .expect("loop ok");
        assert_eq!(out.content, "sem dados");
        assert_eq!(out.calls.len(), 1);
        assert!(!out.calls[0].ok);
        assert_eq!(out.calls[0].error.as_deref(), Some("permissao negada"));
    }

    /// Teto de turnos: GRACEFUL — um turno final sem tools entrega o que já
    /// foi lido, com `cap_hit` marcado (não falha a task).
    #[tokio::test]
    async fn turn_limit_ends_with_a_final_no_tools_turn() {
        let model = RecordingModel::new(vec![
            TurnOutput {
                content: String::new(),
                tool_calls: vec![tool_call("call_1", "filesystem_read_file", "{}")],
                ..Default::default()
            },
            TurnOutput {
                content: String::new(),
                tool_calls: vec![tool_call("call_2", "filesystem_read_file", "{}")],
                ..Default::default()
            },
            TurnOutput {
                content: "resposta com o que li".into(),
                tool_calls: vec![],
                ..Default::default()
            },
        ]);
        let exec = RecordingExecutor::ok("ok");
        let limit = ToolLoopConfig::sequential(2, 1_000);
        let out = run_tool_loop(&model, &exec, &limit, &ctx(), vec![], &[])
            .await
            .expect("teto graceful nao falha");
        assert!(out.cap_hit);
        assert_eq!(out.content, "resposta com o que li");
        let seen = model.seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        assert_eq!(seen[2].1, 0, "turno final sem tools");
    }

    /// Os tokens de todos os turnos (incluindo os que só pediram ferramenta)
    /// somam no resultado — o `TaskOutput` final carrega o total da task.
    #[tokio::test]
    async fn sums_token_usage_across_turns() {
        let model = ScriptedModel::new(vec![
            TurnOutput {
                content: String::new(),
                tool_calls: vec![tool_call("call_1", "filesystem_read_file", "{}")],
                prompt_tokens: 10,
                completion_tokens: 5,
            },
            TurnOutput {
                content: "fim".into(),
                tool_calls: vec![],
                prompt_tokens: 20,
                completion_tokens: 7,
            },
        ]);
        let exec = RecordingExecutor::ok("ok");
        let out = run_tool_loop(&model, &exec, &cfg(), &ctx(), vec![], &[])
            .await
            .expect("loop ok");
        assert_eq!(out.prompt_tokens, 30);
        assert_eq!(out.completion_tokens, 12);
    }

    /// Classificação do estado de um `ToolCall.Request` lido do mesh
    /// (PENDING 0, DENIED 2, EXECUTING 3, COMPLETED 4, FAILED 5).
    #[test]
    fn classifies_tool_call_status_from_the_mesh() {
        use dds_contract::generated::dds_llm_orchestrator::ToolCallRequest;
        let mut call = ToolCallRequest {
            status: 0,
            ..ToolCallRequest::default()
        };
        assert_eq!(classify_tool_call(&call), ToolCallState::Pending);
        call.status = 3;
        assert_eq!(classify_tool_call(&call), ToolCallState::Executing);
        call.status = 2;
        call.error_message = "negado".into();
        assert_eq!(
            classify_tool_call(&call),
            ToolCallState::Denied("negado".into())
        );
        call.status = 5;
        assert_eq!(
            classify_tool_call(&call),
            ToolCallState::Failed("negado".into())
        );
        call.status = 4;
        call.result_json = "{\"result\":\"ok\"}".into();
        assert_eq!(
            classify_tool_call(&call),
            ToolCallState::Completed("{\"result\":\"ok\"}".into())
        );
        // status desconhecido continua pendente (não vira terminal por engano)
        call.status = 99;
        assert_eq!(classify_tool_call(&call), ToolCallState::Pending);
    }

    #[test]
    fn loads_tool_specs_with_bus_names() {
        let json = r#"[{"name":"filesystem_read_file","bus_name":"filesystem.read_file",
                        "description":"le um arquivo","parameters":{"type":"object"}}]"#;
        let specs = load_tool_specs(json).expect("specs validas");
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].bus_name(), "filesystem.read_file");
        let def = specs[0].definition();
        assert_eq!(def.kind, "function");
        assert_eq!(def.function.name, "filesystem_read_file");
        assert_eq!(def.function.description, "le um arquivo");
    }

    #[test]
    fn bus_name_defaults_to_the_model_facing_name() {
        let json = r#"[{"name":"redis_get","description":"le","parameters":{"type":"object"}}]"#;
        let specs = load_tool_specs(json).expect("specs validas");
        assert_eq!(specs[0].bus_name(), "redis_get");
    }

    #[test]
    fn rejects_tool_specs_that_are_not_an_array() {
        assert!(load_tool_specs("{}").is_err());
        assert!(load_tool_specs("[]").is_err());
    }

    #[tokio::test]
    async fn mapping_executor_translates_the_tool_name() {
        let inner = RecordingExecutor::ok("resultado");
        let mut map = std::collections::HashMap::new();
        map.insert(
            "filesystem_read_file".to_string(),
            "filesystem.read_file".to_string(),
        );
        let exec = MappingExecutor::new(inner, map);
        let out = exec
            .call("c1", "filesystem_read_file", "{}")
            .await
            .expect("chamada ok");
        assert_eq!(out, "resultado");
        let calls = exec.inner.calls.lock().unwrap();
        assert_eq!(calls[0].1, "filesystem.read_file");
    }

    #[tokio::test]
    async fn mapping_executor_passes_unknown_names_through() {
        let inner = RecordingExecutor::ok("ok");
        let exec = MappingExecutor::new(inner, std::collections::HashMap::new());
        exec.call("c1", "filesystem.read_file", "{}")
            .await
            .expect("ok");
        let calls = exec.inner.calls.lock().unwrap();
        assert_eq!(calls[0].1, "filesystem.read_file");
    }

    #[test]
    fn parses_a_conversation_preserving_tool_messages() {
        let json = r#"[
            {"role":"user","content":"leia"},
            {"role":"assistant","content":"","tool_calls":[
                {"id":"call_1","type":"function",
                 "function":{"name":"filesystem_read_file","arguments":"{\"path\":\"a.txt\"}"}}]},
            {"role":"tool","content":"conteudo","tool_call_id":"call_1"}
        ]"#;
        let msgs = parse_conversation(json).expect("conversa valida");
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[0].role, "user");
        let calls = msgs[1].tool_calls.as_ref().expect("tool_calls");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].function.name, "filesystem_read_file");
        assert_eq!(msgs[2].tool_call_id.as_deref(), Some("call_1"));
    }

    #[test]
    fn rejects_a_conversation_that_is_not_an_array() {
        assert!(parse_conversation("{}").is_err());
        assert!(parse_conversation("[]").is_err());
    }

    #[tokio::test]
    async fn concurrent_tool_batch_preserves_order_and_runs_in_parallel() {
        struct DelayedOrderedExecutor;
        impl ToolExecutor for DelayedOrderedExecutor {
            fn call<'a>(
                &'a self,
                call_id: &'a str,
                _tool_name: &'a str,
                arguments_json: &'a str,
            ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
                // Primeira chamada demora mais que a última: se não preservasse
                // ordem, as respostas chegariam invertidas.
                let delay_ms: u64 = if call_id.ends_with("#c0") {
                    45
                } else if call_id.ends_with("#c1") {
                    30
                } else if call_id.ends_with("#c2") {
                    15
                } else {
                    5
                };
                let out = format!("res:{arguments_json}");
                Box::pin(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                    Ok(out)
                })
            }
        }

        let model = RecordingModel::new(vec![
            TurnOutput {
                content: String::new(),
                tool_calls: vec![
                    tool_call("id_0", "filesystem_read_file", "0"),
                    tool_call("id_1", "filesystem_read_file", "1"),
                    tool_call("id_2", "filesystem_read_file", "2"),
                    tool_call("id_3", "filesystem_read_file", "3"),
                ],
                ..Default::default()
            },
            TurnOutput {
                content: "lote concluido".into(),
                tool_calls: vec![],
                ..Default::default()
            },
        ]);
        let concurrent_cfg = ToolLoopConfig {
            max_turns: 4,
            call_timeout_ms: 2_000,
            tool_concurrency: 4,
        };
        let started = std::time::Instant::now();
        let out = run_tool_loop(
            &model,
            &DelayedOrderedExecutor,
            &concurrent_cfg,
            &ctx(),
            vec![ChatMessage {
                role: "user".into(),
                content: "leia 4".into(),
                ..Default::default()
            }],
            &[],
        )
        .await
        .expect("loop ok");
        let elapsed = started.elapsed();

        assert_eq!(out.content, "lote concluido");
        assert_eq!(out.calls.len(), 4);
        assert_eq!(
            out.calls
                .iter()
                .map(|c| c.call_id.as_str())
                .collect::<Vec<_>>(),
            vec![
                "task-1#0#t0#c0",
                "task-1#0#t0#c1",
                "task-1#0#t0#c2",
                "task-1#0#t0#c3"
            ]
        );
        // A última mensagem vista pelo turno 1 deve ser o resultado de c3 (não c0).
        let seen = model.seen.lock().unwrap();
        assert_eq!(seen[1].2, "tool:res:3");
        // Sequencial levaria >= 95 ms; concorrente leva ~45 ms (margem larga p/ CI Windows).
        assert!(
            elapsed < std::time::Duration::from_millis(88),
            "esperava execucao paralela (<88ms), levou {elapsed:?}"
        );
    }
}
