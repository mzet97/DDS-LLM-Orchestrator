//! Binário `llm-gateway` — Cloud Inference Plane sobre DDS.
//!
//! Fronteira única entre o barramento DDS interno (`LLM.CloudRequest` /
//! `LLM.CloudResult` / `LLM.CloudError` / `LLM.ProviderStatus`) e os
//! provedores de inferência em nuvem (OpenRouter). Fail-closed por política
//! distribuída (`Security.PolicySnapshot`) e por orçamento (`Budget`/`Ledger`).

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "llm-gateway",
    about = "DDS Cloud Inference Plane Gateway (Rust)"
)]
struct Args {
    /// Identificador deste gateway no domínio DDS
    #[arg(long, default_value = "llm-gateway-01")]
    gateway_id: String,

    /// DDS Domain ID
    #[arg(long, default_value_t = 0)]
    dds_domain: u32,

    /// Ativa DDS Security (exige --dds-security-dir)
    #[arg(long)]
    dds_secure: bool,

    /// Diretório com certificados e políticas DDS Security
    #[arg(long)]
    dds_security_dir: Option<PathBuf>,

    /// Catálogo versionado de modelos (opt-in `live_requests_enabled`)
    #[arg(long, default_value = "config/models.openrouter.toml")]
    catalog: PathBuf,

    /// Arquivo .env com OPENROUTER_API_KEY (nunca versionado)
    #[arg(long, default_value = ".env")]
    env_file: PathBuf,

    /// Base URL do OpenRouter (loopback aceito para testes offline)
    #[arg(long, default_value = "https://openrouter.ai/api/v1")]
    openrouter_base_url: String,

    /// Autoriza chamadas pagas ao provedor cloud (gasto nunca automático)
    #[arg(long, default_value_t = false)]
    allow_paid_api: bool,

    /// Teto de gasto em micro-USD (0 = bloqueado)
    #[arg(long, default_value_t = 0)]
    budget_micro_usd: u64,

    /// Ledger financeiro SQLite fail-closed da campanha
    #[arg(long)]
    ledger: Option<PathBuf>,

    /// Identificador da campanha no ledger
    #[arg(long, default_value = "default")]
    campaign_id: String,

    /// Perfil financeiro no ledger (development | smoke | pilot | confirmatory)
    #[arg(long, default_value = "development")]
    ledger_profile: String,

    /// Número máximo de requisições concorrentes ao provedor cloud
    #[arg(long, default_value_t = 16)]
    workers: usize,

    /// Taxa máxima (req/s) do token bucket
    #[arg(long, default_value_t = 64)]
    rate_limit_rps: u32,

    /// Tamanho máximo do cache determinístico FIFO (0 = desligado)
    #[arg(long, default_value_t = 256)]
    cache_size: usize,

    /// Timeout HTTP por chamada ao provedor (ms; paridade com `--timeout-s 180.0`)
    #[arg(long, default_value_t = 180_000)]
    timeout_ms: u64,

    /// Tentativas extras em 429/5xx
    #[arg(long, default_value_t = 2)]
    max_retries: u32,

    /// Intervalo de heartbeat de status (ms)
    #[arg(long, default_value_t = 5_000)]
    heartbeat_ms: u64,
}

