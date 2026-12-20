//! # Agent — Execution Plane (Rust, DDS-First)
//!
//! Assume tasks `PENDING` via DDS (claim com confirmação de ownership),
//! executa inferência cloud via `llm-gateway` (`--engine dds-gateway`) ou
//! OpenRouter direto (`--engine cloud`), aciona ferramentas MCP via
//! `ToolCall.Request` e publica chunks em `TaskOutput`.
//!
//! ## Uso
//! ```bash
//! CYCLONEDDS_STATIC=1 cargo run -p agent --features dds -- \
//!     --agent-id agent-rust-01 --engine dds-gateway --slots 8 --dds-domain 0
//! # engine mock (sem provedor externo):
//! CYCLONEDDS_STATIC=1 cargo run -p agent --features dds -- --engine mock
//! ```

use agent::claim::Specialization;
use agent::engine::ProviderConstraint;
#[cfg(not(feature = "dds"))]
use agent::Agent;
use agent::AgentConfig;
use anyhow::Result;
use clap::Parser;
#[cfg(feature = "dds")]
use std::sync::Arc;

#[derive(Parser, Debug)]
#[command(name = "agent", about = "DDS-LLM Agent (Rust)")]
struct Args {
    /// Agent ID
    #[arg(long, default_value = "agent-rust-01")]
    agent_id: String,

    /// DDS Domain ID
    #[arg(long, default_value_t = 0)]
    dds_domain: u32,

    /// Enable DDS Security (requires --dds-security-dir)
    #[arg(long)]
    dds_secure: bool,

    /// Directory containing DDS Security certificates and policy files
    #[arg(long)]
    dds_security_dir: Option<String>,

    /// Number of concurrent slots
    #[arg(long, default_value_t = 8)]
    slots: u32,

    /// Model name (default cloud-only; resolvido pelo catálogo no modo DAG)
    #[arg(long, default_value = "z-ai/glm-5.3")]
    model: String,

    /// Specialization (text, vision, embedding, transcription)
    #[arg(long, default_value = "text")]
    specialization: String,

    /// Engine: dds-gateway (DDS-first via llm-gateway cloud), cloud (OpenRouter
    /// direto), http (backend deterministico offline, exige --allow-local-inference),
    /// dds (legado), ou mock (teste).
    #[arg(long, default_value = "cloud")]
    engine: String,
    /// Libera os engines de inferencia local arquivados (dds | http).
    #[arg(long, default_value_t = false)]
    allow_local_inference: bool,
    /// Autoriza chamadas pagas ao OpenRouter (gasto nunca automatico).
    #[arg(long, default_value_t = false)]
    allow_paid_api: bool,
    /// Teto de gasto do agente em micro-USD (0 = zero, nao ilimitado).
    #[arg(long, default_value_t = 1_000_000)]
    cloud_budget_microusd: u64,
    /// Arquivo .env (nunca versionado) com OPENROUTER_API_KEY.
    #[arg(long, default_value = ".env")]
    env_file: String,
    /// Base URL do OpenRouter. Default: o egress único de produção; loopback
    /// é aceito pelo cliente (usado em smoke/harness com provedor mockado).
    #[arg(long, default_value = "https://openrouter.ai/api/v1")]
    openrouter_base_url: String,
    /// Revisao do catalogo de capacidades anunciada pelo agente.
    #[arg(long, default_value_t = 2)]
    catalog_revision: u32,

    /// Tentativas extras em 429/5xx (paridade com `--max-retries` do driver
    /// dos baselines; default do cliente = 2).
    #[arg(long)]
    max_retries: Option<u32>,

    /// Timeout HTTP/turno por chamada ao modelo cloud em ms (paridade com
    /// `--timeout-s 180.0` do driver dos baselines e `llm-gateway --timeout-ms`).
    #[arg(long, default_value_t = 180_000)]
    cloud_timeout_ms: u64,

