//! Catálogo de serviços e presets apontando para os binários Rust atuais.
//! Paridade comportamental com `service_catalog.py` (build_command, presets,
//! agentes gerados), com comandos atualizados: nada de `python -m`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::PanelConfig;

/// Valor de override de argumento de comando.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OverrideValue {
    Bool(bool),
    Int(i64),
    Text(String),
}

impl OverrideValue {
    fn as_flag_value(&self) -> String {
        match self {
            OverrideValue::Bool(b) => b.to_string(),
            OverrideValue::Int(i) => i.to_string(),
            OverrideValue::Text(s) => s.clone(),
        }
    }
}

/// Descrição de um serviço gerenciável (ServiceDefinition do Python).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceDefinition {
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub category: String,
    pub command: Vec<String>,
    pub cwd: PathBuf,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub auto_restart: bool,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub overridable_args: BTreeMap<String, OverrideValue>,
}

impl ServiceDefinition {
    /// Monta o comando final (service_catalog.py:36-56): flag existente tem o
    /// valor substituído; booleano adiciona/remove a flag; demais são anexados.
    pub fn build_command(&self, overrides: &BTreeMap<String, OverrideValue>) -> Vec<String> {
        let mut cmd = self.command.clone();
        for (key, value) in overrides {
            let flag = format!("--{}", key.replace('_', "-"));
            if let OverrideValue::Bool(on) = value {
                if *on {
                    if !cmd.iter().any(|a| a == &flag) {
                        cmd.push(flag);
                    }
                } else {
                    cmd.retain(|a| a != &flag);
                }
                continue;
            }
            let text = value.as_flag_value();
            if let Some(idx) = cmd.iter().position(|a| a == &flag) {
                if idx + 1 < cmd.len() {
                    cmd[idx + 1] = text;
                } else {
                    cmd.push(text);
                }
            } else {
                cmd.push(flag);
                cmd.push(text);
            }
        }
        cmd
    }
}

/// Conjunto nomeado de serviços (Preset do Python).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Serviços singleton do catálogo.
    pub services: Vec<String>,
    /// Agentes dinâmicos adicionais (agent_id prefixados).
    #[serde(default)]
    pub agent_ids: Vec<String>,
}

fn bin(name: &str, env_key: &str) -> String {
    if let Ok(explicit) = std::env::var(env_key) {
        if !explicit.trim().is_empty() {
            return explicit;
        }
    }
    let exe_name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            let sibling = dir.join(&exe_name);
            if sibling.is_file() {
                return sibling.display().to_string();
            }
        }
    }
    exe_name
}

fn rust_cwd(cfg: &PanelConfig) -> PathBuf {
    cfg.rust_workspace_root()
}

fn orchestrator(cfg: &PanelConfig) -> ServiceDefinition {
    ServiceDefinition {
        name: "orchestrator".into(),
        display_name: "Orchestrator (Rust)".into(),
        description: "Monitor/reaper data-centric DDS (HRW + Ownership::Exclusive + GC).".into(),
        category: "core".into(),
        command: vec![
            bin("orchestrator", "CP_ORCHESTRATOR_BIN"),
            "--dds-domain".into(),
            cfg.default_dds_domain.to_string(),
        ],
        cwd: rust_cwd(cfg),
        env: BTreeMap::new(),
        auto_restart: false,
        depends_on: vec![],
        tags: vec!["dds".into(), "core".into(), "rust".into()],
        overridable_args: BTreeMap::from([
            (
                "dds_domain".into(),
                OverrideValue::Int(cfg.default_dds_domain as i64),
            ),
            ("enable_agent_selection".into(), OverrideValue::Bool(false)),
        ]),
    }
}

fn studio_node(cfg: &PanelConfig) -> ServiceDefinition {
    ServiceDefinition {
        name: "studio_node".into(),
        display_name: "Studio Node".into(),
        description: "No administrativo do Studio (HTTP :4317 + presenca DDS).".into(),
        category: "support".into(),
        command: vec![bin("studio-noded", "CP_STUDIO_NODE_BIN")],
        cwd: rust_cwd(cfg),
        env: BTreeMap::new(),
        auto_restart: false,
        depends_on: vec![],
        tags: vec!["studio".into(), "support".into()],
        overridable_args: BTreeMap::new(),
    }
}

