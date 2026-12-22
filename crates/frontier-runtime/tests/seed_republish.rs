#![cfg(feature = "dds")]

//! Republicação da semente até a admissão (achado do piloto cloud 2026-12-09).
//!
//! Os tópicos da fase 900 são `KeepLast(1)` sem `DurabilityService`: uma
//! amostra publicada antes de o reader parear é perdida. O runtime republica
//! pedido + intenção + decisão DENTRO do laço principal até o journal registrar
//! a chamada ao planner. Aqui a perda é simulada descartando as primeiras
//! escritas de `Workflow.Intent` e `Routing.Decision`.
//!
//! Backends in-memory; nenhum agente, nenhuma chamada de rede e nenhum gasto.

use dds_contract::workflow::dds_llm_workflow_v1::{
    AgentCapabilities, RoutingDecision, WorkflowIntent, WorkflowPlan, WorkflowState,
};
use dds_dataspace::in_memory::InMemoryDataSpace;
use dds_dataspace::workflow_space::{
    InMemoryWorkflowSpace, WorkflowSpaceApi, WorkflowSpaceError, WorkflowSpaceLimits,
};
use dds_dataspace::workflow_space_v2::{InMemoryWorkflowSpaceV2, WorkflowSpaceV2Limits};
use dds_dataspace::workflow_space_v3::{InMemoryWorkflowSpaceV3, WorkflowSpaceV3Limits};
use frontier_runtime::{run_frontier, FrontierRunConfig, FrontierSeed, PlannerKind};
use futures::Stream;
use luna_planner::proposal_v2::PlanProposalV2;
use luna_planner::request::{build_request, AdminPolicy};
use luna_planner::request_v2::TierChoice;
use luna_planner::tags::parse;
use luna_planner::wire::{
    tag_decision, to_intent, to_v2_request, workflow_id_for, CALIBRATION_REVISION,
};
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use workflow_engine::journal::Journal;

const PROPOSAL_V2: &str = r#"{
  "schema_version": "plan-proposal.v2",
  "status": "ready",
  "summary": "auditar e consolidar",
  "questions": [],
  "nodes": [
    {"node_id":"audit","title":"Auditar","instruction":"Audite estaticamente.",
     "action":"llm","capability":"analysis","tool_id":null,"depends_on":[],
     "input_refs":[{"name":"pedido","source":"user","node_id":null,"output_key":"intent"}],
     "outputs":[{"key":"findings","type":"json"}],
     "difficulty_tier":"advanced","tier_rationale":"analise multietapa"},
    {"node_id":"report","title":"Relatorio","instruction":"Consolide em Markdown.",
     "action":"llm","capability":"summarization","tool_id":null,"depends_on":["audit"],
     "input_refs":[{"name":"achados","source":"node","node_id":"audit","output_key":"findings"}],
     "outputs":[{"key":"report","type":"text"}],
     "difficulty_tier":"low","tier_rationale":null}
  ],
  "final_node_id": "report"
}"#;

fn journal_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("frontier-seed-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("epoch")
        .as_nanos() as u64
}

/// Espaço v1 que DESCARTA as primeiras escritas de intenção/decisão — o
/// equivalente in-memory de uma amostra publicada antes de o reader parear.
struct LossyWorkflowSpace {
    inner: Arc<InMemoryWorkflowSpace>,
    drop_intents: AtomicUsize,
    drop_decisions: AtomicUsize,
}

impl LossyWorkflowSpace {
    fn new(inner: Arc<InMemoryWorkflowSpace>, drop_intents: usize, drop_decisions: usize) -> Self {
        Self {
            inner,
            drop_intents: AtomicUsize::new(drop_intents),
            drop_decisions: AtomicUsize::new(drop_decisions),
        }
    }
}

#[async_trait::async_trait]
impl WorkflowSpaceApi for LossyWorkflowSpace {
    async fn write_intent(&self, intent: WorkflowIntent) -> Result<(), WorkflowSpaceError> {
        if self.drop_intents.load(Ordering::SeqCst) > 0 {
            self.drop_intents.fetch_sub(1, Ordering::SeqCst);
            return Ok(()); // amostra perdida (reader ainda não pareado)
        }
        self.inner.write_intent(intent).await
    }
    async fn read_intent(
        &self,
        request_id: &str,
    ) -> Result<Option<Arc<WorkflowIntent>>, WorkflowSpaceError> {
        self.inner.read_intent(request_id).await
    }
    fn subscribe_intents(&self) -> Pin<Box<dyn Stream<Item = Arc<WorkflowIntent>> + Send>> {
        self.inner.subscribe_intents()
    }