    /// Anexa a telemetria de cada inferência cloud a um JSONL (uma linha por
    /// inferência; allowlist de campos, sem chave/prompt/conteúdo). Usado pelo
    /// coletor do driver: o journal do engine não carrega tokens nem custo.
    #[arg(long)]
    telemetry_jsonl: Option<String>,

    /// Arquivo JSON com as ferramentas oferecidas ao modelo (function
    /// calling). Sem ele, o agente usa só o streaming histórico.
    #[arg(long)]
    tools_file: Option<String>,
    /// Teto de turnos (chamadas ao modelo) por task no laço de ferramentas.
    #[arg(long, default_value_t = 6)]
    tool_max_turns: u32,
    /// Teto de tempo de uma chamada de ferramenta (publicar → resultado).
    #[arg(long, default_value_t = 60_000)]
    tool_call_timeout_ms: u64,
    /// Concorrência máxima de chamadas de ferramenta emitidas no mesmo turno
    /// (default = 1 para paridade estrita com ToolLoopPort; >1 paraleliza
    /// lotes preservando a ordem exata das mensagens `role=tool`).
    #[arg(long, default_value_t = 1)]
    tool_concurrency: usize,
    /// JSONL com uma linha por chamada de ferramenta (allowlist: sem
    /// argumentos e sem resultado).
    #[arg(long)]
    tool_telemetry_jsonl: Option<String>,

    /// URL HTTP do backend determinístico offline (det-responder; alias legado: --llama-url)
    #[arg(
        long,
        alias = "deterministic-url",
        default_value = "http://localhost:8082"
    )]
    llama_url: String,

    /// Restrição de claim: só aceita tasks cujo `target_agent` comece com este
    /// prefixo (vazio = aceita qualquer target; EXP4 injeção forçada).
    #[arg(long, default_value = "")]
    target_agent_prefix: String,

    /// Restrição de provedor publicada em `LLM.InferenceRequest`.
    /// Sem valor explícito, deriva do `--engine`: `cloud` → `cloud-only`,
    /// demais → `local-only` (A2 do M0: o default fixo `local-only` mentia
    /// no wire quando o agente fazia egress externo).
    #[arg(long, value_enum)]
    provider_constraint: Option<ProviderConstraint>,

    /// T-900-M3-02: liga o modo adaptativo (barreira Plan/State/Task para
    /// tasks `laya1-`; tasks legadas seguem as regras clássicas intocadas).
    #[arg(long, default_value_t = false)]
    adaptive: bool,

    /// Capacidades anunciadas em `Agent.Capabilities` (catálogo rev 1;
    /// obrigatórias com --adaptive).
    #[arg(long, default_value = "")]
    adaptive_capabilities: String,

    /// Domínio DDS dedicado do plano adaptativo (isolamento D-ISOLATION).
    #[arg(long, default_value_t = 0)]
    adaptive_domain: u32,

    /// O-4: período de publicação do heartbeat (AgentState em AgentRegistry).
    /// Default 5 s (comportamento histórico). O reaper do orchestrator usa
    /// --agents-stale-after-ms; piso prático = lease DDSI de ownership.
    #[arg(long, default_value_t = 5_000)]
    heartbeat_ms: u64,

    /// Ledger financeiro da campanha (SQLite). Quando presente, a reserva no
    /// ledger é AUTORITATIVA e fail-closed: sem autorização, sem preço ou com
    /// incidente aberto, a chamada não acontece.
    #[arg(long)]
    ledger: Option<String>,
    /// Identificador da campanha no ledger.
    #[arg(long, default_value = "default")]
    campaign_id: String,
    /// Perfil financeiro no ledger (development | smoke | pilot | confirmatory).
    #[arg(long, default_value = "development")]
    ledger_profile: String,

    /// M3: liga a coalescência de deltas do streaming (default OFF — um chunk
    /// por delta, comportamento histórico).
    #[arg(long, default_value_t = false)]
    coalesce_outputs: bool,
    /// Tamanho-alvo de um chunk publicado (bytes).
    #[arg(long, default_value_t = 4_096)]
    coalesce_target_bytes: usize,
    /// Teto de um chunk publicado (bytes).
    #[arg(long, default_value_t = 16_384)]
    coalesce_max_bytes: usize,
    /// Janela máxima sem flush (ms).
    #[arg(long, default_value_t = 25)]
    coalesce_flush_ms: u64,

    /// P2 (review de 2026-12-18): ao receber Ctrl-C (ou SIGTERM, no Unix),
    /// quanto esperar as tasks em curso antes de sair (s). No fim do prazo
    /// elas são abortadas e ficam para o reaper do orchestrator; um segundo
    /// sinal encerra na hora.
    #[arg(long, default_value_t = 15)]
    shutdown_grace_secs: u64,
}

