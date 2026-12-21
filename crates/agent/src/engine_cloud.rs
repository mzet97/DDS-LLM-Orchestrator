//! Engine cloud-only (W5): inferencia via OpenRouter, SSE -> Chunk.
//!
//! Substitui o caminho de inferencia local no runtime ativo. Os engines
//! locais (engine_dds, engine_http) NAO sao apagados: ficam disponiveis
//! apenas sob flag explicita de inferencia local arquivada.
//!
//! O modelo vem de InferRequest.model_name, preenchido pelo compilador a
//! partir do catalogo (tier -> modelo). Nao ha campo novo no wire.

use crate::engine::{Chunk, Engine, EngineError, InferRequest};
use crate::tool_loop::{TurnContext, TurnModel, TurnOutput};
use futures_core::Stream;
use futures_util::StreamExt;
use openrouter::{
    Budget, ChatMessage, ChatRequest, ChatResponse, OpenRouterClient, OpenRouterConfig,
    OpenRouterError, ProviderRouting, ToolDefinition,
};
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Telemetria observada de uma inferência cloud (M8).
///
/// Custo ausente é `None` (desconhecido) — nunca zero. Nenhum segredo,
/// prompt ou conteúdo é registrado aqui.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CloudTelemetry {
    /// generation id do OpenRouter (correlação com `/api/v1/generation`).
    pub generation_id: Option<String>,
    /// modelo efetivamente resolvido (alias móvel pode diferir do pedido).
    pub model_resolved: Option<String>,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    /// Custo real reportado; `None` = desconhecido.
    pub cost_microusd: Option<u64>,
    /// Tempo até o primeiro chunk (TTFT).
    pub ttft_ms: u64,
    /// Tempo total da inferência (RTT cloud).
    pub total_ms: u64,
    /// ITL (inter-token latency) entre chunks CONSECUTIVOS, em microssegundos:
    /// maior intervalo observado. 0 quando houve menos de dois chunks.
    pub itl_max_us: u64,
    /// ITL médio entre chunks consecutivos, em microssegundos (0 com <2
    /// chunks). Microssegundos porque em loopback o intervalo é sub-milissegundo.
    pub itl_mean_us: u64,
    pub chunks: u32,
    /// Causa tipada da falha (quando houver); nunca contém segredo.
    pub failure: Option<String>,
}

/// Teto do mapa de telemetria em memória do [`CloudEngine`] (T-914-08).
pub const TELEMETRY_CAPACITY: usize = 4096;

/// Telemetria em memória do [`CloudEngine`], por chave de inferência.
///
/// Tem teto (T-914-08): cheio, sai a entrada com o menor número de inserção —
/// FIFO, a mesma regra do `LlmCache` do gateway (T-820-12). Nada no agente
/// tomava as entradas, e o mapa vivia o tempo do processo, uma entrada por
/// inferência ou por turno do laço de ferramentas.
///
/// A limpeza é por família de chave: `{id}` e tudo que começa com `{id}#`
/// (turnos `{id}#t{n}`, chamadas `{id}#t{n}#c{i}`). Chave que só partilha o
/// prefixo (`{id}2`, outra tentativa `{task}#{retry}`) não é da família.
#[derive(Clone)]
struct TelemetrySink {
    map: Arc<Mutex<TelemetryMap>>,
    capacity: usize,
}

#[derive(Default)]
struct TelemetryMap {
    /// Chave → (número da inserção, telemetria).
    entries: HashMap<String, (u64, CloudTelemetry)>,
    /// Número da próxima inserção.
    next: u64,
}

impl TelemetrySink {
    fn new(capacity: usize) -> Self {
        Self {
            map: Arc::new(Mutex::new(TelemetryMap::default())),
            capacity,
        }
    }

    fn record(&self, key: &str, tele: CloudTelemetry) {
        let Ok(mut map) = self.map.lock() else {
            return;
        };
        if self.capacity == 0 {
            return;
        }
        // A varredura O(n) só acontece cheio (n ≤ `capacity`).
        if map.entries.len() >= self.capacity {
            let oldest = map
                .entries
                .iter()
                .min_by_key(|(_, (seq, _))| *seq)
                .map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                map.entries.remove(&k);
            }
        }
        let seq = map.next;
        map.next = seq.wrapping_add(1);
        map.entries.insert(key.to_string(), (seq, tele));
    }

    fn get(&self, key: &str) -> Option<CloudTelemetry> {
        self.map
            .lock()
            .ok()
            .and_then(|m| m.entries.get(key).map(|(_, t)| t.clone()))
    }

    /// Tira a família de `id` da memória e devolve o que saiu, em ordem
    /// lexicográfica da chave.
    fn take_family(&self, id: &str) -> Vec<(String, CloudTelemetry)> {
        let prefix = format!("{id}#");
        let Ok(mut map) = self.map.lock() else {
            return Vec::new();
        };
        let da_familia = |k: &String| k.as_str() == id || k.starts_with(prefix.as_str());
        let chaves: Vec<String> = map
            .entries
            .keys()
            .filter(|k| da_familia(k))
            .cloned()
            .collect();
        let mut out: Vec<_> = chaves
            .into_iter()
            .filter_map(|k| map.entries.remove(&k).map(|(_, t)| (k, t)))
            .collect();
        out.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        out
    }

    fn len(&self) -> usize {
        self.map.lock().map(|m| m.entries.len()).unwrap_or(0)
    }
}