fn submit_daemon(cfg: &PanelConfig) -> ServiceDefinition {
    ServiceDefinition {
        name: "submit_daemon".into(),
        display_name: "Submit Daemon (Persistente)".into(),
        description: "Daemon DDS persistente com participante pre-aquecido (submissao <1ms)."
            .into(),
        category: "core".into(),
        command: vec![
            bin("submit-daemon", "CP_SUBMIT_DAEMON_BIN"),
            "--dds-domain".into(),
            cfg.default_dds_domain.to_string(),
        ],
        cwd: rust_cwd(cfg),
        env: BTreeMap::new(),
        auto_restart: false,
        depends_on: vec!["orchestrator".into()],
        tags: vec!["dds".into(), "client".into(), "rust".into()],
        overridable_args: BTreeMap::from([(
            "dds_domain".into(),
            OverrideValue::Int(cfg.default_dds_domain as i64),
        )]),
    }
}

fn workflow_engine(cfg: &PanelConfig) -> ServiceDefinition {
    ServiceDefinition {
        name: "workflow_engine".into(),
        display_name: "Workflow Engine (wf-run)".into(),
        description: "Executor DAG e sequencial A->B->C sobre o barramento DDS.".into(),
        category: "orchestration".into(),
        command: vec![
            bin("wf-run", "CP_WF_RUN_BIN"),
            "--dds-domain".into(),
            cfg.default_dds_domain.to_string(),
        ],
        cwd: rust_cwd(cfg),
        env: BTreeMap::new(),
        auto_restart: false,
        depends_on: vec!["orchestrator".into()],
        tags: vec!["dds".into(), "workflow".into(), "rust".into()],
        overridable_args: BTreeMap::from([(
            "dds_domain".into(),
            OverrideValue::Int(cfg.default_dds_domain as i64),
        )]),
    }
}

fn det_responder(cfg: &PanelConfig) -> ServiceDefinition {
    ServiceDefinition {
        name: "det_responder".into(),
        display_name: "Deterministic Responder".into(),
        description:
            "Respondedor deterministico DDS para validacao funcional e benchmarks sem custo cloud."
                .into(),
        category: "benchmark".into(),
        command: vec![
            bin("det-responder", "CP_DET_RESPONDER_BIN"),
            "--dds-domain".into(),
            cfg.default_dds_domain.to_string(),
        ],
        cwd: rust_cwd(cfg),
        env: BTreeMap::new(),
        auto_restart: false,
        depends_on: vec![],
        tags: vec!["dds".into(), "benchmark".into(), "rust".into()],
        overridable_args: BTreeMap::from([(
            "dds_domain".into(),
            OverrideValue::Int(cfg.default_dds_domain as i64),
        )]),
    }
}

fn llm_gateway(cfg: &PanelConfig) -> ServiceDefinition {
    ServiceDefinition {
        name: "llm_gateway".into(),
        display_name: "LLM Gateway (Cloud DDS)".into(),
        description:
            "Fronteira DDS -> provedores cloud (OpenRouter) com governanca fail-closed e ledger."
                .into(),
        category: "cloud_inference".into(),
        command: vec![
            bin("llm-gateway", "CP_LLM_GATEWAY_BIN"),
            "--dds-domain".into(),
            cfg.default_dds_domain.to_string(),
        ],
        cwd: cfg.project_root.join("src/rust"),
        env: BTreeMap::new(),
        auto_restart: false,
        depends_on: vec!["policy_engine".into()],
        tags: vec!["dds".into(), "cloud".into(), "rust".into()],
        overridable_args: BTreeMap::from([(
            "dds_domain".into(),
            OverrideValue::Int(cfg.default_dds_domain as i64),
        )]),
    }
}

fn policy_engine(cfg: &PanelConfig) -> ServiceDefinition {
    ServiceDefinition {
        name: "policy_engine".into(),
        display_name: "Policy Engine (Governance)".into(),
        description: "Motor de politicas deny-by-default distribuido via Security.PolicySnapshot."
            .into(),
        category: "governance".into(),
        command: vec![
            bin("policy-engine", "CP_POLICY_ENGINE_BIN"),
            "--dds-domain".into(),
            cfg.default_dds_domain.to_string(),
        ],
        cwd: cfg.project_root.join("src/rust"),
        env: BTreeMap::new(),
        auto_restart: false,
        depends_on: vec![],
        tags: vec!["dds".into(), "governance".into(), "rust".into()],
        overridable_args: BTreeMap::from([(
            "dds_domain".into(),
            OverrideValue::Int(cfg.default_dds_domain as i64),
        )]),
    }
}

fn mcp_gateway(cfg: &PanelConfig) -> ServiceDefinition {
    ServiceDefinition {
        name: "mcp_gateway".into(),
        display_name: "MCP Gateway (Tools)".into(),
        description:
            "Cliente MCP (JSON-RPC stdio) sobre ToolCall.Request com politica fail-closed.".into(),
        category: "tools".into(),
        command: vec![
            bin("mcp-gateway", "CP_MCP_GATEWAY_BIN"),
            "--dds-domain".into(),
            cfg.default_dds_domain.to_string(),
        ],
        cwd: cfg.project_root.join("src/rust"),
        env: BTreeMap::new(),
        auto_restart: false,
        depends_on: vec!["policy_engine".into()],
        tags: vec!["dds".into(), "mcp".into(), "rust".into()],
        overridable_args: BTreeMap::from([(
            "dds_domain".into(),
            OverrideValue::Int(cfg.default_dds_domain as i64),
        )]),
    }
}