/// Restrição de provedor EFETIVA: o default acompanha o engine e a
/// combinação contraditória falha na largada (fail-closed).
fn effective_provider_constraint(
    explicit: Option<ProviderConstraint>,
    engine: &str,
) -> Result<ProviderConstraint> {
    match (explicit, engine) {
        (Some(ProviderConstraint::LocalOnly), "cloud" | "dds-gateway") => anyhow::bail!(
            "--engine {engine} com --provider-constraint local-only e contraditorio: \
             o agente publicaria LOCAL_ONLY no caminho cloud-native"
        ),
        (Some(c), _) => Ok(c),
        (None, "cloud" | "dds-gateway") => Ok(ProviderConstraint::CloudOnly),
        (None, _) => Ok(ProviderConstraint::LocalOnly),
    }
}

fn parse_specialization(s: &str) -> Specialization {
    match s.to_lowercase().as_str() {
        "text" => Specialization::Text,
        "vision" => Specialization::Vision,
        "embedding" => Specialization::Embedding,
        "transcription" => Specialization::Transcription,
        _ => Specialization::Text,
    }
}

/// P2 (review de 2026-12-18): o agente encerra de forma limpa. O laço de
/// claims nunca retornava e não havia handler de sinal: o processo morria no
/// primeiro Ctrl-C com as tasks em curso no meio. Agora o 1º sinal (Ctrl-C
/// ou, no Unix, SIGTERM) para os claims e drena com a carência de
/// `--shutdown-grace-secs`; o 2º encerra na hora (exit 130) — com o handler
/// instalado, um Ctrl-C adicional não faria nada.
#[cfg(feature = "dds")]
async fn run_until_shutdown<E: agent::engine::Engine + 'static>(
    runtime: Arc<agent::dds::AgentDds>,
    engine: Arc<E>,
) -> Result<()> {
    let shutdown = shutdown_watcher();
    let report = runtime
        .run_until(engine, async move {
            let _ = shutdown.await;
        })
        .await?;
    if report.aborted > 0 {
        tracing::warn!(
            aborted = report.aborted,
            "tentativas abortadas no fim da carência; ficam ASSIGNED/RUNNING para o reaper do orchestrator"
        );
    }
    Ok(())
}

/// 1º sinal resolve o receiver (o laço para de reivindicar e drena); 2º
/// encerra o processo na hora.
#[cfg(feature = "dds")]
fn shutdown_watcher() -> tokio::sync::oneshot::Receiver<()> {
    let (first_tx, first_rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        shutdown_signal().await;
        // O laço já tinha terminado sozinho (erro de boot, producers mortos):
        // não há mais ninguém esperando o sinal.
        if first_tx.send(()).is_err() {
            return;
        }
        shutdown_signal().await;
        tracing::warn!(
            "segundo sinal de desligamento — encerrando agora; tasks em curso ficam para o reaper do orchestrator"
        );
        std::process::exit(130);
    });
    first_rx
}