#[cfg(feature = "dds")]
#[tokio::main]
async fn main() -> Result<()> {
    use anyhow::Context;
    use llm_gateway::cloud_service::{CloudGatewayConfig, CloudGatewayService};
    use llm_gateway::dds::LlmGatewayDds;
    use llm_gateway::providers::OpenRouterCloudProvider;
    use openrouter::{Budget, LedgerConfig, ModelCatalog, OpenRouterClient, OpenRouterConfig};
    use policy_engine::DistributedPolicy;
    use std::sync::Arc;
    use std::time::Duration;

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .json()
        .init();

    let args = Args::parse();

    if args.dds_secure {
        #[cfg(not(feature = "security"))]
        anyhow::bail!("--dds-secure exige a feature `security` em tempo de compilacao");
    } else {
        tracing::warn!(
            "DDS rodando sem autenticacao/criptografia; nao exponha em redes nao confiaveis"
        );
    }

    let is_loopback = args.openrouter_base_url.starts_with("http://127.0.0.1")
        || args.openrouter_base_url.starts_with("http://localhost");
    if !is_loopback {
        if !args.allow_paid_api {
            anyhow::bail!("RECUSADO: llm-gateway exige --allow-paid-api para egress pago");
        }
        if args.budget_micro_usd == 0 {
            anyhow::bail!("RECUSADO: llm-gateway exige --budget-micro-usd > 0");
        }
        let raw = std::fs::read_to_string(&args.catalog)
            .with_context(|| format!("catalogo ausente: {}", args.catalog.display()))?;
        let catalog =
            ModelCatalog::from_toml(&raw).map_err(|e| anyhow::anyhow!("catalogo invalido: {e}"))?;
        if !catalog.openrouter.live_requests_enabled {
            anyhow::bail!(
                "RECUSADO: openrouter.live_requests_enabled = false no catalogo {}",
                args.catalog.display()
            );
        }
        if args.ledger.is_none() && std::env::var("TESE_REQUIRE_LEDGER").is_ok() {
            anyhow::bail!("TESE_REQUIRE_LEDGER=1: llm-gateway exige --ledger");
        }
    }

    let budget = match &args.ledger {
        Some(path) => Budget::with_ledger(
            args.budget_micro_usd.max(1),
            LedgerConfig {
                path: path.clone(),
                campaign_id: args.campaign_id.clone(),
                profile: args.ledger_profile.clone(),
                process_id: format!("llm-gateway-{}", std::process::id()),
                holder: args.gateway_id.clone(),
                framework: "dds-llm-gateway".to_string(),
            },
        )
        .map_err(|e| anyhow::anyhow!("ledger: {e}"))?,
        None => Budget::new(args.budget_micro_usd.max(1)),
    };

    let or_cfg = OpenRouterConfig {
        base_url: args.openrouter_base_url.clone(),
        max_retries: args.max_retries,
        live_requests_enabled: true,
        ..OpenRouterConfig::default()
    }
    .with_timeout(Duration::from_millis(args.timeout_ms));

    let client = if is_loopback {
        OpenRouterClient::with_key(or_cfg, budget, "loopback-test-key".into())
            .map_err(|e| anyhow::anyhow!("openrouter loopback: {e}"))?
    } else {
        OpenRouterClient::from_env_or_dotenv(or_cfg, budget, &args.env_file)
            .map_err(|e| anyhow::anyhow!("openrouter: {e}"))?
    };

    let provider = Arc::new(OpenRouterCloudProvider::new(client));
    let policy = Arc::new(DistributedPolicy::default());
    let service = Arc::new(CloudGatewayService::new(
        CloudGatewayConfig {
            gateway_id: args.gateway_id.clone(),
            num_workers: args.workers,
            rate_limit_rps: args.rate_limit_rps,
            cache_size: args.cache_size,
            ..CloudGatewayConfig::default()
        },
        provider,
        policy,
    ));

    #[cfg(feature = "security")]
    let dds_gw = {
        if args.dds_secure {
            let dir = args.dds_security_dir.as_deref().ok_or_else(|| {
                anyhow::anyhow!("--dds-security-dir obrigatorio com --dds-secure")
            })?;
            let p = |name: &str| dir.join(name).to_string_lossy().into_owned();
            let sec = dds_dataspace::SecurityConfig::new()
                .identity_ca(p("identity_ca_cert.pem"))
                .identity_certificate(p("participant_cert.pem"))
                .identity_private_key(p("participant_key.pem"))
                .governance(p("governance.xml"))
                .permissions(p("permissions.xml"))
                .permissions_ca(p("permissions_ca_cert.pem"));
            LlmGatewayDds::new_secure(args.dds_domain, &sec, service)?
        } else {
            LlmGatewayDds::new(args.dds_domain, service)?
        }
    };

    #[cfg(not(feature = "security"))]
    let dds_gw = LlmGatewayDds::new(args.dds_domain, service)?;

    dds_gw.run(Duration::from_millis(args.heartbeat_ms)).await
}

#[cfg(not(feature = "dds"))]
fn main() -> Result<()> {
    let _args = Args::parse();
    anyhow::bail!("binario llm-gateway exige compilacao com `--features dds`")
}
