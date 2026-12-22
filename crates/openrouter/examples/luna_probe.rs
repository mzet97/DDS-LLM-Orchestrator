//! W0 — probe da Luna via OpenRouter (decide o risco R2).
//!
//! UMA chamada orcada a openai/gpt-6-luna com response_format json_schema
//! estrito + provider.require_parameters=true + allow_fallbacks=false.
//! Mede latencia, tokens, custo, generation_id, model_resolved e — o mais
//! importante — se o schema e ACEITO pelo provedor.
//!
//! Fail-closed: sem --allow-paid-api e sem --budget-micro-usd o binario recusa.
//! Nenhum segredo no comando, no log ou no relatorio.
//!
//! Uso:
//!   cargo run -p openrouter --example luna_probe -- --allow-paid-api \
//!     --budget-micro-usd 500000 [--catalog config/models.openrouter.toml] \
//!     [--env .env] [--schema crates/luna-planner/schemas/plan_proposal_v1.schema.json] \
//!     [--out specs/frontier-dag-luna/evidence/LUNA_PROBE_OPENROUTER.json]

use openrouter::{
    Budget, ChatMessage, ChatRequest, JsonSchemaFormat, ModelCatalog, OpenRouterClient,
    OpenRouterConfig, ProviderRouting, ResponseFormat,
};
use std::path::Path;
use std::time::Instant;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let allow_paid = args.iter().any(|a| a == "--allow-paid-api");
    let budget_micro: u64 = arg(&args, "--budget-micro-usd")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let catalog_path =
        arg(&args, "--catalog").unwrap_or_else(|| "config/models.openrouter.toml".into());
    let env_file = arg(&args, "--env").unwrap_or_else(|| ".env".into());
    let schema_path = arg(&args, "--schema")
        .unwrap_or_else(|| "crates/luna-planner/schemas/plan_proposal_v1.schema.json".into());
    let out_path = arg(&args, "--out")
        .unwrap_or_else(|| "specs/frontier-dag-luna/evidence/LUNA_PROBE_OPENROUTER.json".into());

    if !allow_paid {
        eprintln!("RECUSADO: falta --allow-paid-api (gasto nunca automatico)");
        std::process::exit(1);
    }
    if budget_micro == 0 {
        eprintln!("RECUSADO: falta --budget-micro-usd > 0 (orcamento zero = zero)");
        std::process::exit(1);
    }

    let catalog = ModelCatalog::from_toml(&std::fs::read_to_string(&catalog_path)?)?;
    let schema: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&schema_path)?)?;

    let cfg = OpenRouterConfig {
        live_requests_enabled: true,
        ..OpenRouterConfig::default()
    };
    let budget = Budget::new(budget_micro);
    let client = OpenRouterClient::from_env_or_dotenv(cfg, budget, Path::new(&env_file))?;

    let req = ChatRequest {
        model: catalog.planner_model().to_string(),
        messages: vec![
            ChatMessage {
                role: "system".into(),
                content: "Voce e um planejador semantico. Responda SOMENTE com JSON                           conforme o schema. Nao execute nada, nao escolha QoS."
                    .into(),
                ..Default::default()
            },
            ChatMessage {
                role: "user".into(),
                content: "Audite estaticamente um arquivo Rust anexo, identifique                           riscos e lacunas de testes e consolide em relatorio."
                    .into(),
                ..Default::default()
            },
        ],
        response_format: Some(ResponseFormat {
            kind: "json_schema".into(),
            json_schema: JsonSchemaFormat {
                name: "plan_proposal".into(),
                strict: true,
                schema,
            },
        }),
        max_tokens: Some(catalog.limits.max_output_tokens),
        temperature: None,
        stream: false,
        provider: Some(ProviderRouting {
            require_parameters: Some(true),
            allow_fallbacks: Some(false),
            only: None,
            order: None,
        }),
        ..Default::default()
    };

    let started = Instant::now();
    let result = client.chat(&req).await;
    let latency_ms = started.elapsed().as_millis() as u64;

    let report = match &result {
        Ok(resp) => {
            let parsed = serde_json::from_str::<serde_json::Value>(&resp.content).is_ok();
            serde_json::json!({
                "schema_accepted": true,
                "error_code": null,
                "model_requested": req.model,
                "model_resolved": resp.model,
                "generation_id": resp.id,
                "finish_reason": resp.finish_reason,
                "prompt_tokens": resp.usage.prompt_tokens,
                "completion_tokens": resp.usage.completion_tokens,
                "cost_microusd": resp.usage.cost_microusd,
                "latency_ms": latency_ms,
                "content_is_json": parsed,
                "content_bytes": resp.content.len(),
                "content_preview": resp.content.chars().take(200).collect::<String>(),
                "provider": resp.provider,
            })
        }
        Err(e) => serde_json::json!({
            "schema_accepted": false,
            "error_code": e.code(),
            "error_detail": e.to_string(),
            "model_requested": req.model,
            "latency_ms": latency_ms,
        }),
    };

    let full = serde_json::json!({
        "schema": "luna-probe-openrouter.v1",
        "provider": "openrouter",
        "endpoint": "POST /chat/completions",
        "response_format": "json_schema strict",
        "provider_require_parameters": true,
        "allow_fallbacks": false,
        "catalog_hash": catalog.hash(),
        "budget_microusd": budget_micro,
        "spent_microusd": client.budget().spent_micro(),
        "reserved_microusd": client.budget().reserved_micro(),
        "result": report,
    });

    if let Some(dir) = Path::new(&out_path).parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&out_path, serde_json::to_string_pretty(&full)?)?;
    println!("{}", serde_json::to_string_pretty(&full)?);
    Ok(())
}