/// Resolve no primeiro sinal de desligamento: Ctrl-C em qualquer SO; SIGTERM
/// onde existe. Handler que não instala é logado e vira espera eterna (nunca
/// um desligamento por engano).
#[cfg(feature = "dds")]
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %e, "handler de Ctrl-C falhou; só SIGTERM encerra o agente");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{signal, SignalKind};
        match signal(SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(e) => {
                tracing::error!(error = %e, "handler de SIGTERM falhou; só Ctrl-C encerra o agente");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => tracing::info!("Ctrl-C recebido: parando de reivindicar tasks"),
        () = terminate => tracing::info!("SIGTERM recebido: parando de reivindicar tasks"),
    }
}

#[cfg(feature = "security")]
fn security_config_from_dir(dir: &std::path::Path) -> Result<dds_dataspace::SecurityConfig> {
    let p = |name: &str| dir.join(name).to_string_lossy().into_owned();
    Ok(dds_dataspace::SecurityConfig::new()
        .identity_ca(p("identity_ca_cert.pem"))
        .identity_certificate(p("participant_cert.pem"))
        .identity_private_key(p("participant_key.pem"))
        .governance(p("governance.xml"))
        .permissions(p("permissions.xml"))
        .permissions_ca(p("permissions_ca_cert.pem")))
}

