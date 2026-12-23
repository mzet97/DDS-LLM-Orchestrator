//! Presets do painel Rust (arquitetura atual Fases 914–917).

use std::collections::BTreeMap;

use crate::catalog::{agent_service, get_service_catalog, Preset, ServiceDefinition};
use crate::config::PanelConfig;

/// Presets do painel Rust.
pub fn get_presets() -> Vec<Preset> {
    vec![
        Preset {
            id: "minimal".into(),
            name: "Minimo (orchestrator)".into(),
            description: "Apenas o orquestrador Rust (monitor/reaper DDS).".into(),
            services: vec!["orchestrator".into()],
            agent_ids: vec![],
        },
        Preset {
            id: "cloud-openrouter".into(),
            name: "Cloud OpenRouter M1".into(),
            description: "policy-engine + llm-gateway + orchestrator + observability + submit-daemon + 2 agentes dds-gateway (8 slots).".into(),
            services: vec![
                "policy_engine".into(),
                "llm_gateway".into(),
                "orchestrator".into(),
                "observability".into(),
                "submit_daemon".into(),
            ],
            agent_ids: vec!["agent-cloud-1".into(), "agent-cloud-2".into()],
        },
        Preset {
            id: "full-rust".into(),
            name: "Full Cloud-Native Rust".into(),
            description: "Stack completo: orchestrator + policy-engine + llm-gateway + mcp-gateway + observability + studio-node + submit-daemon + 2 agentes.".into(),
            services: vec![
                "orchestrator".into(),
                "policy_engine".into(),
                "llm_gateway".into(),
                "mcp_gateway".into(),
                "observability".into(),
                "studio_node".into(),
                "submit_daemon".into(),
            ],
            agent_ids: vec!["agent-full-1".into(), "agent-full-2".into()],
        },
        Preset {
            id: "mock-bench".into(),
            name: "Mock Benchmark (sem custo cloud)".into(),
            description: "orchestrator + det-responder + 2 agentes mock (8 slots) para validacao e benchmark local.".into(),
            services: vec!["orchestrator".into(), "det_responder".into()],
            agent_ids: vec!["agent-mock-1".into(), "agent-mock-2".into()],
        },
    ]
}

pub fn get_preset_by_id(id: &str) -> Option<Preset> {
    get_presets().into_iter().find(|p| p.id == id)
}

/// Converte um preset em definições concretas (resolve_preset_services).
pub fn resolve_preset_services(
    cfg: &PanelConfig,
    preset: &Preset,
) -> Result<BTreeMap<String, ServiceDefinition>, String> {
    let catalog = get_service_catalog(cfg);
    let mut resolved = BTreeMap::new();
    for name in &preset.services {
        let svc = catalog
            .get(name)
            .ok_or_else(|| format!("Servico desconhecido no preset: {name}"))?;
        resolved.insert(name.clone(), svc.clone());
    }
    let default_engine = if preset.id == "mock-bench" {
        String::from("mock")
    } else {
        std::env::var("CP_AGENT_ENGINE").unwrap_or_else(|_| "dds-gateway".into())
    };
    for agent_id in &preset.agent_ids {
        let svc = agent_service(cfg, agent_id, &default_engine, 8);
        resolved.insert(svc.name.clone(), svc);
    }
    Ok(resolved)
}