/// Engine que inferencia exclusivamente pelo OpenRouter.
pub struct CloudEngine {
    client: Arc<OpenRouterClient>,
    telemetry: TelemetrySink,
    /// Sink JSONL opcional: uma linha por inferência (allowlist de campos; sem
    /// chave, sem prompt e sem conteúdo) para o manifesto de campanha. A
    /// escrita é de uma thread própria (`orch_common::TraceFile`).
    telemetry_jsonl: Option<Arc<orch_common::TraceFile>>,
}

impl CloudEngine {
    pub fn new(client: OpenRouterClient) -> Self {
        Self {
            client: Arc::new(client),
            telemetry: TelemetrySink::new(TELEMETRY_CAPACITY),
            telemetry_jsonl: None,
        }
    }

    /// Teto do mapa de telemetria em memória (`0` = não guarda nada). Vale só
    /// para a consulta por [`telemetry`](Self::telemetry): o log estruturado e
    /// o JSONL saem de qualquer forma.
    pub fn with_telemetry_capacity(mut self, capacity: usize) -> Self {
        self.telemetry = TelemetrySink::new(capacity);
        self
    }

    /// Anexa a telemetria de cada inferência a um JSONL (append). Usado pelo
    /// coletor do driver: o journal do engine não carrega tokens nem custo.
    pub fn with_telemetry_jsonl(mut self, path: &std::path::Path) -> std::io::Result<Self> {
        self.telemetry_jsonl = Some(Arc::new(orch_common::TraceFile::append(path)?));
        Ok(self)
    }

    /// Telemetria da inferência (cópia; não remove).
    pub fn telemetry(&self, request_id: &str) -> Option<CloudTelemetry> {
        self.telemetry.get(request_id)
    }

    /// Quantas entradas de telemetria estão na memória.
    pub fn telemetry_len(&self) -> usize {
        self.telemetry.len()
    }

    /// Telemetria da inferência, removendo da memória a família inteira de
    /// `request_id` (`request_id` e `{request_id}#…`). Devolve a entrada da
    /// chave exata, se existir; a dos turnos sai junto e só é devolvida por
    /// [`take_telemetry_family`](Self::take_telemetry_family).
    pub fn take_telemetry(&self, request_id: &str) -> Option<CloudTelemetry> {
        self.telemetry
            .take_family(request_id)
            .into_iter()
            .find(|(k, _)| k == request_id)
            .map(|(_, t)| t)
    }

    /// Tira da memória a família de `request_id` e devolve todas as entradas
    /// que saíram — a da chave exata e a de cada turno `{request_id}#t{n}` —,
    /// em ordem lexicográfica da chave.
    pub fn take_telemetry_family(&self, request_id: &str) -> Vec<(String, CloudTelemetry)> {
        self.telemetry.take_family(request_id)
    }

    /// Chave do ambiente ou do .env (nunca versionado).
    pub fn from_env_or_dotenv(
        cfg: OpenRouterConfig,
        budget: Budget,
        env_file: &std::path::Path,
    ) -> Result<Self, EngineError> {
        let client = OpenRouterClient::from_env_or_dotenv(cfg, budget, env_file)
            .map_err(|e| EngineError::ModelUnavailable(e.to_string()))?;
        Ok(Self::new(client))
    }

    pub fn spent_micro(&self) -> u64 {
        self.client.budget().spent_micro()
    }

    /// Turno NÃO-streaming (function calling): uma chamada `chat` com
    /// `tools` e a telemetria do turno registrada sob `request_id`.
    ///
    /// O caminho de streaming (`infer_stream`) continua intocado: ele não
    /// transporta `tool_calls`.
    pub async fn chat_turn(
        &self,
        request_id: &str,
        req: &ChatRequest,
    ) -> Result<ChatResponse, EngineError> {
        let started = Instant::now();
        // TOLERANTE: turno truncado nao derruba a task (paridade com os
        // bracos Python); o caminho de streaming segue estrito.
        match self.client.chat_lenient(req).await {
            Ok(resp) => {
                let tele = CloudTelemetry {
                    generation_id: Some(resp.id.clone()),
                    model_resolved: Some(resp.model.clone()),
                    prompt_tokens: resp.usage.prompt_tokens,
                    completion_tokens: resp.usage.completion_tokens,
                    cost_microusd: resp.usage.cost_microusd,
                    ttft_ms: 0,
                    total_ms: started.elapsed().as_millis() as u64,
                    itl_max_us: 0,
                    itl_mean_us: 0,
                    chunks: 0,
                    failure: None,
                };
                record_telemetry(&self.telemetry, &self.telemetry_jsonl, request_id, tele);
                Ok(resp)
            }
            Err(e) => {
                let tele = CloudTelemetry {
                    failure: Some(format!("{}: {}", e.code(), e)),
                    total_ms: started.elapsed().as_millis() as u64,
                    ..CloudTelemetry::default()
                };
                record_telemetry(&self.telemetry, &self.telemetry_jsonl, request_id, tele);
                Err(map_err(e))
            }
        }
    }
}

