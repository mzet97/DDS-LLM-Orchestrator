//! Cliente OpenRouter (M2): chat completions, SSE, budget e erros tipados.
//!
//! Unico egress externo de inferencia do runtime ativo. Fail-closed:
//! - sem --allow-paid-api (live_requests_enabled) o cliente recusa;
//! - sem chave, erro tipado;
//! - budget bloqueia ANTES da chamada; consumo incerto cobra a reserva;
//! - fallback entre tiers e proibido (so o alias movel pode resolver diferente,
//!   e isso e registrado, nao silencioso).

use crate::catalog::ModelMetadata;
use futures_core::Stream;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub type Result<T> = std::result::Result<T, OpenRouterError>;

/// Mensagem de chat.
///
/// `tool_calls` (assistant) e `tool_call_id` (tool) só são serializados
/// quando presentes: o wire das mensagens sem ferramentas não muda.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
    /// Chamadas de ferramenta pedidas pelo modelo (mensagem `assistant`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    /// Correlação da mensagem `tool` com a chamada que a originou.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

/// Definição de uma ferramenta offered ao modelo (function calling).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolDefinition {
    #[serde(rename = "type")]
    pub kind: String,
    pub function: FunctionDefinition,
}

/// Descritor da função de uma ferramenta (nome, descrição e JSON Schema).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// Chamada de ferramenta pedida pelo modelo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type", default = "default_tool_kind")]
    pub kind: String,
    pub function: ToolCallFunction,
}

/// Função chamada pelo modelo: nome canônico e argumentos JSON (string do
/// protocolo — NÃO é parseada aqui; quem executa valida).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallFunction {
    pub name: String,
    pub arguments: String,
}

fn default_tool_kind() -> String {
    "function".to_string()
}

/// Formato de saida estruturada.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResponseFormat {
    #[serde(rename = "type")]
    pub kind: String,
    pub json_schema: JsonSchemaFormat,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JsonSchemaFormat {
    pub name: String,
    pub strict: bool,
    pub schema: Value,
}

/// Roteamento de provedor (nunca fallback entre tiers).
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct ProviderRouting {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub require_parameters: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_fallbacks: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<String>>,
}

/// Requisicao de chat.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_format: Option<ResponseFormat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    pub stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderRouting>,
    /// Ferramentas offered ao modelo; ausente = pedido sem function calling
    /// (o wire atual não muda).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<ToolDefinition>>,
}

/// Uso reportado (custo pode ser ausente: desconhecido, nunca zero).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub cost_microusd: Option<u64>,
    pub cached_tokens: Option<u64>,
}

/// Resposta de chat (nao-streaming).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatResponse {
    /// generation id do OpenRouter.
    pub id: String,
    /// modelo efetivamente resolvido.
    pub model: String,
    pub content: String,
    pub finish_reason: Option<String>,
    pub usage: Usage,
    pub provider: Option<String>,
    /// Chamadas de ferramenta pedidas pelo modelo (vazio quando não houver).
    pub tool_calls: Vec<ToolCall>,
}

/// Chunk de streaming.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamChunk {
    pub delta: String,
    pub model: Option<String>,
    pub finish_reason: Option<String>,
    pub is_final: bool,
    /// generation id do OpenRouter (quando reportado no SSE).
    pub id: Option<String>,
    /// usage reportado no stream (`stream_options.include_usage`).
    pub usage: Option<Usage>,
}

/// Erros tipados do gateway.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenRouterError {
    #[error("timeout apos {0} ms")]
    Timeout(u64),
    /// M6: timeout de CONEXAO (TCP/TLS) — nada foi enviado ao provedor,
    /// portanto nao e consumo incerto.
    #[error("timeout de conexao apos {0} ms")]
    ConnectTimeout(u64),
    /// M6: nenhum byte do corpo do stream dentro do limite ate o primeiro
    /// token (medido do inicio da requisicao).
    #[error("timeout ate o primeiro token apos {0} ms")]
    FirstTokenTimeout(u64),
    /// M6: inatividade de rede entre leituras do stream.
    #[error("inatividade de {0} ms no stream")]
    IdleTimeout(u64),
    /// M6: teto absoluto da inferencia (do envio ao ultimo chunk).
    #[error("timeout total apos {0} ms")]
    TotalTimeout(u64),
    #[error("rate limit (429) esgotado; retry_after={retry_after:?}")]
    RateLimit { retry_after: Option<u64> },
    #[error("pagamento/credito recusado (402) — parar admissoes")]
    PaymentRequired,
    #[error("autenticacao/autorizacao recusada (HTTP {0}) — nao repetir")]
    Auth(u16),
    #[error("recurso inexistente (404): {0}")]
    NotFound(String),
    #[error("requisicao invalida (HTTP {status}): {body}")]
    BadRequest { status: u16, body: String },
    #[error("erro do provedor (HTTP {status}): {body}")]
    Provider { status: u16, body: String },
    #[error("stream cortado: {0}")]
    StreamCut(String),
    #[error("JSON malformado: {0}")]
    MalformedJson(String),
    #[error("resposta truncada por limite de tokens (finish_reason=length)")]
    LengthCut,
    #[error("modelo recusou o conteudo (content_filter)")]
    Refusal,
    #[error("chamada cancelada")]
    Cancelled,
    #[error("orcamento excedido antes da chamada")]
    BudgetExceeded,
    #[error("chave de API ausente ({0})")]
    MissingApiKey(String),
    #[error("transporte: {0}")]
    Transport(String),
    #[error("saida estruturada nao suportada pelo modelo/endpoint: {0}")]
    SchemaUnsupported(String),
    #[error("fallback proibido: pedido {requested}, resolvido {resolved}")]
    FallbackForbidden { requested: String, resolved: String },
    #[error("chamadas pagas desabilitadas (live_requests_enabled=false)")]
    LiveDisabled,
    /// content nulo/vazio sem tool call nem raciocínio (M6): erro tipado,
    /// distinto de JSON malformado.
    #[error("resposta sem conteudo textual (content nulo) e sem tool call/raciocinio")]
    NullContent,
    /// Ledger financeiro indisponível ou recusou a reserva (fail-closed).
    #[error("ledger financeiro: {0}")]
    Ledger(String),
}

impl OpenRouterError {
    /// Nome estavel para audit/metricas.
    pub fn code(&self) -> &'static str {
        match self {
            OpenRouterError::Timeout(_) => "RC_TIMEOUT",
            OpenRouterError::ConnectTimeout(_) => "RC_TIMEOUT_CONNECT",
            OpenRouterError::FirstTokenTimeout(_) => "RC_TIMEOUT_FIRST_TOKEN",
            OpenRouterError::IdleTimeout(_) => "RC_TIMEOUT_IDLE",
            OpenRouterError::TotalTimeout(_) => "RC_TIMEOUT_TOTAL",
            OpenRouterError::RateLimit { .. } => "RC_RATE_LIMIT",
            OpenRouterError::PaymentRequired => "RC_PAYMENT_REQUIRED",
            OpenRouterError::Auth(_) => "RC_AUTH",
            OpenRouterError::NotFound(_) => "RC_NOT_FOUND",
            OpenRouterError::BadRequest { .. } => "RC_BAD_REQUEST",
            OpenRouterError::Provider { .. } => "RC_PROVIDER_ERROR",
            OpenRouterError::StreamCut(_) => "RC_STREAM_CUT",
            OpenRouterError::MalformedJson(_) => "RC_SCHEMA_MISMATCH",
            OpenRouterError::LengthCut => "RC_LENGTH_CUT",
            OpenRouterError::Refusal => "RC_REFUSAL",
            OpenRouterError::Cancelled => "RC_CANCELLED",
            OpenRouterError::BudgetExceeded => "RC_BUDGET_EXCEEDED",
            OpenRouterError::MissingApiKey(_) => "RC_AUTH",
            OpenRouterError::Transport(_) => "RC_PROVIDER_ERROR",
            OpenRouterError::SchemaUnsupported(_) => "RC_SCHEMA_UNSUPPORTED",
            OpenRouterError::FallbackForbidden { .. } => "RC_FALLBACK_FORBIDDEN",
            OpenRouterError::LiveDisabled => "RC_LIVE_DISABLED",
            OpenRouterError::Ledger(_) => "RC_LEDGER",
            OpenRouterError::NullContent => "RC_NULL_CONTENT",
        }
    }

    /// O erro indica consumo possivelmente ja faturado?
    pub fn uncertain_charge(&self) -> bool {
        // `ConnectTimeout` fica de fora: sem conexao estabelecida nada foi
        // enviado ao provedor (custo zero, nao incerto).
        matches!(
            self,
            OpenRouterError::Timeout(_)
                | OpenRouterError::FirstTokenTimeout(_)
                | OpenRouterError::IdleTimeout(_)
                | OpenRouterError::TotalTimeout(_)
                | OpenRouterError::Provider { .. }
                | OpenRouterError::StreamCut(_)
                | OpenRouterError::MalformedJson(_)
        )
    }

    pub fn retryable(&self) -> bool {
        matches!(
            self,
            OpenRouterError::RateLimit { .. }
                | OpenRouterError::Timeout(_)
                | OpenRouterError::ConnectTimeout(_)
                | OpenRouterError::FirstTokenTimeout(_)
                | OpenRouterError::IdleTimeout(_)
                | OpenRouterError::TotalTimeout(_)
                | OpenRouterError::Provider { .. }
        )
    }
}

