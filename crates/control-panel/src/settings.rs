//! Configurações do painel (paridade com `web/routes/settings.py`):
//! GET com segredos mascarados e POST com allowlist persistido em arquivo.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use crate::config::PanelConfig;

const ALLOWED_KEYS: [&str; 3] = ["theme", "default_preset", "refresh_interval_ms"];

/// Carrega a configuração do usuário ({} se ausente/ inválida).
pub fn load_user_config(cfg: &PanelConfig) -> Value {
    std::fs::read_to_string(&cfg.user_config_file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}))
}

/// Persiste apenas as chaves permitidas; devolve as chaves salvas.
pub fn save_user_config(
    cfg: &PanelConfig,
    payload: &Map<String, Value>,
) -> Result<Vec<String>, String> {
    let mut current = match load_user_config(cfg) {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    let mut saved = Vec::new();
    for (key, value) in payload {
        if ALLOWED_KEYS.contains(&key.as_str()) {
            current.insert(key.clone(), value.clone());
            saved.push(key.clone());
        }
    }
    if let Some(parent) = cfg.user_config_file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&Value::Object(current)).map_err(|e| e.to_string())?;
    std::fs::write(&cfg.user_config_file, text).map_err(|e| e.to_string())?;
    Ok(saved)
}

/// Visão de settings (segredos nunca incluídos).
pub fn settings_view(cfg: &PanelConfig) -> Value {
    let key_present = std::env::var("OPENROUTER_API_KEY").is_ok_and(|v| !v.trim().is_empty());
    json!({
        "platform": std::env::consts::OS,
        "architecture": {
            "workspace_crates": 26,
            "dds_topics": 19,
            "cyclonedds_version": "3.2.0",
            "qos_owner": "caller",
            "openrouter_key_present": key_present,
        },
        "panel": {"host": cfg.supervisor_host, "port": cfg.supervisor_port},
        "supervisor": {"host": cfg.supervisor_host, "port": cfg.supervisor_port},
        "dds": {"domain": cfg.default_dds_domain},
        "paths": {
            "project_root": cfg.project_root.display().to_string(),
            "rust_workspace_root": cfg.rust_workspace_root().display().to_string(),
            "ansible_inventory": cfg.ansible_inventory.display().to_string(),
            "log_dir": cfg.log_dir.display().to_string(),
        },
        "cloud_inference": {
            "catalog_path": cfg.catalog_path().display().to_string(),
            "llm_gateway_bin": std::env::var("CP_LLM_GATEWAY_BIN").unwrap_or_else(|_| "llm-gateway".into()),
            "default_agent_engine": std::env::var("CP_AGENT_ENGINE").unwrap_or_else(|_| "dds-gateway".into()),
            "openrouter_key_present": key_present,
        },
        "user_config": load_user_config(cfg),
    })
}

/// Leitor leve do catálogo Cloud M1 (`config/models.openrouter.toml`) sem expor segredos.
pub fn cloud_catalog_view(cfg: &PanelConfig) -> Value {
    let path = cfg.catalog_path();
    let key_present = std::env::var("OPENROUTER_API_KEY").is_ok_and(|v| !v.trim().is_empty());
    let mut base_url = String::from("https://openrouter.ai/api/v1");
    let mut live_requests_enabled = false;
    let mut allow_model_fallback = false;
    let mut verify_tls = true;
    let mut planner_model = String::from("openai/gpt-6-luna");
    let mut planner_schema = String::from("plan-proposal.v2");
    let mut max_parallel_nodes: u32 = 3;
    let mut max_input_tokens: u32 = 8192;
    let mut max_output_tokens: u32 = 2048;
    let mut require_budget = true;
    let mut tiers: Vec<Value> = Vec::new();
    let mut loaded_from_file = false;

    if let Ok(raw) = std::fs::read_to_string(&path) {
        loaded_from_file = true;
        let mut section = String::new();
        let mut cur_tier: Option<(String, String, String)> = None;
        let flush = |cur: &mut Option<(String, String, String)>, out: &mut Vec<Value>| {
            if let Some((tier, model, role)) = cur.take() {
                if !model.is_empty() {
                    out.push(json!({"tier": tier, "model": model, "role": role}));
                }
            }
        };
        for raw_line in raw.lines() {
            let line = raw_line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                flush(&mut cur_tier, &mut tiers);
                section = line[1..line.len() - 1].trim().to_string();
                if let Some(t) = section.strip_prefix("tiers.") {
                    cur_tier = Some((t.to_string(), String::new(), String::new()));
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
                    "base_url" => base_url = val.to_string(),
                    "live_requests_enabled" => live_requests_enabled = val == "true",
                    "allow_model_fallback" => allow_model_fallback = val == "true",
                    "verify_tls" => verify_tls = val == "true",
                    _ => {}
                },
                "planner" => match key {
                    "model" => planner_model = val.to_string(),
                    "output_schema" => planner_schema = val.to_string(),
                    _ => {}
                },
                "limits" => match key {
                    "max_parallel_nodes" => {
                        if let Ok(n) = val.parse() {
                            max_parallel_nodes = n;
                        }
                    }
                    "max_input_tokens" => {
                        if let Ok(n) = val.parse() {
                            max_input_tokens = n;
                        }
                    }
                    "max_output_tokens" => {
                        if let Ok(n) = val.parse() {
                            max_output_tokens = n;
                        }
                    }
                    "require_budget" => require_budget = val == "true",
                    _ => {}
                },
                s if s.starts_with("tiers.") => {
                    if let Some((_, model, role)) = cur_tier.as_mut() {
                        match key {
                            "model" if model.is_empty() => *model = val.to_string(),
                            "resolved_model" => *model = val.to_string(),
                            "role" => *role = val.to_string(),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        flush(&mut cur_tier, &mut tiers);
    }

    if tiers.is_empty() {
        tiers = vec![
            json!({"tier": "low", "model": "deepseek/deepseek-v4.1-flash-1017", "role": "economic"}),
            json!({"tier": "medium", "model": "z-ai/glm-5.3", "role": "intermediate"}),
            json!({"tier": "advanced", "model": "moonshotai/kimi-k3.1-pro", "role": "advanced"}),
            json!({"tier": "ultra", "model": "google/gemini-4-carbon", "role": "ultra"}),
        ];
    }

    json!({
        "source_path": path.display().to_string(),
        "loaded_from_file": loaded_from_file,
        "openrouter": {
            "base_url": base_url,
            "live_requests_enabled": live_requests_enabled,
            "allow_model_fallback": allow_model_fallback,
            "verify_tls": verify_tls,
            "api_key_present": key_present,
        },
        "planner": {
            "model": planner_model,
            "output_schema": planner_schema,
        },
        "tiers": tiers,
        "limits": {
            "max_parallel_nodes": max_parallel_nodes,
            "max_input_tokens": max_input_tokens,
            "max_output_tokens": max_output_tokens,
            "require_budget": require_budget,
        },
        "qos_owner": "caller",
        "qos_profiles": ["LowCost", "Balanced", "Critical", "Failover", "StreamLike"],
    })
}

/// Máscara de valores de um mapa por chaves sensíveis (uso em views).
pub fn mask_secrets(map: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    map.iter()
        .map(|(k, v)| {
            (
                k.clone(),
                if crate::config::is_sensitive_key(k) {
                    "******".into()
                } else {
                    v.clone()
                },
            )
        })
        .collect()
}
