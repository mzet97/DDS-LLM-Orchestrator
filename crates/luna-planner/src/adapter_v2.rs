//! Adaptador v2 (caminho ativo cloud-only): Luna via OpenRouter + tier por nó.
//!
//! Mesmo padrão do adaptador v1 (thread dedicada + runtime current_thread,
//! porque o engine chama `Planner::plan` de dentro do runtime tokio), mas
//! sobre o contrato v2:
//! - `workflow-request.v2` (tier do usuário, imutável para o modelo);
//! - `plan-proposal.v2` (tier proposto pelo Luna por nó LLM);
//! - compilador v2, que resolve o modelo de cada nó pelo CATÁLOGO — o texto
//!   do LLM nunca escolhe modelo, e tier não é QoS.
//!
//! Fail-closed: sem request canônico, privacy local_only, política de QoS
//! violada, erro do gateway, proposta inválida ou compilação recusada viram
//! erro tipado — nunca um plano inventado nem fallback para outro modelo.

use crate::backend_openrouter::{PlannerBackendV2, PlannerInputV2, PlannerOutcomeV2};
use crate::compiler_v2::{compile_v2, CompileV2Error, CompileV2Input, CompiledPlanV2};
use crate::prompt::{AgentEntry, Limits, RuntimeContext, ToolEntry};
use crate::prompt_v2::{prompt_v2_hash, SYSTEM_PROMPT_V2};
use crate::proposal_v2::ProposalStatus;
use crate::request::{AdminPolicy, WorkflowRequest};
use crate::request_v2::{TierChoice, WorkflowRequestV2};
use crate::wire::to_intent;
use openrouter::ModelCatalog;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use workflow_engine::dag::PlanCandidate;
use workflow_engine::engine::{ApprovalGate, PlanRequest, Planner, PlannerCallInfo};

/// Configuração do adaptador v2 (o catálogo é obrigatório: sem catálogo não
/// há como resolver tier -> modelo, e o plano não pode ser compilado).
#[derive(Debug, Clone)]
pub struct AdapterConfigV2 {
    pub agents: Vec<AgentEntry>,
    pub tools: Vec<ToolEntry>,
    pub limits: Limits,
    pub policy: AdminPolicy,
    pub policy_version: String,
    pub policy_hash: String,
    pub catalog: ModelCatalog,
}

impl AdapterConfigV2 {
    pub fn with_catalog(catalog: ModelCatalog) -> Self {
        Self {
            agents: vec![],
            tools: vec![],
            limits: Limits::default(),
            policy: AdminPolicy::default(),
            policy_version: "frontier-dag-policy.v2".to_string(),
            policy_hash: "provisional-f4".to_string(),
            catalog,
        }
    }
}

/// Diagnóstico estruturado de uma proposta não-`ready` (Rejected / NeedsClarification).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RejectedProposalInfo {
    pub status: ProposalStatus,
    pub summary: String,
    pub questions: Vec<String>,
    pub generation_id: String,
}

/// Adaptador Luna v2 -> Planner (síncrono).
pub struct LunaPlannerAdapterV2 {
    backend: Arc<dyn PlannerBackendV2>,
    cfg: AdapterConfigV2,
    requests: Arc<Mutex<HashMap<String, WorkflowRequest>>>,
    tiers: Arc<Mutex<HashMap<String, TierChoice>>>,
    compiled: Arc<Mutex<HashMap<String, CompiledPlanV2>>>,
    calls: Arc<Mutex<HashMap<String, PlannerCallInfo>>>,
    rejections: Arc<Mutex<HashMap<String, RejectedProposalInfo>>>,
    now_ns: Arc<dyn Fn() -> u64 + Send + Sync>,
    planner_model: String,
}

impl LunaPlannerAdapterV2 {
    pub fn new(backend: Arc<dyn PlannerBackendV2>, cfg: AdapterConfigV2) -> Self {
        let model = backend.model_id();
        Self {
            backend,
            cfg,
            requests: Arc::new(Mutex::new(HashMap::new())),
            tiers: Arc::new(Mutex::new(HashMap::new())),
            compiled: Arc::new(Mutex::new(HashMap::new())),
            calls: Arc::new(Mutex::new(HashMap::new())),
            rejections: Arc::new(Mutex::new(HashMap::new())),
            now_ns: Arc::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0)
            }),
            planner_model: model,
        }
    }

    /// Handle para o luna-run preencher com o request canônico (v1).
    pub fn requests_handle(&self) -> Arc<Mutex<HashMap<String, WorkflowRequest>>> {
        self.requests.clone()
    }

    /// Handle para o tier do usuário por workflow (imutável para o modelo).
    pub fn tiers_handle(&self) -> Arc<Mutex<HashMap<String, TierChoice>>> {
        self.tiers.clone()
    }

    /// Handle para recuperar o plano compilado (ExecutionPlan v2 + plan_hash).
    pub fn compiled_handle(&self) -> Arc<Mutex<HashMap<String, CompiledPlanV2>>> {
        self.compiled.clone()
    }

    /// Handle para inspecionar diagnósticos de propostas recusadas ou pendentes de clarificação.
    pub fn rejections_handle(&self) -> Arc<Mutex<HashMap<String, RejectedProposalInfo>>> {
        self.rejections.clone()
    }

    /// Chama o backend assíncrono numa thread dedicada com runtime
    /// current_thread (block_on no reactor panica).
    fn propose_blocking(
        backend: Arc<dyn PlannerBackendV2>,
        input: PlannerInputV2,
    ) -> Result<PlannerOutcomeV2, String> {
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("runtime: {e}"))?;
            rt.block_on(backend.propose_v2(&input))
                .map_err(|e| format!("planner v2: {e}"))
        })
        .join()
        .map_err(|_| "thread do planner panicou".to_string())?
    }
}