/// Modelo de turno (function calling) sobre o mesmo cliente cloud do engine.
///
/// Um turno = uma chamada não-streaming com `tools`; a telemetria de cada
/// turno é gravada sob `{request_id}#t{turno}`.
pub struct CloudTurnModel {
    pub engine: Arc<CloudEngine>,
}

impl CloudTurnModel {
    fn build_request(
        ctx: &TurnContext,
        messages: &[ChatMessage],
        tools: &[ToolDefinition],
    ) -> ChatRequest {
        ChatRequest {
            model: ctx.model_name.clone(),
            messages: messages.to_vec(),
            response_format: None,
            max_tokens: Some(ctx.max_tokens),
            temperature: Some(f64::from(ctx.temperature)),
            stream: false,
            provider: Some(ProviderRouting {
                require_parameters: Some(true),
                allow_fallbacks: Some(false),
                only: None,
                order: None,
            }),
            tools: if tools.is_empty() {
                None
            } else {
                Some(tools.to_vec())
            },
        }
    }
}

impl TurnModel for CloudTurnModel {
    fn turn<'a>(
        &'a self,
        ctx: &'a TurnContext,
        messages: &'a [ChatMessage],
        tools: &'a [ToolDefinition],
        turn_index: u32,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<TurnOutput, EngineError>> + Send + 'a>>
    {
        Box::pin(async move {
            let req = Self::build_request(ctx, messages, tools);
            let turn_id = format!("{}#t{}", ctx.request_id, turn_index);
            let resp = self.engine.chat_turn(&turn_id, &req).await?;
            Ok(TurnOutput {
                content: resp.content,
                tool_calls: resp.tool_calls,
                prompt_tokens: resp.usage.prompt_tokens,
                completion_tokens: resp.usage.completion_tokens,
            })
        })
    }
}

/// Converte o messages_json do InferRequest em mensagens de chat.
pub fn parse_messages(messages_json: &str) -> Result<Vec<ChatMessage>, EngineError> {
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
        out.push(ChatMessage {
            role,
            content,
            ..Default::default()
        });
    }
    if out.is_empty() {
        return Err(EngineError::InferenceFailed("sem mensagens".into()));
    }
    Ok(out)
}

/// Monta a requisicao de chat a partir do InferRequest (testavel sem rede).
pub fn build_chat_request(req: &InferRequest) -> Result<ChatRequest, EngineError> {
    if req.model_name.trim().is_empty() {
        return Err(EngineError::ModelUnavailable("model_name vazio".into()));
    }
    Ok(ChatRequest {
        model: req.model_name.clone(),
        messages: parse_messages(&req.messages_json)?,
        response_format: None,
        max_tokens: Some(req.max_tokens),
        temperature: Some(f64::from(req.temperature)),
        stream: req.stream,
        provider: Some(ProviderRouting {
            require_parameters: Some(true),
            allow_fallbacks: Some(false),
            only: None,
            order: None,
        }),
        ..Default::default()
    })
}

/// Registra a telemetria e emite um evento estruturado (sem segredo, sem
/// prompt e sem conteúdo).
fn record_telemetry(
    sink: &TelemetrySink,
    jsonl: &Option<Arc<orch_common::TraceFile>>,
    request_id: &str,
    tele: CloudTelemetry,
) {
    tracing::info!(
        request_id = %request_id,
        generation_id = ?tele.generation_id,
        model_resolved = ?tele.model_resolved,
        prompt_tokens = tele.prompt_tokens,
        completion_tokens = tele.completion_tokens,
        cost_microusd = ?tele.cost_microusd,
        ttft_ms = tele.ttft_ms,
        total_ms = tele.total_ms,
        itl_max_us = tele.itl_max_us,
        itl_mean_us = tele.itl_mean_us,
        chunks = tele.chunks,
        failure = ?tele.failure,
        "telemetria de inferencia cloud"
    );
    if let Some(trace) = jsonl {
        let line = serde_json::json!({
            "event": "cloud_inference",
            "source": "agent",
            "ts_unix_ns": std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|d| u64::try_from(d.as_nanos()).ok())
                .unwrap_or(0),
            "request_id": request_id,
            "generation_id": tele.generation_id,
            "model_resolved": tele.model_resolved,
            "prompt_tokens": tele.prompt_tokens,
            "completion_tokens": tele.completion_tokens,
            "cost_microusd": tele.cost_microusd,
            "ttft_ms": tele.ttft_ms,
            "total_ms": tele.total_ms,
            "itl_max_us": tele.itl_max_us,
            "itl_mean_us": tele.itl_mean_us,
            "chunks": tele.chunks,
            "failure": tele.failure,
        });
        // A escrita é da thread do `TraceFile`: nunca bloqueia este worker.
        trace.write_json(&line);
    }
    sink.record(request_id, tele);
}

fn map_err(e: OpenRouterError) -> EngineError {
    match e {
        // M6: os quatro limites de tempo do cliente continuam sendo
        // timeout para o engine (o tipo fino fica na telemetria).
        OpenRouterError::Timeout(ms)
        | OpenRouterError::ConnectTimeout(ms)
        | OpenRouterError::FirstTokenTimeout(ms)
        | OpenRouterError::IdleTimeout(ms)
        | OpenRouterError::TotalTimeout(ms) => EngineError::Timeout(ms),
        OpenRouterError::Auth(_) | OpenRouterError::MissingApiKey(_) => {
            EngineError::ModelUnavailable(e.to_string())
        }
        other => EngineError::InferenceFailed(other.to_string()),
    }
}