#[cfg(feature = "dds")]
#[tokio::main]
async fn main() -> Result<()> {
    use agent::dds::AgentDds;
    use agent::engine::MockEngine;
    use agent::engine_dds::DdsEngine;

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let spec = parse_specialization(&args.specialization);
    let provider_constraint =
        effective_provider_constraint(args.provider_constraint, &args.engine)?;

    if args.dds_secure {
        #[cfg(not(feature = "security"))]
        anyhow::bail!("--dds-secure requires the security feature to be enabled at build time");
    } else {
        tracing::warn!(
            "DDS running in local-only mode without authentication or encryption; \
             do not expose this deployment to untrusted networks"
        );
    }

    let config = AgentConfig {
        agent_id: args.agent_id.clone(),
        hostname: hostname::get()
            .map(|h| h.to_string_lossy().to_string())
            .unwrap_or_else(|_| "unknown".to_string()),
        model: args.model,
        specialization: spec,
        slots: args.slots,
        dds_domain: args.dds_domain,
        target_agent_prefix: args.target_agent_prefix.clone(),
    };

    tracing::info!(
        agent_id = %config.agent_id,
        domain = config.dds_domain,
        slots = config.slots,
        model = %config.model,
        specialization = ?spec,
        engine = %args.engine,
        "agent iniciando (DDS)"
    );

    // M3: coalescência de deltas (opt-in).
    let coalescing = if args.coalesce_outputs {
        Some(agent::coalesce::CoalescingConfig {
            flush_first_delta: true,
            target_chunk_bytes: args.coalesce_target_bytes,
            max_chunk_bytes: args.coalesce_max_bytes,
            flush_interval: std::time::Duration::from_millis(args.coalesce_flush_ms),
        })
    } else {
        None
    };
    let with_coalescing = |rt: AgentDds| match coalescing {
        Some(cfg) => rt.with_coalescing(cfg),
        None => rt,
    };

    // P2 (review de 2026-12-18): UM construtor para o runtime, usado com ou
    // sem `--adaptive`. Antes o runtime base era construído sempre e, com
    // `--adaptive`, um SEGUNDO `AgentDds` (outro participant DDS) era criado
    // por cima — o base seguia vivo e ocioso até o fim do processo, porque o
    // rebinding só trocava o nome. De quebra o runtime adaptativo passa a
    // honrar `--dds-secure`: era criado com `AgentDds::new`, sem a
    // configuração de segurança.
    #[cfg(feature = "security")]
    let build_runtime = |cfg: AgentConfig| -> Result<AgentDds> {
        use std::path::PathBuf;
        let security = if args.dds_secure {
            let dir = args
                .dds_security_dir
                .as_deref()
                .map(PathBuf::from)
                .ok_or_else(|| {
                    anyhow::anyhow!("--dds-security-dir is required when --dds-secure is set")
                })?;
            Some(security_config_from_dir(&dir)?)
        } else {
            None
        };
        Ok(with_coalescing(AgentDds::new_with_security(cfg, security)?)
            .with_shutdown_grace(std::time::Duration::from_secs(args.shutdown_grace_secs)))
    };
    #[cfg(not(feature = "security"))]
    let build_runtime = |cfg: AgentConfig| -> Result<AgentDds> {
        Ok(with_coalescing(AgentDds::new(cfg)?)
            .with_shutdown_grace(std::time::Duration::from_secs(args.shutdown_grace_secs)))
    };

    // T-900-M3-02: modo adaptativo OPT-IN — barreira + feeders + auto-anúncio.
    // Com `--adaptive` o runtime leva a barreira; sem, é o runtime base. Só UM
    // é construído (ver `build_runtime`).
    let (runtime, _adaptive_background): (
        Arc<AgentDds>,
        Option<agent::adaptive::dds_feeder::AdaptiveBackground>,
    ) = if args.adaptive {
        use agent::adaptive::dds_feeder::{self, AbortOnDrop, AdaptiveBackground};
        use agent::adaptive::AdaptiveBarrier;

        let caps: Vec<String> = args
            .adaptive_capabilities
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        anyhow::ensure!(
            !caps.is_empty(),
            "--adaptive exige --adaptive-capabilities (rótulos do catálogo rev 1)"
        );
        let barrier = Arc::new(AdaptiveBarrier::new(&args.agent_id));
        let space = Arc::new(dds_feeder::mount(args.adaptive_domain)?);
        // Validação do anúncio na LARGADA (catálogo, rótulos) — não dentro da
        // task em background, onde o erro morria com o handle descartado.
        // Antes de qualquer feeder: rótulo inválido não sobe nada.
        let announcement = dds_feeder::SelfAnnouncement::new(
            Arc::clone(&space),
            &args.agent_id,
            &caps,
            args.catalog_revision,
        )?;
        let feeders = dds_feeder::spawn_feeders(Arc::clone(&space), Arc::clone(&barrier)).await;
        let announcer = AbortOnDrop::new(tokio::spawn(announcement.run()));
        let background = AdaptiveBackground::new(feeders, announcer);
        (
            Arc::new(build_runtime(config)?.with_adaptive(barrier)),
            Some(background),
        )
    } else {
        (Arc::new(build_runtime(config)?), None)
    };
    // `_adaptive_background` fica vivo até o fim do `main`: saindo por `?` ou
    // por retorno, o `Drop` cancela os três feeders e o anunciante.

    // P2 (review PR#10): o heartbeat corre NO runtime que processa (com
    // adaptive, o runtime original nunca via os slots/completions — o
    // registry reportava o agente permanentemente idle).
    let _heartbeat = runtime.spawn_heartbeat(std::time::Duration::from_millis(args.heartbeat_ms));

    // T-820-09: valor desconhecido de `--engine` era engolido pelo `else` e
    // caía no branch DDS silenciosamente (ex.: typo `--engine ddd` subia um
    // agente DDS achando que era outro engine). Agora é erro explícito no boot.
    match args.engine.as_str() {
        "mock" => {
            let engine = Arc::new(MockEngine::new("chunk", 5, 50));
            run_until_shutdown(runtime, engine).await?;
        }
        "cloud" => {
            use agent::engine_cloud::CloudEngine;
            use openrouter::{Budget, OpenRouterConfig};
            if !args.allow_paid_api {
                anyhow::bail!("engine cloud exige --allow-paid-api (gasto nunca automatico)");
            }
            if args.cloud_budget_microusd == 0 {
                anyhow::bail!("--cloud-budget-microusd 0 = orcamento zero, nao ilimitado");
            }
            let mut cfg = OpenRouterConfig {
                base_url: args.openrouter_base_url.clone(),
                live_requests_enabled: true,
                ..OpenRouterConfig::default()
            }
            .with_timeout(std::time::Duration::from_millis(args.cloud_timeout_ms));
            if let Some(r) = args.max_retries {
                cfg.max_retries = r;
            }
            // M1: o ledger é a autoridade financeira quando configurado.
            // Fail-closed: se o ledger não abrir, o agente NÃO sobe.
            // TESE_REQUIRE_LEDGER=1 torna o ledger OBRIGATÓRIO (campanha).
            if args.ledger.is_none() && std::env::var("TESE_REQUIRE_LEDGER").is_ok() {
                anyhow::bail!(
                    "TESE_REQUIRE_LEDGER=1: o engine cloud exige --ledger (nenhuma chamada \
                     paga pode contornar a autorizacao financeira)"
                );
            }
            let budget = match &args.ledger {
                Some(path) => {
                    use openrouter::LedgerConfig;
                    Budget::with_ledger(
                        args.cloud_budget_microusd,
                        LedgerConfig {
                            path: std::path::PathBuf::from(path),
                            campaign_id: args.campaign_id.clone(),
                            profile: args.ledger_profile.clone(),
                            process_id: format!("agent-{}-{}", args.agent_id, std::process::id()),
                            holder: args.agent_id.clone(),
                            framework: "dds".into(),
                        },
                    )
                    .map_err(|e| anyhow::anyhow!("ledger: {e}"))?
                }
                None => {
                    tracing::warn!(
                        "engine cloud SEM ledger: a protecao financeira fica limitada ao                          processo; campanhas devem usar --ledger"
                    );
                    Budget::new(args.cloud_budget_microusd)
                }
            };
            let mut engine =
                CloudEngine::from_env_or_dotenv(cfg, budget, std::path::Path::new(&args.env_file))?;
            if let Some(path) = &args.telemetry_jsonl {
                engine = engine.with_telemetry_jsonl(std::path::Path::new(path))?;
                tracing::info!(path = %path, "telemetria cloud em JSONL");
            }
            let engine = Arc::new(engine);

            // Function calling (opt-in): o laço de turnos publica
            // ToolCall.Request no barramento e devolve o resultado ao modelo.
            if let Some(path) = &args.tools_file {
                let json = std::fs::read_to_string(path)
                    .map_err(|e| anyhow::anyhow!("tools-file {path}: {e}"))?;
                let specs = agent::tool_loop::load_tool_specs(&json)
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                let map = agent::tool_loop::bus_name_map(&specs);
                let telemetry = match &args.tool_telemetry_jsonl {
                    Some(tpath) => Some(Arc::new(orch_common::TraceFile::append(tpath).map_err(
                        |e| anyhow::anyhow!("tool-telemetry {tpath}: {e}"),
                    )?)),
                    None => None,
                };
                let executor = agent::dds::DdsToolExecutor::new(
                    Arc::clone(runtime.dataspace()),
                    args.agent_id.clone(),
                    std::time::Duration::from_millis(args.tool_call_timeout_ms),
                    telemetry,
                );
                let executor = agent::tool_loop::MappingExecutor::new(executor, map);
                let n_tools = specs.len();
                runtime.set_tools(agent::dds::ToolRuntime {
                    model: Arc::new(agent::engine_cloud::CloudTurnModel {
                        engine: Arc::clone(&engine),
                    }),
                    executor: Arc::new(executor),
                    cfg: agent::tool_loop::ToolLoopConfig {
                        max_turns: args.tool_max_turns,
                        call_timeout_ms: args.tool_call_timeout_ms,
                        tool_concurrency: args.tool_concurrency.max(1),
                    },
                    specs,
                })?;
                tracing::info!(
                    tools = n_tools,
                    max_turns = args.tool_max_turns,
                    "loop de ferramentas ligado"
                );
            }

            run_until_shutdown(runtime, engine).await?;
        }
        "dds-gateway" => {
            use agent::engine_dds_cloud::{DdsCloudGatewayEngine, DdsCloudTurnModel};
            let turn_timeout = std::time::Duration::from_millis(
                args.tool_call_timeout_ms.max(args.cloud_timeout_ms),
            );
            #[cfg(feature = "security")]
            let mut gw_engine = if args.dds_secure {
                let dir = args
                    .dds_security_dir
                    .as_deref()
                    .map(std::path::Path::new)
                    .ok_or_else(|| {
                        anyhow::anyhow!("--dds-security-dir obrigatorio com --dds-secure")
                    })?;
                let sec = security_config_from_dir(dir)?;
                DdsCloudGatewayEngine::new_secure(
                    args.dds_domain,
                    &sec,
                    args.agent_id.clone(),
                    provider_constraint,
                    turn_timeout,
                )?
            } else {
                DdsCloudGatewayEngine::new(
                    args.dds_domain,
                    args.agent_id.clone(),
                    provider_constraint,
                    turn_timeout,
                )?
            };
            #[cfg(not(feature = "security"))]
            let mut gw_engine = DdsCloudGatewayEngine::new(
                args.dds_domain,
                args.agent_id.clone(),
                provider_constraint,
                turn_timeout,
            )?;

            if let Some(tpath) = &args.telemetry_jsonl {
                gw_engine = gw_engine
                    .with_telemetry_jsonl(std::path::Path::new(tpath))
                    .map_err(|e| anyhow::anyhow!("telemetry-jsonl {tpath}: {e}"))?;
            }
            let gw_engine = Arc::new(gw_engine);

            if let Some(tools_path) = &args.tools_file {
                let raw = std::fs::read_to_string(tools_path)
                    .map_err(|e| anyhow::anyhow!("tools-file {tools_path}: {e}"))?;
                let specs: Vec<agent::tool_loop::ToolSpec> = serde_json::from_str(&raw)
                    .map_err(|e| anyhow::anyhow!("tools-file {tools_path}: {e}"))?;
                let map = agent::tool_loop::bus_name_map(&specs);
                let telemetry = match &args.tool_telemetry_jsonl {
                    Some(tpath) => Some(Arc::new(orch_common::TraceFile::append(tpath).map_err(
                        |e| anyhow::anyhow!("tool-telemetry {tpath}: {e}"),
                    )?)),
                    None => None,
                };
                let executor = agent::dds::DdsToolExecutor::new(
                    Arc::clone(runtime.dataspace()),
                    args.agent_id.clone(),
                    std::time::Duration::from_millis(args.tool_call_timeout_ms),
                    telemetry,
                );
                let executor = agent::tool_loop::MappingExecutor::new(executor, map);
                let n_tools = specs.len();
                runtime.set_tools(agent::dds::ToolRuntime {
                    model: Arc::new(DdsCloudTurnModel {
                        engine: Arc::clone(&gw_engine),
                    }),
                    executor: Arc::new(executor),
                    cfg: agent::tool_loop::ToolLoopConfig {
                        max_turns: args.tool_max_turns,
                        call_timeout_ms: args.tool_call_timeout_ms,
                        tool_concurrency: args.tool_concurrency.max(1),
                    },
                    specs,
                })?;
                tracing::info!(
                    tools = n_tools,
                    max_turns = args.tool_max_turns,
                    "loop de ferramentas ligado (via DDS llm-gateway)"
                );
            }

            run_until_shutdown(runtime, gw_engine).await?;
        }
        "http" => {
            use agent::engine_http::HttpEngine;
            if !args.allow_local_inference {
                anyhow::bail!(
                    "engine http e inferencia local ARQUIVADA: use --engine cloud, \
                     ou --allow-local-inference para reproducao historica"
                );
            }
            if provider_constraint == ProviderConstraint::CloudOnly {
                anyhow::bail!("engine http é local-only; use o engine cloud");
            }
            let engine = Arc::new(HttpEngine::new(&args.llama_url)?);
            run_until_shutdown(runtime, engine).await?;
        }
        "dds" => {
            if !args.allow_local_inference {
                anyhow::bail!(
                    "engine dds e inferencia local ARQUIVADA: use --engine cloud, \
                     ou --allow-local-inference para reproducao historica"
                );
            }
            let engine = Arc::new(DdsEngine::new_with_constraint(
                args.dds_domain,
                args.agent_id,
                provider_constraint,
            )?);
            run_until_shutdown(runtime, engine).await?;
        }
        other => anyhow::bail!(
            "--engine inválido: '{other}' (valores válidos: dds-gateway | cloud | dds | http | mock)"
        ),
    }

    Ok(())
}