impl Planner for LunaPlannerAdapterV2 {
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
        let tier = self
            .tiers
            .lock()
            .map_err(|_| "mapa de tiers envenenado".to_string())?
            .get(&input.workflow_id)
            .copied()
            .unwrap_or(TierChoice::Auto);

        // Gates de política ANTES de qualquer chamada externa (inclusive o
        // planejamento pago): cloud-only e política administrativa de QoS.
        let request_v2 = WorkflowRequestV2::from_v1(&request).with_tier(tier);
        request_v2
            .check_cloud_only()
            .map_err(|e| format!("politica cloud-only: {e}"))?;
        request_v2
            .check_policy(&self.cfg.policy)
            .map_err(|e| format!("politica admin: {e}"))?;

        let ctx = RuntimeContext {
            workflow_request: request.clone(),
            agents: self.cfg.agents.clone(),
            tools: self.cfg.tools.clone(),
            resources: vec!["text".into(), "json".into(), "artifact_ref".into()],
            limits: self.cfg.limits,
            policy_version: self.cfg.policy_version.clone(),
            policy_hash: self.cfg.policy_hash.clone(),
            catalog_hash: self.cfg.catalog.hash(),
        };
        let planner_input = PlannerInputV2::from_context(&ctx, SYSTEM_PROMPT_V2);

        let outcome = Self::propose_blocking(self.backend.clone(), planner_input)?;

        // M8: registra telemetria da chamada ANTES da compilação para não perder
        // tokens/custo/generation_id quando a proposta volta Rejected/NeedsClarification.
        if let Ok(mut calls) = self.calls.lock() {
            calls.insert(
                input.workflow_id.clone(),
                PlannerCallInfo {
                    planner_id: self.planner_model.clone(),
                    planner_revision: prompt_v2_hash(),
                    tokens: outcome.output_tokens,
                    cost_microusd: outcome.cost_microusd,
                    latency_ms: outcome.latency_ms,
                    generation_id: outcome.generation_id.clone(),
                },
            );
        }

        let now = (self.now_ns)();
        let intent = to_intent(&request, &self.cfg.policy, now);
        let compiled = compile_v2(&CompileV2Input {
            proposal: &outcome.proposal,
            request: &request,
            policy: &self.cfg.policy,
            intent: &intent,
            catalog: &self.cfg.catalog,
            workflow_id: input.workflow_id.clone(),
            plan_revision: 1,
            planner_model: self.planner_model.clone(),
            planner_tokens: outcome.output_tokens,
            prompt_hash: prompt_v2_hash(),
            policy_version: self.cfg.policy_version.clone(),
            policy_hash: self.cfg.policy_hash.clone(),
            now_ns: now,
            user_tier: tier.fixed(),
        })
        .map_err(|e| {
            if let CompileV2Error::NotReady(status) = e {
                if let Ok(mut rej) = self.rejections.lock() {
                    rej.insert(
                        input.workflow_id.clone(),
                        RejectedProposalInfo {
                            status,
                            summary: outcome.proposal.summary.clone(),
                            questions: outcome.proposal.questions.clone(),
                            generation_id: outcome.generation_id.clone(),
                        },
                    );
                }
                return format!(
                    "compilador v2: {e} | summary={:?} | questions={:?} | generation_id={}",
                    outcome.proposal.summary, outcome.proposal.questions, outcome.generation_id
                );
            }
            format!("compilador v2: {e}")
        })?;

        let candidate = compiled.candidate.clone();
        if let Ok(mut calls) = self.calls.lock() {
            calls.insert(
                input.workflow_id.clone(),
                PlannerCallInfo {
                    planner_id: candidate.planner_id.clone(),
                    planner_revision: candidate.planner_revision.clone(),
                    tokens: outcome.output_tokens,
                    cost_microusd: outcome.cost_microusd,
                    latency_ms: outcome.latency_ms,
                    generation_id: outcome.generation_id.clone(),
                },
            );
        }
        self.compiled
            .lock()
            .map_err(|_| "mapa de planos envenenado".to_string())?
            .insert(input.workflow_id.clone(), compiled);
        Ok(candidate)
    }

    /// M8: telemetria da chamada ao planejador.
    fn planner_call_info(&self, workflow_id: &str) -> Option<PlannerCallInfo> {
        self.calls
            .lock()
            .ok()
            .and_then(|m| m.get(workflow_id).cloned())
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