impl Engine for CloudEngine {
    fn infer_stream(
        &self,
        req: InferRequest,
    ) -> Pin<Box<dyn Stream<Item = Result<Chunk, EngineError>> + Send>> {
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<Chunk, EngineError>>(16);
        let client = self.client.clone();
        let sink = self.telemetry.clone();
        let jsonl = self.telemetry_jsonl.clone();
        tokio::spawn(async move {
            let started = Instant::now();
            let request_id = req.request_id.clone();
            let mut tele = CloudTelemetry::default();
            let chat_req = match build_chat_request(&req) {
                Ok(r) => r,
                Err(e) => {
                    tele.failure = Some(e.to_string());
                    tele.total_ms = started.elapsed().as_millis() as u64;
                    record_telemetry(&sink, &jsonl, &request_id, tele);
                    let _ = tx.send(Err(e)).await;
                    return;
                }
            };
            let mut stream = match client.chat_stream(&chat_req).await {
                Ok(s) => s,
                Err(e) => {
                    // M6: a telemetria guarda o codigo tipado do cliente
                    // (`RC_TIMEOUT_IDLE`, ...), nao apenas "timeout".
                    tele.failure = Some(format!("{}: {}", e.code(), e));
                    let err = map_err(e);
                    tele.total_ms = started.elapsed().as_millis() as u64;
                    record_telemetry(&sink, &jsonl, &request_id, tele);
                    let _ = tx.send(Err(err)).await;
                    return;
                }
            };
            // seq_num monotono; is_final SO na completude (o cliente marca
            // o chunk final quando o provedor envia finish_reason).
            let mut seq = 0u32;
            let mut ttft: Option<u64> = None;
            // ITL: intervalo entre chunks consecutivos (M8).
            let mut last_chunk_at: Option<Instant> = None;
            let mut itl_sum_us: u128 = 0;
            let mut itl_count: u64 = 0;
            let mut itl_max_us: u64 = 0;
            while let Some(item) = stream.next().await {
                match item {
                    Ok(ch) => {
                        let now = Instant::now();
                        if ttft.is_none() {
                            ttft = Some(started.elapsed().as_millis() as u64);
                        }
                        if let Some(prev) = last_chunk_at {
                            let delta = u64::try_from(now.duration_since(prev).as_micros())
                                .unwrap_or(u64::MAX);
                            itl_sum_us = itl_sum_us.saturating_add(u128::from(delta));
                            itl_count += 1;
                            itl_max_us = itl_max_us.max(delta);
                        }
                        last_chunk_at = Some(now);
                        tele.chunks += 1;
                        if let Some(id) = &ch.id {
                            tele.generation_id = Some(id.clone());
                        }
                        if let Some(m) = &ch.model {
                            tele.model_resolved = Some(m.clone());
                        }
                        if let Some(u) = ch.usage {
                            tele.prompt_tokens = u.prompt_tokens;
                            tele.completion_tokens = u.completion_tokens;
                            tele.cost_microusd = u.cost_microusd;
                        }
                        let chunk = Chunk {
                            content: ch.delta,
                            seq_num: seq,
                            is_final: ch.is_final,
                            // totais reportados pelo provedor (chegam no
                            // chunk final; antes disso sao zero).
                            tokens_prompt: u32::try_from(tele.prompt_tokens).unwrap_or(u32::MAX),
                            tokens_completion: u32::try_from(tele.completion_tokens)
                                .unwrap_or(u32::MAX),
                        };
                        seq += 1;
                        if tx.send(Ok(chunk)).await.is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        tele.failure = Some(format!("{}: {}", e.code(), e));
                        let err = map_err(e);
                        let _ = tx.send(Err(err)).await;
                        break;
                    }
                }
            }
            tele.ttft_ms = ttft.unwrap_or(0);
            tele.total_ms = started.elapsed().as_millis() as u64;
            tele.itl_max_us = itl_max_us;
            tele.itl_mean_us = if itl_count > 0 {
                u64::try_from(itl_sum_us / u128::from(itl_count)).unwrap_or(u64::MAX)
            } else {
                0
            };
            record_telemetry(&sink, &jsonl, &request_id, tele);
        });
        Box::pin(futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req() -> InferRequest {
        InferRequest {
            request_id: "r".into(),
            messages_json: r#"[{"role":"user","content":"oi"}]"#.into(),
            model_name: "deepseek/deepseek-v4.1-flash-1017".into(),
            temperature: 0.1,
            max_tokens: 256,
            stream: true,
            timeout_ms: 30_000,
        }
    }

    /// Servidor SSE local (loopback, ZERO rede externa e ZERO inferência paga).
    async fn fake_sse(body: String) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let body = body.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = [0u8; 8192];
                    let _ = socket.read(&mut buf).await;
                    let head = format!(
                        "HTTP/1.1 200 X\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(body.as_bytes()).await;
                    let _ = socket.flush().await;
                });
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    /// M8: ITL entre chunks consecutivos (servidor que espaça os deltas).
    #[tokio::test]
    async fn itl_is_measured_between_consecutive_chunks() {
        async fn fake_sse_delayed(first: String, second: String, gap_ms: u64) -> String {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                loop {
                    let Ok((mut socket, _)) = listener.accept().await else {
                        break;
                    };
                    let (first, second) = (first.clone(), second.clone());
                    tokio::spawn(async move {
                        use tokio::io::{AsyncReadExt, AsyncWriteExt};
                        let mut buf = [0u8; 8192];
                        let _ = socket.read(&mut buf).await;
                        let head = format!(
                            "HTTP/1.1 200 X\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            first.len() + second.len()
                        );
                        let _ = socket.write_all(head.as_bytes()).await;
                        let _ = socket.write_all(first.as_bytes()).await;
                        let _ = socket.flush().await;
                        tokio::time::sleep(std::time::Duration::from_millis(gap_ms)).await;
                        let _ = socket.write_all(second.as_bytes()).await;
                        let _ = socket.flush().await;
                    });
                }
            });
            format!("http://127.0.0.1:{port}")
        }

