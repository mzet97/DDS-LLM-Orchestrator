//! Painel "Workflow": cadeia sequencial A→B→C real pelo data space
//! (`wf-run` dentro da GUI — T-890-07, G-25/26).
//!
//! Máquina de estado pura compilável SEM a feature `dds` (testável): o
//! worker é uma closure `FnOnce(Sender<WorkflowEvent>)` despachada para
//! thread de trabalho (padrão `models.rs`/`launch.rs`/T-820-19 — a thread de
//! UI nunca bloqueia). Com `dds`, a view injeta o corredor DDS que replica
//! o `run_seq` do `wf-run`: mesmos prompts congelados
//! (`client::wf_assembly::SEQ_PROMPTS`), mesma montagem, estágios reais
//! reivindicados por agentes.

use serde::{Deserialize, Serialize};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

/// Resultado de um estágio concluído (espelha o `StageRec` do `wf-run`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageOut {
    pub stage: String,
    pub task_id: String,
    pub latency_ms: u64,
    /// Conteúdo truncado para exibição (a íntegra fica no fio/registro).
    pub preview: String,
}

/// Evento do worker para a UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowEvent {
    Stage(StageOut),
    Done {
        total_ms: u64,
        error: Option<String>,
    },
}

/// Configuração do fluxo exibida no formulário.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowConfig {
    pub domain: u32,
    pub entry: String,
    pub model: String,
    /// Perfil de QoS escolhido pelo chamador (nunca inferido por IA).
    pub qos_profile: String,
    pub timeout_ms: u64,
}

impl WorkflowConfig {
    /// Mapeia o perfil de QoS escolhido pelo chamador (ADR-01) para
    /// `(priority, stream)` da Task DDS.
    #[must_use]
    pub fn qos_task_params(&self) -> (i32, bool) {
        match self.qos_profile.as_str() {
            "Critical" => (9, false),
            "Failover" => (8, false),
            "StreamLike" => (6, true),
            "LowCost" => (2, false),
            _ => (5, false),
        }
    }
}

impl Default for WorkflowConfig {
    fn default() -> Self {
        Self {
            domain: std::env::var("STUDIO_DDS_DOMAIN")
                .ok()
                .and_then(|d| d.trim().parse().ok())
                .unwrap_or(170), // laboratório (T-890-03: mesmo default da descoberta)
            entry: std::env::var("STUDIO_WF_ENTRY").unwrap_or_default(),
            model: std::env::var("STUDIO_WF_MODEL")
                .ok()
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| String::from("deepseek/deepseek-v4.1-flash-1017")),
            qos_profile: String::from("Balanced"),
            timeout_ms: 120_000,
        }
    }
}

/// Estado do painel (thread-safe via mpsc — mesmo padrão do resto da GUI).
#[derive(Default)]
pub struct WorkflowState {
    pub config: WorkflowConfig,
    pub busy: bool,
    /// Estágios concluídos do fluxo corrente/último.
    pub stages: Vec<StageOut>,
    pub total_ms: Option<u64>,
    pub error: Option<String>,
    pub last_workflow_id: u64,
    /// Opt-in via `STUDIO_WF_AUTORUN=1` (capturas automatizadas de verificação).
    pub autorun_pending: bool,
    rx: Option<Receiver<WorkflowEvent>>,
}

impl WorkflowState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            autorun_pending: std::env::var("STUDIO_WF_AUTORUN").is_ok_and(|v| v == "1"),
            ..Self::default()
        }
    }

    /// Despacha o fluxo para a thread de trabalho. `runner` recebe o canal e
    /// DEVE enviar `Stage` por estágio concluído e `Done` ao terminar.
    pub fn start<F>(&mut self, runner: F)
    where
        F: FnOnce(u64, Sender<WorkflowEvent>) + Send + 'static,
    {
        if self.busy {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.last_workflow_id += 1;
        let id = self.last_workflow_id;
        self.busy = true;
        self.stages.clear();
        self.total_ms = None;
        self.error = None;
        thread::spawn(move || runner(id, tx));
        self.rx = Some(rx);
    }

    /// Drena os eventos do worker (chamar por frame).
    pub fn poll(&mut self) {
        let mut done = false;
        let Some(rx) = &self.rx else {
            return;
        };
        loop {
            match rx.try_recv() {
                Ok(WorkflowEvent::Stage(stage)) => self.stages.push(stage),
                Ok(WorkflowEvent::Done { total_ms, error }) => {
                    self.total_ms = Some(total_ms);
                    self.error = error;
                    self.busy = false;
                    done = true;
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    // worker morreu sem Done: libera a UI com o erro explícito
                    if self.busy {
                        self.busy = false;
                        self.error = Some(String::from("worker do workflow terminou sem Done"));
                    }
                    done = true;
                    break;
                }
            }
        }
        if done {
            self.rx = None;
        }
    }

    /// Observa um evento (mesma transição do `poll`, testável sem thread).
    pub fn observe(&mut self, event: WorkflowEvent) {
        match event {
            WorkflowEvent::Stage(stage) => self.stages.push(stage),
            WorkflowEvent::Done { total_ms, error } => {
                self.total_ms = Some(total_ms);
                self.error = error;
                self.busy = false;
            }
        }
    }

    /// Trunca conteúdo para a célula da tabela (limiar de exibição).
    #[must_use]
    pub fn preview(content: &str, max_chars: usize) -> String {
        let flattened = content.replace(['\n', '\r'], " ");
        if flattened.chars().count() <= max_chars {
            flattened
        } else {
            let cut: String = flattened.chars().take(max_chars).collect();
            format!("{cut}…")
        }
    }
}

#[cfg(test)]
mod tests;
