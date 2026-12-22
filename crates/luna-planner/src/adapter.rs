//! Adaptador sincrono para a trait Planner do engine (B3, sem ciclo).
//!
//! O engine chama `Planner::plan(&PlanRequest)` de dentro do runtime tokio;
//! o backend e assincrono. O adaptador resolve isso com uma thread dedicada e
//! um runtime current_thread (mesmo padrao de planner_http.rs — block_on no
//! reactor panica).
//!
//! Como o engine ainda nao entrega as diretivas ao planner (B3.2 pendente), o
//! adaptador le o Workflow.Request canonico de um mapa preenchido pelo
//! luna-run a partir do topico Workflow.Request v2. Sem request canonico o
//! adaptador FALHA (fail-closed): sem diretivas nao ha autoridade de QoS,
//! modo, paralelismo ou aprovacao.

use crate::backend::{PlannerBackend, PlannerInput};
use crate::compiler::{compile, CompileInput, CompiledPlan};
use crate::prompt::{prompt_hash, AgentEntry, Limits, RuntimeContext, ToolEntry};
use crate::request::{AdminPolicy, WorkflowRequest};
use crate::wire::{to_intent, FRONTIER_CATALOG_REVISION};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use workflow_engine::dag::PlanCandidate;
use workflow_engine::engine::{ApprovalGate, PlanRequest, Planner};

/// Configuracao do adaptador.
#[derive(Debug, Clone)]
pub struct AdapterConfig {
    pub agents: Vec<AgentEntry>,
    pub tools: Vec<ToolEntry>,
    pub limits: Limits,
    pub policy: AdminPolicy,
    pub policy_version: String,
    pub policy_hash: String,
    pub catalog_hash: String,
}

impl Default for AdapterConfig {
    fn default() -> Self {
        Self {
            agents: vec![],
            tools: vec![],
            limits: Limits::default(),
            policy: AdminPolicy::default(),
            policy_version: "frontier-dag-policy.v1".to_string(),
            policy_hash: "provisional-f4".to_string(),
            catalog_hash: "provisional".to_string(),
        }
    }
}

/// Adaptador Luna -> Planner (sincrono).
pub struct LunaPlannerAdapter {
    backend: Arc<dyn PlannerBackend>,
    cfg: AdapterConfig,
    requests: Arc<Mutex<HashMap<String, WorkflowRequest>>>,
    compiled: Arc<Mutex<HashMap<String, CompiledPlan>>>,
    now_ns: Arc<dyn Fn() -> u64 + Send + Sync>,
    planner_model: String,
}

impl LunaPlannerAdapter {
    pub fn new(backend: Arc<dyn PlannerBackend>, cfg: AdapterConfig) -> Self {
        let model = backend.model_id();
        Self {
            backend,
            cfg,
            requests: Arc::new(Mutex::new(HashMap::new())),
            compiled: Arc::new(Mutex::new(HashMap::new())),
            now_ns: Arc::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0)
            }),
            planner_model: model,
        }
    }

    /// Handle para o luna-run preencher com o Workflow.Request v2.
    pub fn requests_handle(&self) -> Arc<Mutex<HashMap<String, WorkflowRequest>>> {
        self.requests.clone()
    }

    /// Handle para recuperar o plano compilado (PlanMeta/plan_hash/auditoria).
    pub fn compiled_handle(&self) -> Arc<Mutex<HashMap<String, CompiledPlan>>> {
        self.compiled.clone()
    }

    /// Chama o backend assincrono numa thread dedicada com runtime
    /// current_thread (block_on no reactor panica).
    fn propose_blocking(
        backend: Arc<dyn PlannerBackend>,
        input: PlannerInput,
    ) -> Result<crate::backend::PlannerOutcome, String> {
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("runtime: {e}"))?;
            rt.block_on(backend.propose(&input))
                .map_err(|e| format!("planner: {e}"))
        })
        .join()
        .map_err(|_| "thread do planner panicou".to_string())?
    }
}

impl Planner for LunaPlannerAdapter {
    fn plan(&self, input: &PlanRequest) -> Result<PlanCandidate, String> {
        let request = self
            .requests
            .lock()
            .map_err(|_| "mapa de requests envenenado".to_string())?
            .get(&input.workflow_id)
            .cloned()
            .ok_or_else(|| {
                format!(
                    "sem Workflow.Request canonico para o workflow {} (fail-closed)",
                    input.workflow_id
                )
            })?;

        let ctx = RuntimeContext {
            workflow_request: request.clone(),
            agents: self.cfg.agents.clone(),
            tools: self.cfg.tools.clone(),
            resources: vec!["text".into(), "json".into(), "artifact_ref".into()],
            limits: self.cfg.limits,
            policy_version: self.cfg.policy_version.clone(),
            policy_hash: self.cfg.policy_hash.clone(),
            catalog_hash: self.cfg.catalog_hash.clone(),
        };
        let planner_input = PlannerInput::from_context(&ctx);

        let outcome = Self::propose_blocking(self.backend.clone(), planner_input)?;

        let now = (self.now_ns)();
        let intent = to_intent(&request, &self.cfg.policy, now);
        let compiled = compile(&CompileInput {
            proposal: &outcome.proposal,
            request: &request,
            policy: &self.cfg.policy,
            intent: &intent,
            workflow_id: input.workflow_id.clone(),
            plan_revision: 1,
            catalog_revision: FRONTIER_CATALOG_REVISION,
            planner_model: self.planner_model.clone(),
            planner_tokens: outcome.output_tokens,
            prompt_hash: prompt_hash(),
            policy_hash: self.cfg.policy_hash.clone(),
            catalog_hash: self.cfg.catalog_hash.clone(),
            policy_version: self.cfg.policy_version.clone(),
            now_ns: now,
        })
        .map_err(|e| format!("compilador: {e}"))?;

        let candidate = compiled.candidate.clone();
        self.compiled
            .lock()
            .map_err(|_| "mapa de planos envenenado".to_string())?
            .insert(input.workflow_id.clone(), compiled);
        Ok(candidate)
    }

    /// B3.10: a diretiva de aprovação vem do request canônico.
    fn approval_gate(&self, workflow_id: &str) -> ApprovalGate {
        let approval = self
            .requests
            .lock()
            .ok()
            .and_then(|m| m.get(workflow_id).map(|r| r.directives.approval));
        match approval {
            Some(crate::tags::Approval::PlanOnly) => ApprovalGate::PlanOnly,
            _ => ApprovalGate::None,
        }
    }
}
