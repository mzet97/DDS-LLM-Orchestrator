//! Leitor puro do catálogo cloud versionado (`config/models.openrouter.toml`, M1).
//!
//! Sem dependência externa de TOML e sem acesso à rede: extrai apenas metadados
//! públicos (planner, tiers, limites e flags fail-closed) e checa a presença de
//! `OPENROUTER_API_KEY` como booleano — nunca armazena nem exibe o segredo.

use std::path::{Path, PathBuf};

/// Perfis de QoS selecionáveis exclusivamente pelo chamador (regra da tese:
/// a IA nunca escolhe QoS; o usuário/chamador sempre define a diretiva).
pub const CALLER_QOS_PROFILES: [&str; 5] =
    ["LowCost", "Balanced", "Critical", "Failover", "StreamLike"];

/// Entrada de tier no catálogo M1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudTierEntry {
    pub tier: String,
    pub model: String,
    pub role: String,
}

/// Visão imutável do catálogo cloud M1 exibida no Studio (3.1, 3.3, 3.7, 3.12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudCatalogView {
    pub source_path: Option<String>,
    pub base_url: String,
    pub live_requests_enabled: bool,
    pub allow_model_fallback: bool,
    pub verify_tls: bool,
    pub planner_model: String,
    pub planner_schema: String,
    pub tiers: Vec<CloudTierEntry>,
    pub max_parallel_nodes: u32,
    pub max_input_tokens: u32,
    pub max_output_tokens: u32,
    pub require_budget: bool,
    pub openrouter_key_present: bool,
}

impl Default for CloudCatalogView {
    fn default() -> Self {
        Self {
            source_path: None,
            base_url: String::from("https://openrouter.ai/api/v1"),
            live_requests_enabled: false,
            allow_model_fallback: false,
            verify_tls: true,
            planner_model: String::from("openai/gpt-6-luna"),
            planner_schema: String::from("plan-proposal.v2"),
            tiers: vec![
                CloudTierEntry {
                    tier: String::from("low"),
                    model: String::from("deepseek/deepseek-v4.1-flash-1017"),
                    role: String::from("economic"),
                },
                CloudTierEntry {
                    tier: String::from("medium"),
                    model: String::from("z-ai/glm-5.3"),
                    role: String::from("intermediate"),
                },
                CloudTierEntry {
                    tier: String::from("advanced"),
                    model: String::from("moonshotai/kimi-k3.1-pro"),
                    role: String::from("advanced"),
                },
                CloudTierEntry {
                    tier: String::from("ultra"),
                    model: String::from("google/gemini-4-carbon"),
                    role: String::from("ultra"),
                },
            ],
            max_parallel_nodes: 3,
            max_input_tokens: 8192,
            max_output_tokens: 2048,
            require_budget: true,
            openrouter_key_present: std::env::var("OPENROUTER_API_KEY")
                .is_ok_and(|v| !v.trim().is_empty()),
        }
    }
}

impl CloudCatalogView {
    /// Carrega o catálogo a partir de `STUDIO_CATALOG_PATH` ou caminhos padrão
    /// do workspace; se ausente, devolve o snapshot canônico default.
    #[must_use]
    pub fn load_default() -> Self {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(explicit) = std::env::var("STUDIO_CATALOG_PATH") {
            if !explicit.trim().is_empty() {
                candidates.push(PathBuf::from(explicit));
            }
        }
        candidates.push(PathBuf::from("config/models.openrouter.toml"));
        candidates.push(PathBuf::from("src/rust/config/models.openrouter.toml"));
        candidates.push(PathBuf::from("../../config/models.openrouter.toml"));

        for path in candidates {
            if path.is_file() {
                if let Ok(raw) = std::fs::read_to_string(&path) {
                    return Self::parse_toml(&raw, Some(&path));
                }
            }
        }
        Self::default()
    }