/// Configuracao do ledger da campanha (REQ-FINOPS-001).
#[derive(Debug, Clone)]
pub struct LedgerConfig {
    pub path: std::path::PathBuf,
    pub campaign_id: String,
    pub profile: String,
    pub process_id: String,
    pub holder: String,
    /// Braço que está gastando (`dds`, `maf`, `langgraph`, `planner`).
    pub framework: String,
}

/// Orcamento com reserva atomica (nós paralelos nao estouram o teto).
///
/// Quando ligado a um ledger (`with_ledger`), a reserva no ledger é
/// **autoritativa** e fail-closed: se o ledger recusar ou estiver indisponível,
/// a chamada não acontece (REQ-FINOPS-002/004). O controle local continua
/// valendo como teto do processo.
#[derive(Debug)]
pub struct Budget {
    limit_micro: u64,
    spent: AtomicU64,
    reserved: AtomicU64,
    ledger: Option<std::sync::Mutex<crate::ledger::Ledger>>,
    ledger_cfg: Option<LedgerConfig>,
    /// (reservado, reservation_id) na ordem das reservas.
    pending: std::sync::Mutex<Vec<(u64, String)>>,
}

impl Budget {
    pub fn new(limit_micro: u64) -> Self {
        Self {
            limit_micro,
            spent: AtomicU64::new(0),
            reserved: AtomicU64::new(0),
            ledger: None,
            ledger_cfg: None,
            pending: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// Budget ligado ao ledger da campanha. Falha (fail-closed) se o ledger não
    /// puder ser aberto.
    pub fn with_ledger(limit_micro: u64, cfg: LedgerConfig) -> Result<Self> {
        let ledger = crate::ledger::Ledger::open(&cfg.path)
            .map_err(|e| OpenRouterError::Ledger(e.to_string()))?;
        Ok(Self {
            limit_micro,
            spent: AtomicU64::new(0),
            reserved: AtomicU64::new(0),
            ledger: Some(std::sync::Mutex::new(ledger)),
            ledger_cfg: Some(cfg),
            pending: std::sync::Mutex::new(Vec::new()),
        })
    }

    /// Reserva atomica: falha se gasto + reservado + pedido ultrapassar o teto.
    pub fn try_reserve(&self, micro: u64) -> Result<()> {
        // 1) ledger autoritativo (quando presente)
        let mut reservation_id = None;
        if let (Some(ledger), Some(cfg)) = (&self.ledger, &self.ledger_cfg) {
            let mut guard = ledger
                .lock()
                .map_err(|_| OpenRouterError::Ledger("lock do ledger envenenado".into()))?;
            let id = guard
                .reserve(
                    &cfg.campaign_id,
                    &cfg.profile,
                    &cfg.process_id,
                    &cfg.holder,
                    micro,
                )
                .map_err(|e| OpenRouterError::Ledger(e.to_string()))?;
            reservation_id = Some(id);
        }

        // 2) teto local do processo
        loop {
            let reserved = self.reserved.load(Ordering::SeqCst);
            let spent = self.spent.load(Ordering::SeqCst);
            if spent + reserved + micro > self.limit_micro {
                if let (Some(ledger), Some(id)) = (&self.ledger, reservation_id.as_deref()) {
                    if let Ok(mut guard) = ledger.lock() {
                        let _ = guard.release(id, "teto local do processo atingido");
                    }
                }
                return Err(OpenRouterError::BudgetExceeded);
            }
            if self
                .reserved
                .compare_exchange(
                    reserved,
                    reserved + micro,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                )
                .is_ok()
            {
                break;
            }
        }

        if let Some(id) = reservation_id {
            if let Ok(mut pending) = self.pending.lock() {
                pending.push((micro, id));
            }
        }
        Ok(())
    }

    /// Fecha a reserva com o custo real (None = incerto: cobra a reserva).
    ///
    /// No ledger, `None` é custo **desconhecido**: a reserva permanece em
    /// estado `unknown` e continua contando como outstanding (REQ-FINOPS-003).
    pub fn settle(&self, reserved_micro: u64, actual_micro: Option<u64>) {
        self.reserved.fetch_sub(reserved_micro, Ordering::SeqCst);
        let charged = actual_micro.unwrap_or(reserved_micro);
        self.spent.fetch_add(charged, Ordering::SeqCst);

        if let (Some(ledger), Some(cfg)) = (&self.ledger, &self.ledger_cfg) {
            let entry = self.pending.lock().ok().and_then(|mut pending| {
                let idx = pending
                    .iter()
                    .position(|(amount, _)| *amount == reserved_micro)?;
                Some(pending.remove(idx))
            });
            if let Some((_, id)) = entry {
                let call = crate::ledger::CallRecord {
                    framework: cfg.framework.clone(),
                    cost_status: if actual_micro.is_some() {
                        "known"
                    } else {
                        "unknown"
                    }
                    .to_string(),
                    ..Default::default()
                };
                if let Ok(mut guard) = ledger.lock() {
                    let _ = guard.reconcile(&id, actual_micro, &call);
                }
            }
        }
    }

    pub fn spent_micro(&self) -> u64 {
        self.spent.load(Ordering::SeqCst)
    }

    pub fn reserved_micro(&self) -> u64 {
        self.reserved.load(Ordering::SeqCst)
    }

    pub fn limit_micro(&self) -> u64 {
        self.limit_micro
    }

    /// Estado do ledger da campanha (quando ligado).
    pub fn ledger_status(
        &self,
    ) -> Option<std::result::Result<crate::ledger::LedgerStatus, String>> {
        let ledger = self.ledger.as_ref()?;
        let cfg = self.ledger_cfg.as_ref()?;
        let guard = ledger.lock().ok()?;
        Some(guard.status(&cfg.campaign_id).map_err(|e| e.to_string()))
    }
}

/// Configuracao do cliente (sem segredo).
#[derive(Debug, Clone)]
pub struct OpenRouterConfig {
    pub base_url: String,
    pub api_key_env: String,
    /// Teto ABSOLUTO de uma inferencia (do envio ao ultimo chunk).
    pub timeout: Duration,
    /// M6: limite de conexao (TCP+TLS). Estourar aqui significa que NADA
    /// foi enviado ao provedor.
    pub connect_timeout: Duration,
    /// M6: do inicio da requisicao ate o primeiro byte do corpo do stream.
    pub first_token_timeout: Duration,
    /// M6: inatividade maxima de rede entre leituras do stream.
    pub idle_timeout: Duration,
    pub max_retries: u32,
    pub live_requests_enabled: bool,
    pub http_referer: Option<String>,
    pub x_title: Option<String>,
    /// Teto por chamada usada na reserva (micro-USD) quando o custo e desconhecido.
    pub reserve_microusd_per_call: u64,
    /// Limite global de chamadas simultaneas (backpressure).
    pub max_concurrent: u32,
}

impl Default for OpenRouterConfig {
    fn default() -> Self {
        Self {
            base_url: "https://openrouter.ai/api/v1".into(),
            api_key_env: "OPENROUTER_API_KEY".into(),
            // Paridade com `baselines/py/baselines/driver.py` (`--timeout-s 180.0`):
            // turnos com reasoning / tool-calling no OpenRouter excedem 60 s em
            // cenarios reais (evidencia 2026-12-18: 6/6 falhas de `agent --engine cloud`
            // eram `RC_TIMEOUT_TOTAL` aos 60 000 ms).
            timeout: Duration::from_millis(180_000),
            connect_timeout: Duration::from_millis(10_000),
            first_token_timeout: Duration::from_millis(90_000),
            idle_timeout: Duration::from_millis(90_000),
            max_retries: 2,
            live_requests_enabled: false,
            http_referer: None,
            x_title: Some("dds-llm-orchestrator".into()),
            reserve_microusd_per_call: 50_000,
            max_concurrent: 4,
        }
    }
}

impl OpenRouterConfig {
    /// Ajusta `timeout` total e reescala `connect_timeout`, `first_token_timeout`
    /// e `idle_timeout` de forma consistente (garantindo `<= timeout`).
    pub fn with_timeout(mut self, total: Duration) -> Self {
        let total = total.max(Duration::from_millis(1));
        let half = total / 2;
        let stream_limit = half.max(Duration::from_millis(30_000)).min(total);
        self.timeout = total;
        self.connect_timeout = self.connect_timeout.min(total);
        self.first_token_timeout = stream_limit;
        self.idle_timeout = stream_limit;
        self
    }
}

/// Cliente HTTP do OpenRouter.
pub struct OpenRouterClient {
    http: reqwest::Client,
    cfg: OpenRouterConfig,
    api_key: String,
    budget: Arc<Budget>,
    semaphore: Arc<tokio::sync::Semaphore>,
}

impl OpenRouterClient {
    pub fn from_env(cfg: OpenRouterConfig, budget: Budget) -> Result<Self> {
        let key = std::env::var(&cfg.api_key_env)
            .ok()
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| OpenRouterError::MissingApiKey(cfg.api_key_env.clone()))?;
        Self::with_key(cfg, budget, key)
    }

    /// Ambiente tem precedencia; sem chave, le do arquivo .env (nunca versionado).
    pub fn from_env_or_dotenv(
        cfg: OpenRouterConfig,
        budget: Budget,
        path: &std::path::Path,
    ) -> Result<Self> {
        if let Ok(key) = std::env::var(&cfg.api_key_env) {
            if !key.trim().is_empty() {
                return Self::with_key(cfg, budget, key);
            }
        }
        match read_key_from_dotenv(path, &cfg.api_key_env) {
            Some(key) => Self::with_key(cfg, budget, key),
            None => Err(OpenRouterError::MissingApiKey(cfg.api_key_env.clone())),
        }
    }

    pub fn with_key(cfg: OpenRouterConfig, budget: Budget, api_key: String) -> Result<Self> {
        Self::validate_base_url(&cfg.base_url)?;
        // M6: o timeout global do reqwest foi removido (cortaria streams
        // longos no meio). Os limites passaram a ser explicitos: conexao no
        // builder; total/primeiro token/inatividade no codigo.
        let http = reqwest::Client::builder()
            .connect_timeout(cfg.connect_timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| OpenRouterError::Transport(redact(&e.to_string())))?;
        let semaphore = Arc::new(tokio::sync::Semaphore::new(
            cfg.max_concurrent.max(1) as usize
        ));
        Ok(Self {
            http,
            cfg,
            api_key,
            budget: Arc::new(budget),
            semaphore,
        })
    }

    /// Base so em HTTPS, exceto loopback (testes com mock server).
    pub fn validate_base_url(url: &str) -> Result<()> {
        if url.starts_with("https://") {
            return Ok(());
        }
        if url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost") {
            return Ok(());
        }
        Err(OpenRouterError::Transport(format!(
            "base_url deve ser https (recebido: {})",
            url.chars().take(40).collect::<String>()
        )))
    }

