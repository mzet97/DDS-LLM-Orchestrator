//! Catalogo de modelos versionado (M1).
//!
//! Fonte unica da verdade para tier -> modelo. O modelo NUNCA vem do texto do
//! LLM: o compilador Rust resolve o tier pelo catalogo. Precos e limites sao
//! metadados mutaveis obtidos no preflight, nunca constantes no codigo.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Tier de dificuldade por no (proposto pelo Luna, validado pelo Rust).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Low,
    Medium,
    Advanced,
    Ultra,
}

impl Tier {
    pub const ALL: [Tier; 4] = [Tier::Low, Tier::Medium, Tier::Advanced, Tier::Ultra];

    pub const fn as_str(self) -> &'static str {
        match self {
            Tier::Low => "low",
            Tier::Medium => "medium",
            Tier::Advanced => "advanced",
            Tier::Ultra => "ultra",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "low" => Tier::Low,
            "medium" => Tier::Medium,
            "advanced" => Tier::Advanced,
            "ultra" => Tier::Ultra,
            _ => return None,
        })
    }
}

/// IDs literais do catalogo obrigatorio (M1). O til do ultra faz parte do ID.
pub const PLANNER_MODEL: &str = "openai/gpt-6-luna";
pub const TIER_MODELS: [(Tier, &str); 4] = [
    (Tier::Low, "deepseek/deepseek-v4.1-flash-1017"),
    (Tier::Medium, "z-ai/glm-5.3"),
    (Tier::Advanced, "moonshotai/kimi-k3.1-pro"),
    (Tier::Ultra, "~google/gemini-carbon-latest"),
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenRouterSection {
    pub base_url: String,
    pub api_key_env: String,
    pub provider_name: String,
    pub live_requests_enabled: bool,
    pub allow_model_fallback: bool,
    pub verify_tls: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannerSection {
    pub model: String,
    pub provider: String,
    pub output_schema: String,
    pub strict_json_schema_required: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierEntry {
    /// ID pedido (literal do catalogo; pode ser alias movel com til).
    pub model: String,
    pub role: String,
    #[serde(default)]
    pub alias_is_moving: bool,
    /// Modelo CONCRETO fixado (obrigatorio quando o pedido e alias movel).
    #[serde(default)]
    pub resolved_model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LimitsSection {
    pub max_parallel_nodes: u32,
    pub require_budget: bool,
    pub max_attempts: u32,
    pub max_input_tokens: u32,
    pub max_output_tokens: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExperimentsSection {
    pub execution_modes: Vec<String>,
    pub freeze_plan_before_timed_run: bool,
    pub allow_unpinned_aliases_in_confirmatory: bool,
    pub allow_cross_tier_fallback_in_confirmatory: bool,
}

/// Catalogo canonico (models.openrouter.toml).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelCatalog {
    pub openrouter: OpenRouterSection,
    pub planner: PlannerSection,
    pub tiers: BTreeMap<String, TierEntry>,
    pub limits: LimitsSection,
    pub experiments: ExperimentsSection,
}

impl ModelCatalog {
    /// Carrega de TOML (o arquivo NAO contem chave nem precos).
    pub fn from_toml(text: &str) -> Result<Self, CatalogError> {
        let catalog: ModelCatalog =
            toml::from_str(text).map_err(|e| CatalogError::Parse(e.to_string()))?;
        catalog.validate()?;
        Ok(catalog)
    }

    /// Valida os cinco IDs literais e a coerencia do catalogo.
    pub fn validate(&self) -> Result<(), CatalogError> {
        if self.planner.model != PLANNER_MODEL {
            return Err(CatalogError::PlannerModel(self.planner.model.clone()));
        }
        if !self.openrouter.base_url.starts_with("https://") {
            return Err(CatalogError::BaseUrl(self.openrouter.base_url.clone()));
        }
        if self.openrouter.allow_model_fallback {
            return Err(CatalogError::FallbackAllowed);
        }
        for (tier, expected) in TIER_MODELS {
            let key = tier.as_str();
            let entry = self
                .tiers
                .get(key)
                .ok_or_else(|| CatalogError::MissingTier(key.to_string()))?;
            if entry.model != expected {
                return Err(CatalogError::TierModel {
                    tier: key.to_string(),
                    found: entry.model.clone(),
                    expected: expected.to_string(),
                });
            }
            // Alias movel exige modelo concreto fixado: sem ele, nada executa.
            if entry.alias_is_moving && entry.resolved_model.is_none() {
                return Err(CatalogError::UnresolvedAlias(key.to_string()));
            }
        }
        if self.tiers.len() != Tier::ALL.len() {
            return Err(CatalogError::ExtraTiers(self.tiers.len()));
        }
        Ok(())
    }

    /// Modelo do planejador (Luna).
    pub fn planner_model(&self) -> &str {
        &self.planner.model
    }

    /// Modelo efetivo do tier (fonte unica; nunca do texto do LLM). Para
    /// alias movel devolve o CONCRETO fixado.
    pub fn model_for(&self, tier: Tier) -> &str {
        let entry = &self.tiers[tier.as_str()];
        entry.resolved_model.as_deref().unwrap_or(&entry.model)
    }

    /// ID pedido (o literal do catalogo, possivelmente alias movel).
    pub fn requested_model_for(&self, tier: Tier) -> &str {
        &self.tiers[tier.as_str()].model
    }

    /// O tier usa alias movel (exige congelamento antes do confirmatorio).
    pub fn tier_is_moving_alias(&self, tier: Tier) -> bool {
        self.tiers[tier.as_str()].alias_is_moving
    }

    /// SHA-256 do catalogo canonico (vai para o ExecutionPlan e para o audit).
    pub fn hash(&self) -> String {
        let json = serde_json::to_string(self).expect("catalogo serializavel");
        let mut out = String::with_capacity(64);
        for b in Sha256::digest(json.as_bytes()) {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }
}

/// Erros do catalogo.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CatalogError {
    #[error("TOML invalido: {0}")]
    Parse(String),
    #[error("modelo do planejador invalido: {0}")]
    PlannerModel(String),
    #[error("base_url deve ser https: {0}")]
    BaseUrl(String),
    #[error("allow_model_fallback deve ser false (fallback entre tiers proibido)")]
    FallbackAllowed,
    #[error("tier ausente: {0}")]
    MissingTier(String),
    #[error("tier {tier} com modelo {found} (esperado {expected})")]
    TierModel {
        tier: String,
        found: String,
        expected: String,
    },
    #[error("tiers extras no catalogo: {0}")]
    ExtraTiers(usize),
    #[error("alias movel sem resolved_model no tier {0}: congelamento obrigatorio")]
    UnresolvedAlias(String),
}

/// Metadado de modelo obtido no preflight (GET /api/v1/models).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelMetadata {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub context_length: Option<u64>,
    #[serde(default)]
    pub pricing: Option<serde_json::Value>,
}

/// Snapshot versionado do preflight (sem inferencia paga).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelCatalogSnapshot {
    pub fetched_at_unix_ns: u64,
    pub catalog_hash: String,
    pub models: Vec<ModelMetadata>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOML_OK: &str = r#"
[openrouter]
base_url = "https://openrouter.ai/api/v1"
api_key_env = "OPENROUTER_API_KEY"
provider_name = "openrouter"
live_requests_enabled = false
allow_model_fallback = false
verify_tls = true

[planner]
model = "openai/gpt-6-luna"
provider = "openrouter"
output_schema = "plan-proposal.v2"
strict_json_schema_required = true

[tiers.low]
model = "deepseek/deepseek-v4.1-flash-1017"
role = "economic"

[tiers.medium]
model = "z-ai/glm-5.3"
role = "intermediate"

[tiers.advanced]
model = "moonshotai/kimi-k3.1-pro"
role = "advanced"

[tiers.ultra]
model = "~google/gemini-carbon-latest"
role = "ultra"
alias_is_moving = true
resolved_model = "google/gemini-4-carbon"

[limits]
max_parallel_nodes = 3
require_budget = true
max_attempts = 2
max_input_tokens = 8192
max_output_tokens = 2048

[experiments]
execution_modes = ["infrastructure_fixture", "cloud_fixed", "cloud_tiered"]
freeze_plan_before_timed_run = true
allow_unpinned_aliases_in_confirmatory = false
allow_cross_tier_fallback_in_confirmatory = false
"#;

    #[test]
    fn loads_and_validates_the_five_literal_ids() {
        let c = ModelCatalog::from_toml(TOML_OK).expect("catalogo valido");
        assert_eq!(c.planner_model(), "openai/gpt-6-luna");
        assert_eq!(c.model_for(Tier::Low), "deepseek/deepseek-v4.1-flash-1017");
        assert_eq!(c.model_for(Tier::Medium), "z-ai/glm-5.3");
        assert_eq!(c.model_for(Tier::Advanced), "moonshotai/kimi-k3.1-pro");
        // o til faz parte do identificador PEDIDO; o efetivo e o concreto
        assert_eq!(
            c.requested_model_for(Tier::Ultra),
            "~google/gemini-carbon-latest"
        );
        assert_eq!(c.model_for(Tier::Ultra), "google/gemini-4-carbon");
        assert!(c.tier_is_moving_alias(Tier::Ultra));
        assert!(!c.tier_is_moving_alias(Tier::Low));
        // tiers sem alias usam o proprio literal
        assert_eq!(c.model_for(Tier::Low), "deepseek/deepseek-v4.1-flash-1017");
        assert_eq!(c.requested_model_for(Tier::Low), c.model_for(Tier::Low));
    }

    #[test]
    fn hash_is_stable_and_mutation_sensitive() {
        let a = ModelCatalog::from_toml(TOML_OK).unwrap();
        let b = ModelCatalog::from_toml(TOML_OK).unwrap();
        assert_eq!(a.hash(), b.hash());
        assert_eq!(a.hash().len(), 64);
        let mut c = a.clone();
        c.limits.max_output_tokens += 1;
        assert_ne!(a.hash(), c.hash());
    }

    #[test]
    fn wrong_tier_model_is_rejected() {
        let bad = TOML_OK.replace("z-ai/glm-5.3", "z-ai/glm-outro");
        let err = ModelCatalog::from_toml(&bad).unwrap_err();
        assert!(matches!(err, CatalogError::TierModel { .. }));
    }

    #[test]
    fn wrong_planner_model_is_rejected() {
        let bad = TOML_OK.replace("openai/gpt-6-luna", "openai/gpt-4o");
        assert!(matches!(
            ModelCatalog::from_toml(&bad).unwrap_err(),
            CatalogError::PlannerModel(_)
        ));
    }

    #[test]
    fn fallback_between_tiers_is_rejected() {
        let bad = TOML_OK.replace(
            "allow_model_fallback = false",
            "allow_model_fallback = true",
        );
        assert_eq!(
            ModelCatalog::from_toml(&bad).unwrap_err(),
            CatalogError::FallbackAllowed
        );
    }

    #[test]
    fn non_https_base_url_is_rejected() {
        let bad = TOML_OK.replace(
            "https://openrouter.ai/api/v1",
            "http://openrouter.ai/api/v1",
        );
        assert!(matches!(
            ModelCatalog::from_toml(&bad).unwrap_err(),
            CatalogError::BaseUrl(_)
        ));
    }

    #[test]
    fn moving_alias_without_resolved_model_is_rejected() {
        let bad = TOML_OK.replace(
            "alias_is_moving = true\nresolved_model = \"google/gemini-4-carbon\"",
            "alias_is_moving = true",
        );
        assert_eq!(
            ModelCatalog::from_toml(&bad).unwrap_err(),
            CatalogError::UnresolvedAlias("ultra".into())
        );
    }

    #[test]
    fn tier_enum_roundtrips() {
        for t in Tier::ALL {
            assert_eq!(Tier::parse(t.as_str()), Some(t));
        }
        assert_eq!(Tier::parse("ultra"), Some(Tier::Ultra));
        assert_eq!(Tier::parse("Ultra"), None);
        assert_eq!(Tier::parse(""), None);
    }
}