#[cfg(not(feature = "dds"))]
#[tokio::main]
async fn main() -> Result<()> {
    use agent::engine::MockEngine;

    tracing_subscriber::fmt::init();
    let args = Args::parse();
    let spec = parse_specialization(&args.specialization);
    // Mesma regra do caminho DDS: o default acompanha o engine e a
    // combinacao contraditoria falha na largada.
    let provider_constraint =
        effective_provider_constraint(args.provider_constraint, &args.engine)?;
    tracing::info!(
        provider_constraint = provider_constraint.as_idl_literal(),
        "restricao de provedor efetiva (caminho mock sem DDS)"
    );

    let config = AgentConfig {
        agent_id: args.agent_id.clone(),
        hostname: hostname::get()
            .map(|h| h.to_string_lossy().to_string())
            .unwrap_or_else(|_| "unknown".to_string()),
        model: args.model,
        specialization: spec,
        slots: args.slots,
        dds_domain: args.dds_domain,
        target_agent_prefix: args.target_agent_prefix.clone(),
    };

    tracing::info!(agent_id = %config.agent_id, "agent SEM feature dds — caminho mock");

    let agent = Agent::new(config);
    let engine = MockEngine::new("chunk", 5, 100);
    let task = dds_contract::generated::dds_llm_orchestrator::Task {
        task_id: "mock-task-001".into(),
        status: 1,
        messages_json: r#"[{"role":"user","content":"Hello"}]"#.into(),
        ..Default::default()
    };
    agent.process_task(&task, &engine).await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_constraint_follows_the_engine_and_rejects_contradiction() {
        // sem valor explícito: o default acompanha o engine
        let cloud = Args::try_parse_from(["agent"]).unwrap();
        assert_eq!(cloud.provider_constraint, None);
        assert_eq!(
            effective_provider_constraint(cloud.provider_constraint, &cloud.engine).unwrap(),
            ProviderConstraint::CloudOnly
        );
        let dds = Args::try_parse_from(["agent", "--engine", "dds"]).unwrap();
        assert_eq!(
            effective_provider_constraint(dds.provider_constraint, &dds.engine).unwrap(),
            ProviderConstraint::LocalOnly
        );

        // explícito prevalece
        let explicit =
            Args::try_parse_from(["agent", "--provider-constraint", "cloud-only"]).unwrap();
        assert_eq!(
            explicit.provider_constraint,
            Some(ProviderConstraint::CloudOnly)
        );
        assert_eq!(
            effective_provider_constraint(explicit.provider_constraint, &explicit.engine).unwrap(),
            ProviderConstraint::CloudOnly
        );

        // contradição: cloud + local-only falha na largada
        let bad = Args::try_parse_from([
            "agent",
            "--engine",
            "cloud",
            "--provider-constraint",
            "local-only",
        ])
        .unwrap();
        assert!(effective_provider_constraint(bad.provider_constraint, &bad.engine).is_err());
    }
}