    pub fn budget(&self) -> &Budget {
        &self.budget
    }

    pub fn config(&self) -> &OpenRouterConfig {
        &self.cfg
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{}", self.cfg.base_url.trim_end_matches('/'), path)
    }

    fn request(&self, path: &str, body: &Value) -> reqwest::RequestBuilder {
        let mut rb = self
            .http
            .post(self.url(path))
            .bearer_auth(&self.api_key)
            .json(body);
        if let Some(r) = &self.cfg.http_referer {
            rb = rb.header("HTTP-Referer", r);
        }
        if let Some(t) = &self.cfg.x_title {
            rb = rb.header("X-Title", t);
        }
        rb
    }

    fn guard_live(&self) -> Result<()> {
        if !self.cfg.live_requests_enabled {
            return Err(OpenRouterError::LiveDisabled);
        }
        Ok(())
    }

    /// Preflight sem custo de inferencia: GET /models.
    pub async fn list_models(&self) -> Result<Vec<ModelMetadata>> {
        let deadline = tokio::time::Instant::now() + self.cfg.timeout;
        let total_ms = self.cfg.timeout.as_millis() as u64;
        let resp = match tokio::time::timeout_at(
            deadline,
            self.http
                .get(self.url("models"))
                .bearer_auth(&self.api_key)
                .send(),
        )
        .await
        {
            Err(_) => return Err(OpenRouterError::TotalTimeout(total_ms)),
            Ok(Err(e)) => {
                return Err(Self::map_transport(
                    &e,
                    self.cfg.connect_timeout,
                    self.cfg.timeout,
                ))
            }
            Ok(Ok(r)) => r,
        };
        let status = resp.status();
        let text = match tokio::time::timeout_at(deadline, resp.text()).await {
            Err(_) => return Err(OpenRouterError::TotalTimeout(total_ms)),
            Ok(Err(e)) => return Err(OpenRouterError::Transport(redact(&e.to_string()))),
            Ok(Ok(t)) => t,
        };
        if !status.is_success() {
            return Err(Self::map_status(status.as_u16(), &text, None));
        }
        let v: Value = serde_json::from_str(&text)
            .map_err(|e| OpenRouterError::MalformedJson(e.to_string()))?;
        let data = v
            .get("data")
            .and_then(|d| d.as_array())
            .ok_or_else(|| OpenRouterError::MalformedJson("sem data[]".into()))?;
        Ok(data
            .iter()
            .filter_map(|m| serde_json::from_value::<ModelMetadata>(m.clone()).ok())
            .collect())
    }

    /// Classifica um erro de transporte (M6).
    ///
    /// Timeout de CONEXAO significa que nada foi enviado ao provedor: nao e
    /// consumo incerto (a reserva fecha com custo zero).
    fn map_transport(e: &reqwest::Error, connect: Duration, total: Duration) -> OpenRouterError {
        if e.is_connect() {
            if e.is_timeout() {
                OpenRouterError::ConnectTimeout(connect.as_millis() as u64)
            } else {
                OpenRouterError::Transport(redact(&e.to_string()))
            }
        } else if e.is_timeout() {
            OpenRouterError::TotalTimeout(total.as_millis() as u64)
        } else {
            OpenRouterError::Transport(redact(&e.to_string()))
        }
    }