fn observability(cfg: &PanelConfig) -> ServiceDefinition {
    ServiceDefinition {
        name: "observability".into(),
        display_name: "Observability Collector".into(),
        description: "Coletor distribuido de Execution.Trace e QoS.* em JSONL.".into(),
        category: "observability".into(),
        command: vec![
            bin("observability", "CP_OBSERVABILITY_BIN"),
            "--dds-domain".into(),
            cfg.default_dds_domain.to_string(),
        ],
        cwd: cfg.project_root.join("src/rust"),
        env: BTreeMap::new(),
        auto_restart: false,
        depends_on: vec![],
        tags: vec!["dds".into(), "observability".into(), "rust".into()],
        overridable_args: BTreeMap::from([(
            "dds_domain".into(),
            OverrideValue::Int(cfg.default_dds_domain as i64),
        )]),
    }
}

/// Um agente Rust (`agent_<id>`), equivalente a `_agent_service` atualizado.
pub fn agent_service(
    cfg: &PanelConfig,
    agent_id: &str,
    engine: &str,
    slots: i64,
) -> ServiceDefinition {
    agent_service_with_model(cfg, agent_id, engine, slots, None)
}

/// Um agente Rust com modelo opcional do catálogo Cloud M1.
pub fn agent_service_with_model(
    cfg: &PanelConfig,
    agent_id: &str,
    engine: &str,
    slots: i64,
    model: Option<&str>,
) -> ServiceDefinition {
    let mut command = vec![
        bin("agent", "CP_AGENT_BIN"),
        "--engine".into(),
        engine.into(),
        "--dds-domain".into(),
        cfg.default_dds_domain.to_string(),
        "--agent-id".into(),
        agent_id.into(),
        "--slots".into(),
        slots.to_string(),
    ];
    if let Some(m) = model.map(str::trim).filter(|m| !m.is_empty()) {
        command.push("--model".into());
        command.push(m.into());
    }
    ServiceDefinition {
        name: format!("agent_{agent_id}"),
        display_name: format!("Agent {agent_id}"),
        description: match model.map(str::trim).filter(|m| !m.is_empty()) {
            Some(m) => format!("Agente Rust (engine={engine}, slots={slots}, model={m})."),
            None => format!("Agente Rust (engine={engine}, slots={slots})."),
        },
        category: "agent".into(),
        command,
        cwd: rust_cwd(cfg),
        env: BTreeMap::new(),
        auto_restart: false,
        depends_on: vec!["orchestrator".into()],
        tags: vec!["dds".into(), "agent".into(), "rust".into()],
        overridable_args: BTreeMap::from([
            (
                "dds_domain".into(),
                OverrideValue::Int(cfg.default_dds_domain as i64),
            ),
            ("slots".into(), OverrideValue::Int(slots)),
        ]),
    }
}

/// Catálogo base de serviços singleton (arquitetura cloud-native DDS-first).
pub fn get_service_catalog(cfg: &PanelConfig) -> BTreeMap<String, ServiceDefinition> {
    let mut map = BTreeMap::new();
    for svc in [
        orchestrator(cfg),
        policy_engine(cfg),
        llm_gateway(cfg),
        mcp_gateway(cfg),
        observability(cfg),
        studio_node(cfg),
        submit_daemon(cfg),
        workflow_engine(cfg),
        det_responder(cfg),
    ] {
        map.insert(svc.name.clone(), svc);
    }
    map
}

/// Gera `count` agentes numerados `agent-<host>-N` (paridade com Python).
pub fn get_agent_services(
    cfg: &PanelConfig,
    count: usize,
    engine: &str,
    slots: i64,
) -> BTreeMap<String, ServiceDefinition> {
    get_agent_services_with_model(cfg, count, engine, slots, None)
}

/// Gera `count` agentes numerados `agent-<host>-N` com modelo opcional.
pub fn get_agent_services_with_model(
    cfg: &PanelConfig,
    count: usize,
    engine: &str,
    slots: i64,
    model: Option<&str>,
) -> BTreeMap<String, ServiceDefinition> {
    let host = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "local".into());
    let mut map = BTreeMap::new();
    for i in 1..=count {
        let svc = agent_service_with_model(cfg, &format!("agent-{host}-{i}"), engine, slots, model);
        map.insert(svc.name.clone(), svc);
    }
    map
}