    async fn write_decision(&self, decision: RoutingDecision) -> Result<(), WorkflowSpaceError> {
        if self.drop_decisions.load(Ordering::SeqCst) > 0 {
            self.drop_decisions.fetch_sub(1, Ordering::SeqCst);
            return Ok(()); // amostra perdida (reader ainda não pareado)
        }
        self.inner.write_decision(decision).await
    }
    async fn read_decision(
        &self,
        request_id: &str,
        decision_id: &str,
    ) -> Result<Option<Arc<RoutingDecision>>, WorkflowSpaceError> {
        self.inner.read_decision(request_id, decision_id).await
    }
    fn subscribe_decisions(&self) -> Pin<Box<dyn Stream<Item = Arc<RoutingDecision>> + Send>> {
        self.inner.subscribe_decisions()
    }

    async fn write_capabilities(&self, caps: AgentCapabilities) -> Result<(), WorkflowSpaceError> {
        self.inner.write_capabilities(caps).await
    }
    async fn read_capabilities(
        &self,
        agent_id: &str,
    ) -> Result<Option<Arc<AgentCapabilities>>, WorkflowSpaceError> {
        self.inner.read_capabilities(agent_id).await
    }
    fn subscribe_capabilities(&self) -> Pin<Box<dyn Stream<Item = Arc<AgentCapabilities>> + Send>> {
        self.inner.subscribe_capabilities()
    }

    async fn write_plan(&self, plan: WorkflowPlan) -> Result<(), WorkflowSpaceError> {
        self.inner.write_plan(plan).await
    }
    async fn read_plan(
        &self,
        workflow_id: &str,
        plan_revision: u32,
    ) -> Result<Option<Arc<WorkflowPlan>>, WorkflowSpaceError> {
        self.inner.read_plan(workflow_id, plan_revision).await
    }
    fn subscribe_plans(&self) -> Pin<Box<dyn Stream<Item = Arc<WorkflowPlan>> + Send>> {
        self.inner.subscribe_plans()
    }

    async fn write_state(&self, state: WorkflowState) -> Result<(), WorkflowSpaceError> {
        self.inner.write_state(state).await
    }
    async fn read_state(
        &self,
        workflow_id: &str,
        plan_revision: u32,
    ) -> Result<Option<Arc<WorkflowState>>, WorkflowSpaceError> {
        self.inner.read_state(workflow_id, plan_revision).await
    }
    fn subscribe_states(&self) -> Pin<Box<dyn Stream<Item = Arc<WorkflowState>> + Send>> {
        self.inner.subscribe_states()
    }

    fn instance_counts(&self) -> HashMap<&'static str, usize> {
        self.inner.instance_counts()
    }

    async fn shutdown(&self) -> Result<(), WorkflowSpaceError> {
        self.inner.shutdown().await
    }
}