    fn map_status(status: u16, text: &str, retry_after: Option<u64>) -> OpenRouterError {
        let body: String = text.chars().take(256).collect();
        match status {
            401 | 403 => OpenRouterError::Auth(status),
            402 => OpenRouterError::PaymentRequired,
            404 => OpenRouterError::NotFound(body),
            408 => OpenRouterError::Timeout(0),
            429 => OpenRouterError::RateLimit { retry_after },
            s if s >= 500 => OpenRouterError::Provider { status: s, body },
            s => OpenRouterError::BadRequest { status: s, body },
        }
    }

    async fn attempt(&self, body: &Value, lenient: bool) -> Result<ChatResponse> {
        let _permit = self
            .semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| OpenRouterError::Cancelled)?;
        let reserved = self.cfg.reserve_microusd_per_call;
        self.budget.try_reserve(reserved)?;
        // M6: teto ABSOLUTO da inferencia (envio + leitura do corpo).
        let deadline = tokio::time::Instant::now() + self.cfg.timeout;
        let total_ms = self.cfg.timeout.as_millis() as u64;
        let resp =
            match tokio::time::timeout_at(deadline, self.request("chat/completions", body).send())
                .await
            {
                Err(_) => {
                    self.budget.settle(reserved, None);
                    return Err(OpenRouterError::TotalTimeout(total_ms));
                }
                Ok(Err(e)) => {
                    let err = Self::map_transport(&e, self.cfg.connect_timeout, self.cfg.timeout);
                    if err.uncertain_charge() {
                        self.budget.settle(reserved, None);
                    } else {
                        self.budget.settle(reserved, Some(0));
                    }
                    return Err(err);
                }
                Ok(Ok(r)) => r,
            };
        let status = resp.status();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok());
        let text = match tokio::time::timeout_at(deadline, resp.text()).await {
            Err(_) => {
                self.budget.settle(reserved, None);
                return Err(OpenRouterError::TotalTimeout(total_ms));
            }
            Ok(Err(e)) => {
                // corpo interrompido depois do envio: consumo incerto.
                self.budget.settle(reserved, None);
                return Err(OpenRouterError::Transport(redact(&e.to_string())));
            }
            Ok(Ok(t)) => t,
        };
        if !status.is_success() {
            let err = Self::map_status(status.as_u16(), &text, retry_after);
            // 4xx/429 nao devem ter sido faturados; 5xx e incerto.
            if err.uncertain_charge() {
                self.budget.settle(reserved, None);
            } else {
                self.budget.settle(reserved, Some(0));
            }
            return Err(err);
        }
        let parsed = if lenient {
            parse_chat_response_lenient(&text, body)
        } else {
            parse_chat_response(&text, body)
        };
        match &parsed {
            Ok(r) => self.budget.settle(reserved, r.usage.cost_microusd),
            Err(e) => {
                if e.uncertain_charge() {
                    self.budget.settle(reserved, None);
                } else {
                    self.budget.settle(reserved, Some(0));
                }
            }
        }
        parsed
    }

    /// Chamada de chat com retries seguros (429/5xx/timeout), ESTRITA.
    pub async fn chat(&self, req: &ChatRequest) -> Result<ChatResponse> {
        self.chat_impl(req, false).await
    }

    /// Igual a [`chat`], mas TOLERANTE a `finish_reason=length`: usada nos
    /// turnos com ferramentas, onde uma resposta truncada ainda carrega
    /// conteudo parcial e/ou tool_calls uteis (paridade com os bracos Python).
    pub async fn chat_lenient(&self, req: &ChatRequest) -> Result<ChatResponse> {
        self.chat_impl(req, true).await
    }

    async fn chat_impl(&self, req: &ChatRequest, lenient: bool) -> Result<ChatResponse> {
        self.guard_live()?;
        let mut body =
            serde_json::to_value(req).map_err(|e| OpenRouterError::MalformedJson(e.to_string()))?;
        if let Some(obj) = body.as_object_mut() {
            obj.remove("stream");
            obj.insert("stream".into(), json!(false));
        }
        let mut last: Option<OpenRouterError> = None;
        for attempt in 0..=self.cfg.max_retries {
            match self.attempt(&body, lenient).await {
                Ok(r) => {
                    Self::guard_fallback(req, &r)?;
                    return Ok(r);
                }
                Err(e) => {
                    let retryable = e.retryable();
                    last = Some(e);
                    if !retryable || attempt == self.cfg.max_retries {
                        break;
                    }
                    let base = 200u64 << attempt;
                    let jitter = (std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.subsec_millis() as u64)
                        .unwrap_or(0))
                        % 100;
                    tokio::time::sleep(Duration::from_millis(base + jitter)).await;
                }
            }
        }
        Err(last.unwrap_or(OpenRouterError::Provider {
            status: 0,
            body: "sem tentativa".into(),
        }))
    }

    /// Streaming SSE: chunks incrementais, fim so na completude.
    pub async fn chat_stream(&self, req: &ChatRequest) -> Result<ChatStream> {
        self.guard_live()?;
        let reserved = self.cfg.reserve_microusd_per_call;
        self.budget.try_reserve(reserved)?;
        let mut body = match serde_json::to_value(req) {
            Ok(v) => v,
            Err(e) => {
                self.budget.settle(reserved, Some(0));
                return Err(OpenRouterError::MalformedJson(e.to_string()));
            }
        };
        if let Some(obj) = body.as_object_mut() {
            obj.insert("stream".into(), json!(true));
            // M8: pede usage no stream — sem isso o custo fica desconhecido.
            obj.insert("stream_options".into(), json!({"include_usage": true}));
        }
        // Adquire o permit ANTES de enviar a requisicao HTTP paga e antes de
        // ancorar `started`, garantindo que `max_concurrent` limite a inferencia
        // no provedor e que a espera na fila nao consuma os timeouts do stream.
        let permit = match self.semaphore.clone().acquire_owned().await {
            Ok(p) => p,
            Err(_) => {
                self.budget.settle(reserved, Some(0));
                return Err(OpenRouterError::Cancelled);
            }
        };
        // M6: `started` ancora os limites do stream (primeiro token,
        // inatividade e total) no inicio da requisicao.
        let started = tokio::time::Instant::now();
        let first_ms = self.cfg.first_token_timeout.as_millis() as u64;
        let resp = match tokio::time::timeout_at(
            started + self.cfg.first_token_timeout,
            self.request("chat/completions", &body).send(),
        )
        .await
        {
            Err(_) => {
                self.budget.settle(reserved, None);
                return Err(OpenRouterError::FirstTokenTimeout(first_ms));
            }
            Ok(Err(e)) => {
                let err = Self::map_transport(&e, self.cfg.connect_timeout, self.cfg.timeout);
                if err.uncertain_charge() {
                    self.budget.settle(reserved, None);
                } else {
                    self.budget.settle(reserved, Some(0));
                }
                return Err(err);
            }
            Ok(Ok(r)) => r,
        };
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            let err = Self::map_status(status.as_u16(), &text, None);
            if err.uncertain_charge() {
                self.budget.settle(reserved, None);
            } else {
                self.budget.settle(reserved, Some(0));
            }
            return Err(err);
        }
        Ok(ChatStream::new(
            resp,
            self.budget.clone(),
            reserved,
            permit,
            req.model.clone(),
            StreamTimeouts {
                first_token: self.cfg.first_token_timeout,
                idle: self.cfg.idle_timeout,
                total: self.cfg.timeout,
            },
            started,
        ))
    }

    fn guard_fallback(req: &ChatRequest, resp: &ChatResponse) -> Result<()> {
        if resp.model == req.model {
            return Ok(());
        }
        // Alias movel (prefixo til) pode resolver para outro id: registra-se.
        if req.model.starts_with('~') {
            return Ok(());
        }
        Err(OpenRouterError::FallbackForbidden {
            requested: req.model.clone(),
            resolved: resp.model.clone(),
        })
    }
}