    /// Parser leve de `models.openrouter.toml` (sem dependências extras).
    #[must_use]
    pub fn parse_toml(raw: &str, path: Option<&Path>) -> Self {
        let mut view = Self {
            source_path: path.map(|p| p.display().to_string()),
            tiers: Vec::new(),
            ..Self::default()
        };
        let mut section = String::new();
        let mut cur_tier: Option<CloudTierEntry> = None;

        let flush_tier = |cur: &mut Option<CloudTierEntry>, out: &mut Vec<CloudTierEntry>| {
            if let Some(entry) = cur.take() {
                if !entry.model.is_empty() {
                    out.push(entry);
                }
            }
        };

        for raw_line in raw.lines() {
            let line = raw_line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                flush_tier(&mut cur_tier, &mut view.tiers);
                section = line[1..line.len() - 1].trim().to_string();
                if let Some(tier_name) = section.strip_prefix("tiers.") {
                    cur_tier = Some(CloudTierEntry {
                        tier: tier_name.to_string(),
                        model: String::new(),
                        role: String::new(),
                    });
                }
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim().trim_matches('"').trim_matches('\'');
            match section.as_str() {
                "openrouter" => match key {
                    "base_url" => view.base_url = val.to_string(),
                    "live_requests_enabled" => view.live_requests_enabled = val == "true",
                    "allow_model_fallback" => view.allow_model_fallback = val == "true",
                    "verify_tls" => view.verify_tls = val == "true",
                    _ => {}
                },
                "planner" => match key {
                    "model" => view.planner_model = val.to_string(),
                    "output_schema" => view.planner_schema = val.to_string(),
                    _ => {}
                },
                "limits" => match key {
                    "max_parallel_nodes" => {
                        if let Ok(n) = val.parse() {
                            view.max_parallel_nodes = n;
                        }
                    }
                    "max_input_tokens" => {
                        if let Ok(n) = val.parse() {
                            view.max_input_tokens = n;
                        }
                    }
                    "max_output_tokens" => {
                        if let Ok(n) = val.parse() {
                            view.max_output_tokens = n;
                        }
                    }
                    "require_budget" => view.require_budget = val == "true",
                    _ => {}
                },
                s if s.starts_with("tiers.") => {
                    if let Some(t) = cur_tier.as_mut() {
                        match key {
                            "model" if t.model.is_empty() => t.model = val.to_string(),
                            "resolved_model" => t.model = val.to_string(),
                            "role" => t.role = val.to_string(),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        flush_tier(&mut cur_tier, &mut view.tiers);
        if view.tiers.is_empty() {
            view.tiers = Self::default().tiers;
        }
        view
    }

    /// Lista rápida de modelos sugeridos (tier low primeiro, seguido do planner e demais).
    #[must_use]
    pub fn quick_models(&self) -> Vec<String> {
        let mut out: Vec<String> = self.tiers.iter().map(|t| t.model.clone()).collect();
        if !out.contains(&self.planner_model) {
            out.push(self.planner_model.clone());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_models_openrouter_toml_preserva_planner_tiers_e_limites() {
        let sample = r#"
[openrouter]
base_url = "https://openrouter.ai/api/v1"
live_requests_enabled = false
allow_model_fallback = false
verify_tls = true

[planner]
model = "openai/gpt-6-luna"
output_schema = "plan-proposal.v2"

[tiers.low]
model = "deepseek/deepseek-v4.1-flash-1017"
role = "economic"

[tiers.ultra]
model = "~google/gemini-carbon-latest"
role = "ultra"
resolved_model = "google/gemini-4-carbon"

[limits]
max_parallel_nodes = 3
max_input_tokens = 8192
max_output_tokens = 2048
require_budget = true
"#;
        let view = CloudCatalogView::parse_toml(sample, None);
        assert_eq!(view.planner_model, "openai/gpt-6-luna");
        assert_eq!(view.planner_schema, "plan-proposal.v2");
        assert!(!view.live_requests_enabled);
        assert!(view.require_budget);
        assert_eq!(view.tiers.len(), 2);
        assert_eq!(view.tiers[0].model, "deepseek/deepseek-v4.1-flash-1017");
        assert_eq!(view.tiers[1].model, "google/gemini-4-carbon");
        assert_eq!(view.max_output_tokens, 2048);
    }
}
