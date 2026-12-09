//! Preflight do catalogo (M1): GET /api/v1/models — SEM inferencia paga.
//!
//! Confere se os cinco IDs literais existem no catalogo publico do OpenRouter
//! e grava um snapshot versionado (com hash) sem nenhum segredo.
//!
//! Uso: cargo run -p openrouter --example preflight -- //!        [catalogo.toml] [.env] [saida.json]

use openrouter::{
    Budget, ModelCatalog, ModelCatalogSnapshot, OpenRouterClient, OpenRouterConfig, PLANNER_MODEL,
    TIER_MODELS,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let catalog_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "config/models.openrouter.toml".to_string());
    let env_file = std::env::args()
        .nth(2)
        .unwrap_or_else(|| ".env".to_string());
    let out_path = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "specs/frontier-dag-luna/evidence/MODEL_CATALOG_AUDIT.json".to_string());

    let text = std::fs::read_to_string(&catalog_path)?;
    let catalog = ModelCatalog::from_toml(&text)?;

    let client = OpenRouterClient::from_env_or_dotenv(
        OpenRouterConfig::default(),
        Budget::new(0),
        std::path::Path::new(&env_file),
    )?;

    let models = client.list_models().await?;
    let ids: Vec<String> = models.iter().map(|m| m.id.clone()).collect();

    let mut presence = serde_json::Map::new();
    presence.insert(
        "planner".to_string(),
        serde_json::json!({
            "requested": PLANNER_MODEL,
            "present": ids.iter().any(|i| i == PLANNER_MODEL),
        }),
    );
    for (tier, model) in TIER_MODELS {
        let effective = catalog.model_for(tier);
        presence.insert(
            tier.as_str().to_string(),
            serde_json::json!({
                "requested": model,
                "present": ids.iter().any(|i| i == model),
                "alias_is_moving": catalog.tier_is_moving_alias(tier),
                "effective": effective,
                "effective_present": ids.iter().any(|i| i == effective),
            }),
        );
    }

    let snapshot = ModelCatalogSnapshot {
        fetched_at_unix_ns: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos() as u64,
        catalog_hash: catalog.hash(),
        models: models.clone(),
    };

    let report = serde_json::json!({
        "schema": "model-catalog-audit.v1",
        "provider": "openrouter",
        "base_url": catalog.openrouter.base_url,
        "preflight_endpoint": "GET /models",
        "paid_inference": false,
        "catalog_hash": snapshot.catalog_hash,
        "fetched_at_unix_ns": snapshot.fetched_at_unix_ns,
        "models_returned": ids.len(),
        "presence": presence,
        "snapshot": snapshot,
    });

    if let Some(dir) = std::path::Path::new(&out_path).parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&out_path, serde_json::to_string_pretty(&report)?)?;

    println!(
        "{}",
        serde_json::json!({
            "models_returned": ids.len(),
            "catalog_hash": report["catalog_hash"],
            "presence": report["presence"],
            "audit": out_path,
        })
    );
    Ok(())
}