/// Stream de chunks SSE.
///
/// A reserva de orcamento e FECHADA no drop: com custo real quando o stream
/// reportou `usage.cost`, e com a reserva integral quando o custo e
/// desconhecido (consumo incerto cobra a reserva — nunca zero).
pub struct ChatStream {
    inner: Pin<Box<dyn Stream<Item = Result<StreamChunk>> + Send>>,
    /// Permanece retido ate o stream terminar (limite de concorrencia).
    _permit: Option<tokio::sync::OwnedSemaphorePermit>,
    budget: Arc<Budget>,
    reserved_micro: u64,
    observed_cost: Arc<AtomicU64>,
    saw_cost: Arc<AtomicBool>,
}

impl Drop for ChatStream {
    fn drop(&mut self) {
        let actual = if self.saw_cost.load(Ordering::SeqCst) {
            Some(self.observed_cost.load(Ordering::SeqCst))
        } else {
            None
        };
        self.budget.settle(self.reserved_micro, actual);
    }
}

/// Limites de tempo do stream (M6).
#[derive(Debug, Clone, Copy)]
pub struct StreamTimeouts {
    /// Do inicio da requisicao ate o primeiro byte do corpo.
    pub first_token: Duration,
    /// Inatividade maxima de rede entre leituras.
    pub idle: Duration,
    /// Teto absoluto da inferencia.
    pub total: Duration,
}

impl ChatStream {
    fn new(
        resp: reqwest::Response,
        budget: Arc<Budget>,
        reserved_micro: u64,
        permit: tokio::sync::OwnedSemaphorePermit,
        requested_model: String,
        timeouts: StreamTimeouts,
        started: tokio::time::Instant,
    ) -> Self {
        let buffer: Vec<u8> = Vec::new();
        let finished = false;
        let last_id: Option<String> = None;
        let last_usage: Option<Usage> = None;
        // Chunk final retido até o fim do stream (ver abaixo).
        let pending: Option<StreamChunk> = None;
        let observed_cost = Arc::new(AtomicU64::new(0));
        let saw_cost = Arc::new(AtomicBool::new(false));
        let cost_writer = observed_cost.clone();
        let saw_writer = saw_cost.clone();
        let body = resp.bytes_stream();
        // M6: limites de tempo aplicados por LEITURA de rede. `first_token`
        // = do inicio da requisicao ate o primeiro byte do corpo; `idle` =
        // inatividade entre leituras; `total` = teto absoluto.
        // `Box::pin` mantém o adaptador `Unpin` para o `next()` do
        // desdobramento seguinte.
        let timed = Box::pin(futures_util::stream::unfold(
            (body, false, started),
            move |(mut body, mut first_seen, mut last)| async move {
                use futures_util::StreamExt;
                let now = tokio::time::Instant::now();
                let total_deadline = started + timeouts.total;
                if now >= total_deadline {
                    return Some((
                        Err(OpenRouterError::TotalTimeout(
                            timeouts.total.as_millis() as u64
                        )),
                        (body, first_seen, last),
                    ));
                }
                let wait = if first_seen {
                    last + timeouts.idle
                } else {
                    started + timeouts.first_token
                };
                let deadline = if wait < total_deadline {
                    wait
                } else {
                    total_deadline
                };
                match tokio::time::timeout_at(deadline, body.next()).await {
                    Err(_) => {
                        let err = if tokio::time::Instant::now() >= total_deadline {
                            OpenRouterError::TotalTimeout(timeouts.total.as_millis() as u64)
                        } else if first_seen {
                            OpenRouterError::IdleTimeout(timeouts.idle.as_millis() as u64)
                        } else {
                            OpenRouterError::FirstTokenTimeout(
                                timeouts.first_token.as_millis() as u64
                            )
                        };
                        Some((Err(err), (body, first_seen, last)))
                    }
                    Ok(Some(Ok(bytes))) => {
                        first_seen = true;
                        last = tokio::time::Instant::now();
                        Some((Ok(bytes), (body, first_seen, last)))
                    }
                    Ok(Some(Err(e))) => Some((
                        Err(OpenRouterError::StreamCut(redact(&e.to_string()))),
                        (body, first_seen, last),
                    )),
                    Ok(None) => None,
                }
            },
        ));
        let inner = futures_util::stream::unfold(
            (timed, buffer, finished, last_id, last_usage, pending),
            move |(
                mut stream,
                mut buffer,
                mut finished,
                mut last_id,
                mut last_usage,
                mut pending,
            )| {
                let cost_writer = cost_writer.clone();
                let saw_writer = saw_writer.clone();
                let requested = requested_model.clone();
                async move {
                    if finished {
                        return None;
                    }
                    use futures_util::StreamExt;
                    loop {
                        if let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
                            let raw_line: Vec<u8> = buffer.drain(..=pos).collect();
                            let line = String::from_utf8_lossy(&raw_line).trim().to_string();
                            if line.is_empty() {
                                continue;
                            }
                            let Some(payload) = line.strip_prefix("data:") else {
                                continue;
                            };
                            let payload = payload.trim();
                            if payload == "[DONE]" {
                                finished = true;
                                // O `usage` (tokens/custo) pode chegar em chunk
                                // POSTERIOR ao `finish_reason` no provedor real:
                                // o chunk final fica retido e sai aqui, já com o
                                // usage acumulado. Sem isso, tokens e custo se
                                // perdiam (medido no piloto cloud de 2026-12-09).
                                let chunk = match pending.take() {
                                    Some(mut held) => {
                                        held.usage = last_usage.or(held.usage);
                                        held.id = last_id.clone().or(held.id);
                                        held
                                    }
                                    None => StreamChunk {
                                        delta: String::new(),
                                        model: None,
                                        finish_reason: None,
                                        is_final: true,
                                        id: last_id.clone(),
                                        usage: last_usage,
                                    },
                                };
                                return Some((
                                    Ok(chunk),
                                    (stream, buffer, finished, last_id, last_usage, pending),
                                ));
                            }
                            match serde_json::from_str::<Value>(payload) {
                                Ok(v) => {
                                    let delta = v
                                        .get("choices")
                                        .and_then(|c| c.as_array())
                                        .and_then(|a| a.first())
                                        .and_then(|c| c.get("delta"))
                                        .and_then(|d| d.get("content"))
                                        .and_then(|c| c.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                    let finish = v
                                        .get("choices")
                                        .and_then(|c| c.as_array())
                                        .and_then(|a| a.first())
                                        .and_then(|c| c.get("finish_reason"))
                                        .and_then(|f| f.as_str())
                                        .map(str::to_string);
                                    let model =
                                        v.get("model").and_then(|m| m.as_str()).map(str::to_string);
                                    // M5: fallback de modelo e proibido tambem no
                                    // streaming (alias movel com til e a unica
                                    // excecao, e fica registrada).
                                    if let Some(m) = &model {
                                        if m != &requested && !requested.starts_with('~') {
                                            finished = true;
                                            return Some((
                                                Err(OpenRouterError::FallbackForbidden {
                                                    requested: requested.clone(),
                                                    resolved: m.clone(),
                                                }),
                                                (
                                                    stream, buffer, finished, last_id, last_usage,
                                                    pending,
                                                ),
                                            ));
                                        }
                                    }
                                    // M8: generation id e usage por chunk (quando o
                                    // provedor reporta — nunca inventados).
                                    let id =
                                        v.get("id").and_then(|x| x.as_str()).map(str::to_string);
                                    let usage = usage_from_json(&v);
                                    if let Some(u) = usage {
                                        if let Some(c) = u.cost_microusd {
                                            cost_writer.store(c, Ordering::SeqCst);
                                            saw_writer.store(true, Ordering::SeqCst);
                                        }
                                        last_usage = Some(u);
                                    }
                                    if id.is_some() {
                                        last_id = id.clone();
                                    }
                                    if finish.is_some() {
                                        // Retém o chunk final e continua lendo:
                                        // o `usage` pode chegar depois dele.
                                        pending = Some(StreamChunk {
                                            delta,
                                            model,
                                            finish_reason: finish,
                                            is_final: true,
                                            id,
                                            usage,
                                        });
                                        continue;
                                    }
                                    if pending.is_some() {
                                        // Chunk posterior ao final (ex.: usage
                                        // avulso): não é emitido.
                                        continue;
                                    }
                                    return Some((
                                        Ok(StreamChunk {
                                            delta,
                                            model,
                                            finish_reason: finish,
                                            is_final: false,
                                            id,
                                            usage,
                                        }),
                                        (stream, buffer, finished, last_id, last_usage, pending),
                                    ));
                                }
                                Err(e) => {
                                    finished = true;
                                    return Some((
                                        Err(OpenRouterError::MalformedJson(e.to_string())),
                                        (stream, buffer, finished, last_id, last_usage, pending),
                                    ));
                                }
                            }
                        }
                        match stream.next().await {
                            Some(Ok(bytes)) => {
                                buffer.extend_from_slice(&bytes);
                            }
                            Some(Err(e)) => {
                                // Chunk final já retido: tolera fim abrupto
                                // (comportamento anterior a 2026-12-09).
                                if let Some(mut held) = pending.take() {
                                    held.usage = last_usage.or(held.usage);
                                    finished = true;
                                    return Some((
                                        Ok(held),
                                        (stream, buffer, finished, last_id, last_usage, pending),
                                    ));
                                }
                                finished = true;
                                // M6: o erro ja vem tipado do adaptador de
                                // tempo (timeout) ou e um corte de stream.
                                return Some((
                                    Err(e),
                                    (stream, buffer, finished, last_id, last_usage, pending),
                                ));
                            }
                            None => {
                                if let Some(mut held) = pending.take() {
                                    held.usage = last_usage.or(held.usage);
                                    finished = true;
                                    return Some((
                                        Ok(held),
                                        (stream, buffer, finished, last_id, last_usage, pending),
                                    ));
                                }
                                // fim do corpo sem [DONE]: corte de stream
                                return Some((
                                    Err(OpenRouterError::StreamCut("fim sem [DONE]".into())),
                                    (stream, buffer, true, last_id, last_usage, pending),
                                ));
                            }
                        }
                    }
                }
            },
        );
        Self {
            inner: Box::pin(inner),
            _permit: Some(permit),
            budget,
            reserved_micro,
            observed_cost,
            saw_cost,
        }
    }
}