/// A semente é republicada até a admissão: mesmo perdendo as primeiras
/// amostras de intenção e decisão, o journal registra a chamada ao planner.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn seed_is_republished_until_the_workflow_is_admitted() {
    let parsed = parse(
        "---
#qos:critical
---
Audite o projeto.
",
    )
    .unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(
        &parsed,
        &policy,
        "req-seed-republish".into(),
        vec![],
        vec![],
    )
    .unwrap();
    let now = now_ns();
    let intent = to_intent(&request, &policy, now);
    let decision = tag_decision(&intent, request.directives.qos_profile, now);
    let wire_request = to_v2_request(&request, now);
    let workflow_id = workflow_id_for(&request.request_id);

    let dir = journal_dir("republish");
    let cfg = FrontierRunConfig {
        journal_dir: dir.clone(),
        planner: PlannerKind::MockV2(
            PlanProposalV2::from_json_str(PROPOSAL_V2).expect("proposta v2 valida"),
        ),
        calibration_pin: Some(CALIBRATION_REVISION.to_string()),
        catalog_path: std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../config/models.openrouter.toml"
        )),
        timeout_s: 5,
        expect: 1,
        ..Default::default()
    };

    let ds = Arc::new(InMemoryDataSpace::new());
    let ws = Arc::new(LossyWorkflowSpace::new(
        Arc::new(InMemoryWorkflowSpace::new(WorkflowSpaceLimits::default())),
        3,
        3,
    ));
    let v2 = Arc::new(InMemoryWorkflowSpaceV2::new(
        WorkflowSpaceV2Limits::default(),
    ));
    let v3 = Arc::new(InMemoryWorkflowSpaceV3::new(
        WorkflowSpaceV3Limits::default(),
    ));
    let seed = FrontierSeed {
        wire_request,
        intent,
        decision,
        tier: TierChoice::Auto,
    };

    // Sem agente o workflow não termina: o run estoura o timeout. O que este
    // teste verifica é a ADMISSÃO, não a execução.
    let _ = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        run_frontier(ds, ws, v2, v3, cfg, Some(seed)),
    )
    .await;

    let journal = Journal::open(&dir).expect("journal reaberto");
    assert!(
        journal
            .planner_call(&workflow_id, 1)
            .expect("consulta ao journal")
            .is_some(),
        "workflow nao admitido: a semente nao foi republicada ate a admissao"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Quando o workflow atinge falha terminal (`TS_FAILED` sem retry), `run_frontier`
/// retorna erro imediatamente com a causa, em vez de aguardar `timeout_s`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn terminal_failure_exits_early_without_waiting_for_timeout() {
    use dds_dataspace::api::DataSpaceApi;

    let parsed = parse(
        "---
#qos:balanced
---
Audite o projeto.
",
    )
    .unwrap();
    let policy = AdminPolicy::default();
    let request = build_request(&parsed, &policy, "req-early-fail".into(), vec![], vec![]).unwrap();
    let now = now_ns();
    let intent = to_intent(&request, &policy, now);
    let decision = tag_decision(&intent, request.directives.qos_profile, now);
    let wire_request = to_v2_request(&request, now);

    let dir = journal_dir("early-fail");
    let cfg = FrontierRunConfig {
        journal_dir: dir.clone(),
        planner: PlannerKind::MockV2(
            PlanProposalV2::from_json_str(PROPOSAL_V2).expect("proposta v2 valida"),
        ),
        calibration_pin: Some(CALIBRATION_REVISION.to_string()),
        catalog_path: std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../config/models.openrouter.toml"
        )),
        timeout_s: 30,
        expect: 1,
        ..Default::default()
    };

    let ds = Arc::new(InMemoryDataSpace::new());
    let ws = Arc::new(InMemoryWorkflowSpace::new(WorkflowSpaceLimits::default()));
    let v2 = Arc::new(InMemoryWorkflowSpaceV2::new(
        WorkflowSpaceV2Limits::default(),
    ));
    let v3 = Arc::new(InMemoryWorkflowSpaceV3::new(
        WorkflowSpaceV3Limits::default(),
    ));
    let seed = FrontierSeed {
        wire_request,
        intent,
        decision,
        tier: TierChoice::Auto,
    };

    // Agente simulado que falha imediatamente a primeira task publicada.
    let ds_agent = Arc::clone(&ds);
    let agent_task = tokio::spawn(async move {
        use futures::StreamExt;
        let mut s = ds_agent.subscribe_tasks();
        while let Some(task) = s.next().await {
            if task.status == 0 {
                let mut failed = (*task).clone();
                failed.status = 4; // TS_FAILED
                failed.assigned_agent = "mock-agent".into();
                failed.finish_reason = "RC_TIMEOUT_TOTAL: simulado".into();
                let _ = ds_agent.write_task(failed).await;
                break;
            }
        }
    });

    let started = std::time::Instant::now();
    let res = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        run_frontier(ds, ws, v2, v3, cfg, Some(seed)),
    )
    .await
    .expect("run_frontier nao deve estourar 10s quando a task falha imediatamente");
    let elapsed = started.elapsed();
    let _ = agent_task.await;

    let err = res.expect_err("falha terminal deve retornar Err");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("RC_TIMEOUT_TOTAL: simulado"),
        "mensagem de erro deve preservar finish_reason: {msg}"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "early-exit deve encerrar bem antes de timeout_s=30 (levou {elapsed:?})"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