        let first = "data: {\"id\":\"gen-y\",\"model\":\"deepseek/deepseek-v4.1-flash-1017\",\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\n".to_string();
        let second = concat!(
            "data: {\"id\":\"gen-y\",\"model\":\"deepseek/deepseek-v4.1-flash-1017\",\"choices\":[{\"delta\":{\"content\":\"b\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":1,\"completion_tokens\":2,\"total_tokens\":3,\"cost\":0.0005}}\n\n",
            "data: [DONE]\n\n"
        )
        .to_string();
        let base = fake_sse_delayed(first, second, 60).await;
        let cfg = OpenRouterConfig {
            base_url: base,
            live_requests_enabled: true,
            max_retries: 0,
            ..OpenRouterConfig::default()
        };
        let client = OpenRouterClient::with_key(cfg, Budget::new(1_000_000), "k".into()).unwrap();
        let engine = CloudEngine::new(client);
        let mut stream = engine.infer_stream(req());
        let mut deltas = String::new();
        while let Some(item) = futures_util::StreamExt::next(&mut stream).await {
            deltas.push_str(&item.unwrap().content);
        }
        assert_eq!(deltas, "ab");

        let mut tele = None;
        for _ in 0..50 {
            if let Some(t) = engine.take_telemetry("r") {
                tele = Some(t);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let tele = tele.expect("telemetria registrada");
        assert!(tele.chunks >= 2, "chunks={}", tele.chunks);
        assert!(
            tele.itl_max_us >= 40_000,
            "ITL maximo deveria refletir o intervalo entre chunks: {}",
            tele.itl_max_us
        );
        assert!(
            tele.itl_mean_us >= 40_000,
            "ITL medio: {}",
            tele.itl_mean_us
        );
        assert!(tele.itl_max_us >= tele.itl_mean_us);
    }

    /// M8: o sink JSONL grava UMA linha por inferência, com allowlist de
    /// campos (sem chave, sem prompt e sem conteúdo) — é o insumo do
    /// coletor do driver (o journal do engine não carrega tokens nem custo).
    #[tokio::test]
    async fn telemetry_jsonl_appends_one_sanitized_line_per_inference() {
        let body = concat!(
            "data: {\"id\":\"gen-z\",\"model\":\"deepseek/deepseek-v4.1-flash-1017\",\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\n",
            "data: {\"id\":\"gen-z\",\"model\":\"deepseek/deepseek-v4.1-flash-1017\",\"choices\":[{\"delta\":{\"content\":\"b\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":4,\"total_tokens\":7,\"cost\":0.0005}}\n\n",
            "data: [DONE]\n\n"
        )
        .to_string();
        let base = fake_sse(body).await;
        let cfg = OpenRouterConfig {
            base_url: base,
            live_requests_enabled: true,
            max_retries: 0,
            ..OpenRouterConfig::default()
        };
        let client = OpenRouterClient::with_key(cfg, Budget::new(1_000_000), "k".into()).unwrap();
        let path = std::env::temp_dir().join(format!("agent-tele-{}-jsonl", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let engine = CloudEngine::new(client)
            .with_telemetry_jsonl(&path)
            .expect("abre o jsonl");
        let mut stream = engine.infer_stream(req());
        while let Some(item) = futures_util::StreamExt::next(&mut stream).await {
            let _ = item.unwrap();
        }
        // a telemetria é gravada no fim da task (depois do JSONL)
        for _ in 0..50 {
            if engine.telemetry("r").is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        // A gravação no arquivo é assíncrona (thread do `TraceFile`): esperar
        // a fila drenar antes de ler.
        engine
            .telemetry_jsonl
            .as_ref()
            .expect("jsonl configurado")
            .flush()
            .expect("jsonl gravado");
        let content = std::fs::read_to_string(&path).expect("jsonl legivel");
        let lines: Vec<&str> = content.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(lines.len(), 1, "uma linha por inferencia: {content}");
        let v: serde_json::Value = serde_json::from_str(lines[0]).expect("json valido");
        assert_eq!(v["event"], "cloud_inference");
        assert_eq!(v["request_id"], "r");
        assert_eq!(v["generation_id"], "gen-z");
        assert_eq!(v["model_resolved"], "deepseek/deepseek-v4.1-flash-1017");
        assert_eq!(v["prompt_tokens"], 3);
        assert_eq!(v["completion_tokens"], 4);
        assert_eq!(v["cost_microusd"], 500);
        assert!(v.get("prompt").is_none(), "sem prompt");
        assert!(v.get("content").is_none(), "sem conteudo");
        assert!(v.get("api_key").is_none(), "sem chave");
        let _ = std::fs::remove_file(&path);
    }

    /// M8: a telemetria correlaciona request_id, generation id, modelo
    /// resolvido, tokens, custo (None = desconhecido), TTFT e tempo total.
    #[tokio::test]
    async fn telemetry_captures_generation_usage_and_latency() {
        let body = concat!(
            "data: {\"id\":\"gen-x\",\"model\":\"deepseek/deepseek-v4.1-flash-1017\",\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\n",
            "data: {\"id\":\"gen-x\",\"model\":\"deepseek/deepseek-v4.1-flash-1017\",\"choices\":[{\"delta\":{\"content\":\"b\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":7,\"total_tokens\":18,\"cost\":0.0005}}\n\n",
            "data: [DONE]\n\n"
        )
        .to_string();
        let base = fake_sse(body).await;
        let cfg = OpenRouterConfig {
            base_url: base,
            live_requests_enabled: true,
            max_retries: 0,
            ..OpenRouterConfig::default()
        };
        let client = OpenRouterClient::with_key(cfg, Budget::new(1_000_000), "k".into()).unwrap();
        let engine = CloudEngine::new(client);
        let mut stream = engine.infer_stream(req());
        let mut deltas = String::new();
        while let Some(item) = futures_util::StreamExt::next(&mut stream).await {
            deltas.push_str(&item.unwrap().content);
        }
        assert_eq!(deltas, "ab");

        // a telemetria e gravada ao final da task: espera breve
        let mut tele = None;
        for _ in 0..50 {
            if let Some(t) = engine.take_telemetry("r") {
                tele = Some(t);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let tele = tele.expect("telemetria registrada");
        assert_eq!(tele.generation_id.as_deref(), Some("gen-x"));
        assert_eq!(
            tele.model_resolved.as_deref(),
            Some("deepseek/deepseek-v4.1-flash-1017")
        );
        assert_eq!(tele.prompt_tokens, 11);
        assert_eq!(tele.completion_tokens, 7);
        assert_eq!(tele.cost_microusd, Some(500));
        assert!(tele.chunks >= 2);
        assert!(tele.failure.is_none());
        assert!(engine.telemetry("r").is_none(), "take remove a entrada");

        // M8: evidencia sanitizada gerada por execucao real contra o mock
        // local (so com WRITE_TRACE_EXAMPLE=1).
        if std::env::var("WRITE_TRACE_EXAMPLE").is_ok() {
            let line = serde_json::json!({
                "event": "cloud_inference",
                "source": "agent",
                "request_id": "r",
                "task_id": "r",
                "generation_id": tele.generation_id,
                "model_requested": "deepseek/deepseek-v4.1-flash-1017",
                "model_resolved": tele.model_resolved,
                "prompt_tokens": tele.prompt_tokens,
                "completion_tokens": tele.completion_tokens,
                "cost_microusd": tele.cost_microusd,
                "cost_source": "provider_reported",
                "ttft_ms": tele.ttft_ms,
                "cloud_rtt_ms": tele.total_ms,
                "chunks": tele.chunks,
                "failure": tele.failure,
                "note": "gerado por teste local contra servidor SSE em loopback; sem rede externa e sem inferencia paga"
            });
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../specs/frontier-dag-luna/evidence/OBSERVABILITY_TRACE_EXAMPLE.jsonl");
            std::fs::write(&path, format!("{line}\n")).expect("escreve trace");
        }
    }

    /// M5: fallback de modelo no streaming e rejeitado (o agente nao aceita
    /// um modelo diferente do pedido, exceto alias movel com til).
    #[tokio::test]
    async fn stream_fallback_to_another_model_is_rejected() {
        let body = concat!(
            "data: {\"id\":\"gen-y\",\"model\":\"outro/modelo-x\",\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\n",
            "data: [DONE]\n\n"
        )
        .to_string();
        let base = fake_sse(body).await;
        let cfg = OpenRouterConfig {
            base_url: base,
            live_requests_enabled: true,
            max_retries: 0,
            ..OpenRouterConfig::default()
        };
        let client = OpenRouterClient::with_key(cfg, Budget::new(1_000_000), "k".into()).unwrap();
        let engine = CloudEngine::new(client);
        let mut stream = engine.infer_stream(req());
        let mut failure = None;
        while let Some(item) = futures_util::StreamExt::next(&mut stream).await {
            if let Err(e) = item {
                failure = Some(e.to_string());
                break;
            }
        }
        let failure = failure.expect("fallback deve falhar");
        assert!(failure.contains("fallback"), "erro inesperado: {failure}");
    }

    /// Servidor HTTP local (loopback, ZERO rede externa) que devolve um corpo
    /// JSON — o caminho NÃO-streaming usado nos turnos com ferramentas.
    async fn fake_json(body: String) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let body = body.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = [0u8; 8192];
                    let _ = socket.read(&mut buf).await;
                    let head = format!(
                        "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(body.as_bytes()).await;
                    let _ = socket.flush().await;
                });
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    /// Turno com ferramentas: o modelo devolve `tool_calls` estruturados, os
    /// tokens do turno chegam ao laço e a telemetria é registrada por turno
    /// (request_id `{prefixo}#t{turno}`).
    #[tokio::test]
    async fn turn_model_returns_tool_calls_tokens_and_telemetry() {
        let body = serde_json::json!({
            "id": "gen-t", "model": "m",
            "choices": [{"message": {"content": null, "tool_calls": [
                {"id": "call_1", "type": "function",
                 "function": {"name": "filesystem_read_file",
                              "arguments": "{\"path\":\"a.txt\"}"}}
            ]}, "finish_reason": "tool_calls"}],
            "usage": {"prompt_tokens": 11, "completion_tokens": 3, "total_tokens": 14,
                      "cost": 0.0005}
        })
        .to_string();
        let base = fake_json(body).await;
        let cfg = OpenRouterConfig {
            base_url: base,
            live_requests_enabled: true,
            max_retries: 0,
            ..OpenRouterConfig::default()
        };
        let client = OpenRouterClient::with_key(cfg, Budget::new(1_000_000), "k".into()).unwrap();
        let engine = Arc::new(CloudEngine::new(client));
        let model = CloudTurnModel {
            engine: Arc::clone(&engine),
        };
        let ctx = TurnContext {
            request_id: "task-1#0".into(),
            model_name: "m".into(),
            temperature: 0.0,
            max_tokens: 64,
        };
        let messages = vec![ChatMessage {
            role: "user".into(),
            content: "leia".into(),
            ..Default::default()
        }];
        let tools = vec![openrouter::ToolDefinition {
            kind: "function".into(),
            function: openrouter::FunctionDefinition {
                name: "filesystem_read_file".into(),
                description: "le um arquivo".into(),
                parameters: serde_json::json!({"type": "object"}),
            },
        }];

        let out = model
            .turn(&ctx, &messages, &tools, 0)
            .await
            .expect("turno ok");
        assert!(out.content.is_empty());
        assert_eq!(out.tool_calls.len(), 1);
        assert_eq!(out.tool_calls[0].function.name, "filesystem_read_file");
        assert_eq!(out.prompt_tokens, 11);
        assert_eq!(out.completion_tokens, 3);

        let tele = engine
            .telemetry("task-1#0#t0")
            .expect("telemetria do turno registrada");
        assert_eq!(tele.prompt_tokens, 11);
        assert_eq!(tele.cost_microusd, Some(500));
        assert!(tele.failure.is_none());
    }

    /// Turno truncado (`finish_reason=length`) NAO derruba a task: o
    /// conteudo parcial segue para o laco (paridade com os bracos Python, que
    /// nao tratam truncamento como erro).
    #[tokio::test]
    async fn turn_tolerates_a_length_cut_response() {
        let body = serde_json::json!({
            "id": "gen-l", "model": "m",
            "choices": [{"message": {"content": "parcial"}, "finish_reason": "length"}],
            "usage": {"prompt_tokens": 3, "completion_tokens": 4, "total_tokens": 7}
        })
        .to_string();
        let base = fake_json(body).await;
        let cfg = OpenRouterConfig {
            base_url: base,
            live_requests_enabled: true,
            max_retries: 0,
            ..OpenRouterConfig::default()
        };
        let client = OpenRouterClient::with_key(cfg, Budget::new(1_000_000), "k".into()).unwrap();
        let engine = Arc::new(CloudEngine::new(client));
        let model = CloudTurnModel {
            engine: Arc::clone(&engine),
        };
        let ctx = TurnContext {
            request_id: "task-2#0".into(),
            model_name: "m".into(),
            temperature: 0.0,
            max_tokens: 64,
        };
        let messages = vec![ChatMessage {
            role: "user".into(),
            content: "oi".into(),
            ..Default::default()
        }];
        let out = model
            .turn(&ctx, &messages, &[], 0)
            .await
            .expect("turno truncado continua valido");
        assert_eq!(out.content, "parcial");
        assert_eq!(out.prompt_tokens, 3);
    }

    #[test]
    fn builds_request_with_model_and_provider_rules() {
        let r = build_chat_request(&req()).unwrap();
        assert_eq!(r.model, "deepseek/deepseek-v4.1-flash-1017");
        assert_eq!(r.messages.len(), 1);
        assert_eq!(r.messages[0].role, "user");
        assert_eq!(r.max_tokens, Some(256));
        assert!(r.stream);
        let p = r.provider.unwrap();
        assert_eq!(p.require_parameters, Some(true));
        assert_eq!(p.allow_fallbacks, Some(false));
    }

    #[test]
    fn empty_model_is_rejected() {
        let mut r = req();
        r.model_name = "  ".into();
        assert!(matches!(
            build_chat_request(&r),
            Err(EngineError::ModelUnavailable(_))
        ));
    }

    #[test]
    fn malformed_messages_are_rejected() {
        let mut r = req();
        r.messages_json = "nao e json".into();
        assert!(matches!(
            build_chat_request(&r),
            Err(EngineError::InferenceFailed(_))
        ));
        r.messages_json = "[]".into();
        assert!(build_chat_request(&r).is_err());
    }

    #[test]
    fn error_mapping_is_typed() {
        assert!(matches!(
            map_err(OpenRouterError::Timeout(10)),
            EngineError::Timeout(10)
        ));
        assert!(matches!(
            map_err(OpenRouterError::Auth(401)),
            EngineError::ModelUnavailable(_)
        ));
        assert!(matches!(
            map_err(OpenRouterError::Refusal),
            EngineError::InferenceFailed(_)
        ));
    }

    fn engine_sem_rede() -> CloudEngine {
        let client = OpenRouterClient::with_key(
            OpenRouterConfig::default(),
            Budget::new(1_000_000),
            "k".into(),
        )
        .unwrap();
        CloudEngine::new(client)
    }

    /// T-914-08: `take_telemetry` limpava só a chave exata. No laço de
    /// ferramentas cada turno é gravado sob `{request_id}#t{n}` — e essas
    /// entradas nunca saíam.
    #[test]
    fn take_telemetry_removes_the_whole_family_and_keeps_the_neighbors() {
        let engine = engine_sem_rede();
        let familia = ["task-1#0", "task-1#0#t0", "task-1#0#t1", "task-1#0#t1#c1"];
        let vizinhas = ["task-12", "task-1#0x", "task-1#1"];
        for key in familia.iter().chain(vizinhas.iter()) {
            record_telemetry(
                &engine.telemetry,
                &engine.telemetry_jsonl,
                key,
                CloudTelemetry::default(),
            );
        }

        assert!(
            engine.take_telemetry("task-1#0").is_some(),
            "a entrada da chave exata existe"
        );
        for key in familia {
            assert!(
                engine.telemetry(key).is_none(),
                "{key} deveria ter saído com a família"
            );
        }
        for key in vizinhas {
            assert!(
                engine.telemetry(key).is_some(),
                "{key} só partilha o prefixo e tem de ficar"
            );
        }
    }

    /// T-914-08: nada no agente chama a limpeza — o mapa crescia uma entrada
    /// por inferência (ou por turno, no laço de ferramentas) pela vida do
    /// processo.
    #[test]
    fn telemetry_map_has_a_ceiling() {
        let engine = engine_sem_rede();
        for i in 0..5_000 {
            record_telemetry(
                &engine.telemetry,
                &engine.telemetry_jsonl,
                &format!("r{i}"),
                CloudTelemetry::default(),
            );
        }
        assert!(
            engine.telemetry("r0").is_none() && engine.telemetry("r4999").is_some(),
            "o mapa de telemetria não tem teto: guardou as 5 000 entradas"
        );
    }

    /// T-914-08: cheio, sai a mais antiga (FIFO) — nunca a mais recente.
    #[test]
    fn telemetry_at_the_ceiling_evicts_the_oldest_entry() {
        let engine = engine_sem_rede().with_telemetry_capacity(4);
        for i in 0..10u64 {
            record_telemetry(
                &engine.telemetry,
                &engine.telemetry_jsonl,
                &format!("r{i}"),
                CloudTelemetry {
                    prompt_tokens: i,
                    ..CloudTelemetry::default()
                },
            );
        }
        assert_eq!(engine.telemetry_len(), 4, "o mapa fica no teto");
        for i in 0..6 {
            assert!(
                engine.telemetry(&format!("r{i}")).is_none(),
                "r{i} é das mais antigas e tinha de sair"
            );
        }
        for i in 6..10 {
            let tele = engine
                .telemetry(&format!("r{i}"))
                .expect("as quatro mais recentes ficam");
            assert_eq!(tele.prompt_tokens, i);
        }
    }

    /// T-914-08: teto `0` não guarda nada (o registro segue no log e no JSONL).
    #[test]
    fn telemetry_with_zero_capacity_keeps_nothing() {
        let engine = engine_sem_rede().with_telemetry_capacity(0);
        for i in 0..3 {
            record_telemetry(
                &engine.telemetry,
                &engine.telemetry_jsonl,
                &format!("r{i}"),
                CloudTelemetry::default(),
            );
        }
        assert_eq!(engine.telemetry_len(), 0);
        assert!(engine.telemetry("r0").is_none());
    }

    /// T-914-08: a telemetria dos turnos não se perde na limpeza — sai toda
    /// junta, e o mapa fica sem a família.
    #[test]
    fn take_telemetry_family_returns_every_turn_of_the_attempt() {
        let engine = engine_sem_rede();
        for (i, key) in ["task-1#0", "task-1#0#t0", "task-1#0#t1"]
            .iter()
            .enumerate()
        {
            record_telemetry(
                &engine.telemetry,
                &engine.telemetry_jsonl,
                key,
                CloudTelemetry {
                    completion_tokens: i as u64,
                    ..CloudTelemetry::default()
                },
            );
        }

        let familia = engine.take_telemetry_family("task-1#0");
        let chaves: Vec<&str> = familia.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(chaves, ["task-1#0", "task-1#0#t0", "task-1#0#t1"]);
        assert_eq!(
            familia
                .iter()
                .map(|(_, t)| t.completion_tokens)
                .sum::<u64>(),
            3
        );
        assert_eq!(engine.telemetry_len(), 0, "a família saiu toda");
        assert!(
            engine.take_telemetry_family("task-1#0").is_empty(),
            "tomar de novo não devolve nada"
        );
    }
}