impl Stream for ChatStream {
    type Item = Result<StreamChunk>;

    fn poll_next(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.inner.as_mut().poll_next(cx)
    }
}

/// Usage reportado em um payload JSON (custo ausente = desconhecido, nunca
/// zero).
fn usage_from_json(v: &Value) -> Option<Usage> {
    let u = v.get("usage")?;
    if !u.is_object() {
        return None;
    }
    Some(Usage {
        prompt_tokens: u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0),
        completion_tokens: u
            .get("completion_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        total_tokens: u.get("total_tokens").and_then(Value::as_u64).unwrap_or(0),
        cost_microusd: u
            .get("cost")
            .and_then(Value::as_f64)
            .map(|c| (c * 1_000_000.0).round() as u64),
        cached_tokens: u.get("cached_tokens").and_then(Value::as_u64),
    })
}

/// Trunca/redige mensagens de erro (nunca ecoa o header Authorization).
pub fn redact(s: &str) -> String {
    s.chars().take(256).collect()
}

/// Le uma chave de um arquivo .env (KEY=valor; # comentario; valor vazio = None).
pub fn read_key_from_dotenv(path: &std::path::Path, key_name: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k.trim() != key_name {
            continue;
        }
        let value = v.trim().trim_matches('"').trim_matches('\'');
        if value.is_empty() {
            return None;
        }
        return Some(value.to_string());
    }
    None
}

/// Converte um item de `message.tool_calls` no tipo do cliente.
///
/// Tolerante a campos ausentes (id/tipo vazios viram string vazia/`function`)
/// e a argumentos já desserializados (objeto vira string JSON), para não
/// transformar uma variação de provedor em erro de contrato.
fn parse_tool_call(v: &Value) -> Option<ToolCall> {
    let function = v.get("function")?;
    let name = function.get("name").and_then(|n| n.as_str())?.to_string();
    let arguments = match function.get("arguments") {
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => String::new(),
    };
    Some(ToolCall {
        id: v
            .get("id")
            .and_then(|i| i.as_str())
            .unwrap_or("")
            .to_string(),
        kind: v
            .get("type")
            .and_then(|t| t.as_str())
            .unwrap_or("function")
            .to_string(),
        function: ToolCallFunction { name, arguments },
    })
}

/// Parse da resposta de chat (nao-streaming), ESTRITO: resposta truncada
/// (`finish_reason=length`) e erro tipado.
pub fn parse_chat_response(text: &str, req_body: &Value) -> Result<ChatResponse> {
    let r = parse_chat_response_lenient(text, req_body)?;
    if r.finish_reason.as_deref() == Some("length") {
        return Err(OpenRouterError::LengthCut);
    }
    Ok(r)
}

/// Parse TOLERANTE: `finish_reason=length` nao e erro (conteudo parcial e
/// tool_calls seguem para o laco de turnos — paridade com os bracos Python).
/// Recusa, JSON malformado e conteudo nulo sem tool call/raciocinio seguem
/// sendo erro.
pub fn parse_chat_response_lenient(text: &str, req_body: &Value) -> Result<ChatResponse> {
    let v: Value =
        serde_json::from_str(text).map_err(|e| OpenRouterError::MalformedJson(e.to_string()))?;
    let id = v
        .get("id")
        .and_then(|i| i.as_str())
        .unwrap_or("")
        .to_string();
    let model = v
        .get("model")
        .and_then(|m| m.as_str())
        .unwrap_or("")
        .to_string();
    let choice = v
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .ok_or_else(|| OpenRouterError::MalformedJson("sem choices[0]".into()))?;
    let finish_reason = choice
        .get("finish_reason")
        .and_then(|f| f.as_str())
        .map(str::to_string);
    if finish_reason.as_deref() == Some("content_filter") {
        return Err(OpenRouterError::Refusal);
    }
    // M6: semântica comum de content nulo/ausente, igual à dos baselines:
    // - tool call presente  -> resposta VÁLIDA sem texto;
    // - raciocínio presente -> resposta VÁLIDA sem texto final;
    // - finish_reason=length -> incompleta (LengthCut, abaixo);
    // - nulo/vazio sem nada disso -> erro TIPADO de conteúdo nulo.
    let message = choice.get("message");
    let content = message
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .to_string();
    let has_tool_calls = message
        .and_then(|m| m.get("tool_calls"))
        .and_then(|t| t.as_array())
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    let has_reasoning = message
        .and_then(|m| m.get("reasoning"))
        .map(|r| !r.is_null())
        .unwrap_or(false);
    if content.is_empty() && !has_tool_calls && !has_reasoning {
        return Err(OpenRouterError::NullContent);
    }
    let usage_v = v.get("usage");
    let usage = Usage {
        prompt_tokens: usage_v
            .and_then(|u| u.get("prompt_tokens"))
            .and_then(|t| t.as_u64())
            .unwrap_or(0),
        completion_tokens: usage_v
            .and_then(|u| u.get("completion_tokens"))
            .and_then(|t| t.as_u64())
            .unwrap_or(0),
        total_tokens: usage_v
            .and_then(|u| u.get("total_tokens"))
            .and_then(|t| t.as_u64())
            .unwrap_or(0),
        // custo AUSENTE = desconhecido (None), nunca zero
        cost_microusd: usage_v
            .and_then(|u| u.get("cost"))
            .and_then(|c| c.as_f64())
            .map(|usd| (usd * 1_000_000.0).ceil() as u64),
        cached_tokens: usage_v
            .and_then(|u| u.get("prompt_tokens_details"))
            .and_then(|d| d.get("cached_tokens"))
            .and_then(|t| t.as_u64()),
    };
    let provider = v
        .get("provider")
        .and_then(|p| p.as_str())
        .map(str::to_string);
    let _ = req_body;
    let tool_calls = message
        .and_then(|m| m.get("tool_calls"))
        .and_then(|t| t.as_array())
        .map(|calls| calls.iter().filter_map(parse_tool_call).collect())
        .unwrap_or_default();
    Ok(ChatResponse {
        id,
        model,
        content,
        finish_reason,
        usage,
        provider,
        tool_calls,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(model: &str) -> Value {
        json!({"model": model, "messages": []})
    }

    /// Function calling: a resposta traz `tool_calls` estruturados (id, tipo,
    /// nome e argumentos JSON como string do protocolo) e continua válida sem
    /// texto.
    #[test]
    fn parses_tool_calls_from_the_response() {
        let text = json!({
            "id": "gen-t", "model": "m",
            "choices": [{"message": {"content": null, "tool_calls": [
                {"id": "call_1", "type": "function",
                 "function": {"name": "filesystem.read_file",
                              "arguments": "{\"path\":\"a.txt\"}"}}
            ]}, "finish_reason": "tool_calls"}]
        })
        .to_string();
        let r = parse_chat_response(&text, &body("m")).expect("tool call valido");
        assert!(r.content.is_empty());
        assert_eq!(r.tool_calls.len(), 1);
        assert_eq!(r.tool_calls[0].id, "call_1");
        assert_eq!(r.tool_calls[0].kind, "function");
        assert_eq!(r.tool_calls[0].function.name, "filesystem.read_file");
        assert_eq!(r.tool_calls[0].function.arguments, "{\"path\":\"a.txt\"}");
    }

    /// Resposta sem `tool_calls` continua com lista vazia (o caminho atual
    /// não muda de comportamento).
    #[test]
    fn response_without_tool_calls_has_an_empty_list() {
        let text = json!({
            "id": "g", "model": "m",
            "choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}]
        })
        .to_string();
        let r = parse_chat_response(&text, &body("m")).unwrap();
        assert!(r.tool_calls.is_empty());
    }

    /// O pedido serializa `tools` e as mensagens de tool call/resultado no
    /// formato do protocolo (assistant.tool_calls + tool.tool_call_id) e omite
    /// os campos quando eles não existem.
    #[test]
    fn serializes_tools_and_tool_messages_in_the_request() {
        let req = ChatRequest {
            model: "m".into(),
            messages: vec![
                ChatMessage {
                    role: "user".into(),
                    content: "leia".into(),
                    ..Default::default()
                },
                ChatMessage {
                    role: "assistant".into(),
                    content: String::new(),
                    tool_calls: Some(vec![ToolCall {
                        id: "call_1".into(),
                        kind: "function".into(),
                        function: ToolCallFunction {
                            name: "filesystem.read_file".into(),
                            arguments: "{\"path\":\"a.txt\"}".into(),
                        },
                    }]),
                    ..Default::default()
                },
                ChatMessage {
                    role: "tool".into(),
                    content: "conteudo do arquivo".into(),
                    tool_call_id: Some("call_1".into()),
                    ..Default::default()
                },
            ],
            tools: Some(vec![ToolDefinition {
                kind: "function".into(),
                function: FunctionDefinition {
                    name: "filesystem.read_file".into(),
                    description: "le um arquivo".into(),
                    parameters: json!({
                        "type": "object",
                        "properties": {"path": {"type": "string"}},
                        "required": ["path"]
                    }),
                },
            }]),
            ..Default::default()
        };
        let v = serde_json::to_value(&req).unwrap();
        assert_eq!(v["tools"][0]["type"], "function");
        assert_eq!(v["tools"][0]["function"]["name"], "filesystem.read_file");
        assert_eq!(v["messages"][1]["tool_calls"][0]["id"], "call_1");
        assert_eq!(
            v["messages"][1]["tool_calls"][0]["function"]["arguments"],
            "{\"path\":\"a.txt\"}"
        );
        assert_eq!(v["messages"][2]["tool_call_id"], "call_1");
        assert!(v["messages"][0].get("tool_calls").is_none());
        assert!(v["messages"][0].get("tool_call_id").is_none());
    }

    /// Pedido sem tools não emite a chave `tools` (paridade de wire com o
    /// caminho atual).
    #[test]
    fn request_without_tools_omits_the_field() {
        let req = ChatRequest {
            model: "m".into(),
            messages: vec![],
            ..Default::default()
        };
        let v = serde_json::to_value(&req).unwrap();
        assert!(v.get("tools").is_none());
    }

    /// Caminho TOLERANTE (turnos com tools): resposta truncada
    /// (`finish_reason=length`) nao vira erro — conteudo parcial e
    /// tool_calls seguem para o laco. O caminho estrito continua rejeitando.
    #[test]
    fn lenient_parse_keeps_a_truncated_response() {
        let text = json!({
            "id": "g", "model": "m",
            "choices": [{"message": {"content": "parcial"}, "finish_reason": "length"}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 2, "total_tokens": 3}
        })
        .to_string();
        let r = parse_chat_response_lenient(&text, &body("m")).expect("truncada e valida");
        assert_eq!(r.content, "parcial");
        assert_eq!(r.finish_reason.as_deref(), Some("length"));
        assert_eq!(
            parse_chat_response(&text, &body("m")).unwrap_err(),
            OpenRouterError::LengthCut
        );
    }

    /// O tolerante NAO afrouxa o resto: recusa e conteudo nulo sem tool call
    /// continuam sendo erro.
    #[test]
    fn lenient_parse_still_rejects_refusal_and_null_content() {
        let refusal = json!({
            "id": "g", "model": "m",
            "choices": [{"message": {"content": "x"}, "finish_reason": "content_filter"}]
        })
        .to_string();
        assert_eq!(
            parse_chat_response_lenient(&refusal, &body("m")).unwrap_err(),
            OpenRouterError::Refusal
        );
        let null = json!({
            "id": "g", "model": "m",
            "choices": [{"message": {"content": null}, "finish_reason": "stop"}]
        })
        .to_string();
        assert_eq!(
            parse_chat_response_lenient(&null, &body("m"))
                .unwrap_err()
                .code(),
            "RC_NULL_CONTENT"
        );
    }

    #[test]
    fn parses_usage_and_cost() {
        let text = json!({
            "id": "gen-1",
            "model": "z-ai/glm-5.3",
            "choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15,
                      "cost": 0.000123, "prompt_tokens_details": {"cached_tokens": 2}}
        })
        .to_string();
        let r = parse_chat_response(&text, &body("z-ai/glm-5.3")).unwrap();
        assert_eq!(r.id, "gen-1");
        assert_eq!(r.content, "ok");
        assert_eq!(r.usage.total_tokens, 15);
        // custo arredondado PARA CIMA (conservador para o orcamento):
        // 0.000123 USD -> 123.00000000000001 -> ceil = 124 micro-USD
        assert_eq!(r.usage.cost_microusd, Some(124));
        assert_eq!(r.usage.cached_tokens, Some(2));
    }

    #[test]
    fn absent_cost_is_unknown_not_zero() {
        let text = json!({
            "id": "gen-2", "model": "z-ai/glm-5.3",
            "choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
        })
        .to_string();
        let r = parse_chat_response(&text, &body("z-ai/glm-5.3")).unwrap();
        assert_eq!(r.usage.cost_microusd, None);
    }

    #[test]
    fn refusal_and_length_are_distinct() {
        let refusal = json!({
            "id": "g", "model": "m",
            "choices": [{"message": {"content": "x"}, "finish_reason": "content_filter"}]
        })
        .to_string();
        assert_eq!(
            parse_chat_response(&refusal, &body("m")).unwrap_err(),
            OpenRouterError::Refusal
        );
        let cut = json!({
            "id": "g", "model": "m",
            "choices": [{"message": {"content": "x"}, "finish_reason": "length"}]
        })
        .to_string();
        assert_eq!(
            parse_chat_response(&cut, &body("m")).unwrap_err(),
            OpenRouterError::LengthCut
        );
    }

    #[test]
    fn malformed_and_empty_are_typed() {
        assert!(matches!(
            parse_chat_response("nao é json", &body("m")).unwrap_err(),
            OpenRouterError::MalformedJson(_)
        ));
        let empty = json!({"id":"g","model":"m","choices":[{"message":{"content":""},"finish_reason":"stop"}]}).to_string();
        // M6: vazio sem tool call/raciocinio e erro tipado de conteudo nulo
        assert_eq!(
            parse_chat_response(&empty, &body("m")).unwrap_err().code(),
            "RC_NULL_CONTENT"
        );
    }

    /// M6: semântica comum de content nulo, igual à dos baselines.
    #[test]
    fn null_content_semantics_match_the_baselines() {
        let tool = json!({"id":"g","model":"m","choices":[{"message":{"content":null,"tool_calls":[{"id":"1"}]},"finish_reason":"tool_calls"}]}).to_string();
        let r = parse_chat_response(&tool, &body("m")).expect("tool call valido");
        assert!(r.content.is_empty());

        let reasoning = json!({"id":"g","model":"m","choices":[{"message":{"content":null,"reasoning":"pensei"},"finish_reason":"stop"}]}).to_string();
        let r = parse_chat_response(&reasoning, &body("m")).expect("raciocinio valido");
        assert!(r.content.is_empty());

        let null = json!({"id":"g","model":"m","choices":[{"message":{"content":null},"finish_reason":"stop"}]}).to_string();
        assert_eq!(
            parse_chat_response(&null, &body("m")).unwrap_err().code(),
            "RC_NULL_CONTENT"
        );
    }

    #[test]
    fn budget_reservation_is_atomic_and_bounded() {
        let b = Budget::new(100);
        b.try_reserve(60).unwrap();
        // 60 reservado + 60 pedido > 100
        assert_eq!(
            b.try_reserve(60).unwrap_err(),
            OpenRouterError::BudgetExceeded
        );
        b.try_reserve(40).unwrap();
        assert_eq!(b.reserved_micro(), 100);
        // fecha com custo real menor: devolve a diferenca
        b.settle(60, Some(10));
        assert_eq!(b.spent_micro(), 10);
        assert_eq!(b.reserved_micro(), 40);
    }

    #[test]
    fn uncertain_consumption_charges_the_reservation() {
        let b = Budget::new(1_000);
        b.try_reserve(100).unwrap();
        b.settle(100, None);
        assert_eq!(b.spent_micro(), 100);
    }

    #[test]
    fn error_classification() {
        assert!(OpenRouterError::Timeout(1).uncertain_charge());
        assert!(OpenRouterError::Provider {
            status: 500,
            body: String::new()
        }
        .uncertain_charge());
        assert!(OpenRouterError::StreamCut("x".into()).uncertain_charge());
        assert!(!OpenRouterError::RateLimit { retry_after: None }.uncertain_charge());
        assert!(!OpenRouterError::Auth(401).uncertain_charge());
        assert!(OpenRouterError::RateLimit { retry_after: None }.retryable());
        assert!(!OpenRouterError::PaymentRequired.retryable());
        assert_eq!(
            OpenRouterError::PaymentRequired.code(),
            "RC_PAYMENT_REQUIRED"
        );
    }

    #[test]
    fn base_url_requires_https_except_loopback() {
        assert!(OpenRouterClient::validate_base_url("https://openrouter.ai/api/v1").is_ok());
        assert!(OpenRouterClient::validate_base_url("http://127.0.0.1:9").is_ok());
        assert!(OpenRouterClient::validate_base_url("http://evil.example").is_err());
    }

    #[test]
    fn dotenv_reader_accepts_spaces_and_quotes() {
        let dir = std::env::temp_dir().join(format!("or-dotenv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(".env");
        std::fs::write(
            &path,
            "# c\nOUTRA=1\nOPENROUTER_API_KEY = \"sk-or-teste\"\n",
        )
        .unwrap();
        assert_eq!(
            read_key_from_dotenv(&path, "OPENROUTER_API_KEY").as_deref(),
            Some("sk-or-teste")
        );
        assert!(read_key_from_dotenv(&path, "AUSENTE").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_calls_are_disabled_by_default() {
        let cfg = OpenRouterConfig::default();
        assert!(!cfg.live_requests_enabled);
    }

    /// M6: os quatro limites de tempo sao distintos e classificaveis.
    #[test]
    fn timeout_kinds_are_distinct_and_typed() {
        assert_eq!(
            OpenRouterError::ConnectTimeout(1).code(),
            "RC_TIMEOUT_CONNECT"
        );
        assert_eq!(
            OpenRouterError::FirstTokenTimeout(1).code(),
            "RC_TIMEOUT_FIRST_TOKEN"
        );
        assert_eq!(OpenRouterError::IdleTimeout(1).code(), "RC_TIMEOUT_IDLE");
        assert_eq!(OpenRouterError::TotalTimeout(1).code(), "RC_TIMEOUT_TOTAL");
        // Sem conexao estabelecida nada foi enviado: custo zero, nao incerto.
        assert!(!OpenRouterError::ConnectTimeout(1).uncertain_charge());
        // Depois do envio, o consumo e incerto (cobra a reserva integral).
        assert!(OpenRouterError::FirstTokenTimeout(1).uncertain_charge());
        assert!(OpenRouterError::IdleTimeout(1).uncertain_charge());
        assert!(OpenRouterError::TotalTimeout(1).uncertain_charge());
        assert!(OpenRouterError::ConnectTimeout(1).retryable());
        assert!(OpenRouterError::FirstTokenTimeout(1).retryable());
        assert!(OpenRouterError::IdleTimeout(1).retryable());
        assert!(OpenRouterError::TotalTimeout(1).retryable());
    }

    /// M6: os defaults sao distintos (conexao < primeiro token <= total).
    #[test]
    fn default_timeouts_are_distinct() {
        let cfg = OpenRouterConfig::default();
        assert_eq!(cfg.timeout, Duration::from_millis(180_000));
        assert!(cfg.connect_timeout < cfg.first_token_timeout);
        assert!(cfg.first_token_timeout <= cfg.timeout);
        assert!(cfg.idle_timeout <= cfg.timeout);
        assert!(cfg.connect_timeout > Duration::from_millis(0));
    }

    #[test]
    fn with_timeout_scales_and_clamps_subtimeouts() {
        let big = OpenRouterConfig::default().with_timeout(Duration::from_millis(180_000));
        assert_eq!(big.timeout, Duration::from_millis(180_000));
        assert_eq!(big.first_token_timeout, Duration::from_millis(90_000));
        assert_eq!(big.idle_timeout, Duration::from_millis(90_000));
        assert_eq!(big.connect_timeout, Duration::from_millis(10_000));

        let small = OpenRouterConfig::default().with_timeout(Duration::from_millis(5_000));
        assert_eq!(small.timeout, Duration::from_millis(5_000));
        assert_eq!(small.first_token_timeout, Duration::from_millis(5_000));
        assert_eq!(small.idle_timeout, Duration::from_millis(5_000));
        assert_eq!(small.connect_timeout, Duration::from_millis(5_000));
    }
}
