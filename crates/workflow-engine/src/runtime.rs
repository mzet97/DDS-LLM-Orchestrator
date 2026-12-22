//! Núcleo do runtime E2E do engine (T-900-E2E-B2). Feature `dds`: tipos de
//! tópico gerados (DdsString/DdsBoundedSequence); testes in-memory rodam
//! com `--features dds` sobre os backends in-memory de dds-dataspace.
//! Fluxo: intent → decisão → validate → mapper → journal → planner →
//! DAG validate → Plan/State → scheduler materializa laya1- tasks →

#![cfg(feature = "dds")]

use crate::dag::{self, PlanCandidate};
use crate::decision::{validate, DecisionPolicy, Verdict};
use crate::engine::{ApprovalGate, EngineState, PlanGraph, Planner};
use crate::journal::{AdmitOutcome, Journal};
use crate::qos_mapper::{self, QosMapperPolicy, QosTelemetryRecord};
use dds_contract::generated::dds_llm_orchestrator::{Task, TaskOutput};
use dds_contract::workflow::dds_llm_workflow_v1 as w;
use dds_dataspace::api::{DataSpaceApi, DataSpaceError};
use dds_dataspace::workflow_space::{WorkflowSpaceApi, WorkflowSpaceError};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// TaskStatus do V4.
const TS_DONE: i32 = 3;
const TS_FAILED: i32 = 4;

/// WorkflowStatus do WorkflowPlanning.idl usado nas projeções.
const WS_WAITING_PLAN: i32 = 2;
const WS_RUNNING: i32 = 3;
const WS_FAILED: i32 = 5;
/// ReasonCode do WorkflowPlanning.idl (RC_INVALID_PLAN = 11).
const RC_INVALID_PLAN: i32 = 11;
/// ReasonCode do WorkflowPlanning.idl (RC_INVALID_INPUT = 1).
const RC_INVALID_INPUT: i32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error("engine: {0}")]
    Engine(#[from] crate::engine::EngineError),
    #[error("dataspace: {0}")]
    DataSpace(#[from] DataSpaceError),
    #[error("workflow space: {0}")]
    WorkflowSpace(#[from] WorkflowSpaceError),
    #[error("journal: {0}")]
    Journal(#[from] crate::journal::JournalError),
    #[error("planner: {0}")]
    Planner(String),
    #[error("dag: {0}")]
    Dag(#[from] dag::DagError),
    /// Conversão para o fio (DDS) recusada: NUL interno, estouro de limite
    /// ou falha de alocação. B3.5: nada é truncado silenciosamente.
    #[error("wire: {0}")]
    Wire(String),
    /// Invariante quebrada: o id veio de uma estrutura do próprio runtime
    /// (journal, `task_index`), mas não há registro carregado para ele.
    ///
    /// P2 (review de 2026-12-18): eram dez `expect("wf")` espalhados pelos
    /// ticks — a invariante quebrada derrubava o PROCESSO em pânico, sem
    /// passar pelo laço de ticks nem pelo journal. Agora o tick devolve o
    /// erro tipado; quem decide o que fazer com ele é o chamador.
    #[error("workflow {0} sem registro carregado no runtime (invariante quebrada)")]
    UnknownWorkflow(String),
}

/// Falhas ao montar o prompt de um nó (B3.3/B3.4/B3.5).
#[derive(Debug, thiserror::Error)]
pub enum NodePromptError {
    #[error("nó desconhecido no plano")]
    UnknownNode,
    #[error("artefato ausente: {producer}.{output}")]
    MissingArtifact { producer: String, output: String },
    #[error("prompt de {len} bytes excede o teto de {bound}")]
    TooLong { len: usize, bound: usize },
    #[error("journal: {0}")]
    Journal(String),
}

/// Conversão CHECADA para a string do contrato (B3.5): NUL interno ou
/// falha de alocação é ERRO TIPADO — a conversão antiga publicava string
/// vazia e perdia o conteúdo silenciosamente.
fn try_ws(field: &str, v: String) -> Result<cyclonedds::DdsString, RuntimeError> {
    cyclonedds::DdsString::try_from(v)
        .map_err(|e| RuntimeError::Wire(format!("campo {field}: {e}")))
}

/// Sequência CHECADA: estourar o limite do contrato é erro tipado, nunca
/// truncamento silencioso para sequência vazia.
fn try_seq_n<T, const N: usize>(
    field: &str,
    items: Vec<T>,
) -> Result<cyclonedds::DdsBoundedSequence<T, N>, RuntimeError> {
    cyclonedds::DdsBoundedSequence::from_vec(items).map_err(|_| {
        RuntimeError::Wire(format!("sequência {field} excede o limite {N} do contrato"))
    })
}

/// String do contrato V4 (o gerado usa `String`): NUL interno quebraria a
/// serialização C do CycloneDDS — falha tipada em vez de publicar corrompido.
fn try_plain(field: &str, v: String) -> Result<String, RuntimeError> {
    if v.contains('\0') {
        return Err(RuntimeError::Wire(format!(
            "campo {field} contém NUL interno"
        )));
    }
    Ok(v)
}

fn try_u32(field: &str, v: u64) -> Result<u32, RuntimeError> {
    u32::try_from(v).map_err(|_| RuntimeError::Wire(format!("campo {field}: {v} excede u32")))
}

fn try_u16(field: &str, v: u32) -> Result<u16, RuntimeError> {
    u16::try_from(v).map_err(|_| RuntimeError::Wire(format!("campo {field}: {v} excede u16")))
}

/// Configuração do runtime.
#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub decision_policy: DecisionPolicy,
    pub mapper_policy: QosMapperPolicy,
    /// Executar retry em falha (objetivo FAILOVER mapeado).
    pub failover_enabled: bool,
    /// Custo estimado por tentativa (microunidades) p/ reserva do journal.
    pub per_attempt_microunits: u64,
    /// Prazo padrão da task publicada quando o nó não define (ns).
    pub default_task_deadline_ns: u64,
    /// Teto de nós em voo por workflow (`None` = sem teto, comportamento
    /// legado). É TETO, não obrigação.
    pub max_parallelism: Option<u16>,
    /// Reserva de orçamento por chamada ao planejador (microunidades).
    /// O custo REAL é medido no gateway; aqui é a reserva conservadora que
    /// impede estouro por admissão paralela.
    pub planner_call_microunits: u64,
    /// Teto de bytes do prompt montado (template + inputs resolvidos).
    /// Estourar o teto é falha tipada (B3.5) — nunca truncar em silêncio.
    pub max_prompt_bytes: usize,
    /// FIX12: teto de bytes de `TaskOutput` por WORKFLOW. O cache é
    /// chaveado por `task_id` (tetos por task e por processo, FIX12 no
    /// cache); o limite por workflow vive aqui, que conhece task → workflow.
    pub max_workflow_output_bytes: u64,
    /// Janela mínima de relógio após observar `TS_DONE` sem stream completo
    /// antes de declarar falha tipada (`NoFinalChunk` / buraco). Evita que
    /// rajadas de wakeups sub-milissegundo (ex.: replay TransientLocal de
    /// tasks antigas no domínio) queimem `OUTPUT_WAIT_TICKS` em <1 ms antes
    /// de o `TaskOutput` final chegar pelo outro tópico DDS.
    /// Default `Duration::ZERO` preserva testes síncronos baseados em ticks.
    pub output_wait_min_elapsed: std::time::Duration,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            decision_policy: DecisionPolicy::default(),
            mapper_policy: QosMapperPolicy::default(),
            failover_enabled: true,
            per_attempt_microunits: 1,
            default_task_deadline_ns: 600_000_000_000, // 10 min
            max_parallelism: None,
            planner_call_microunits: 1,
            max_prompt_bytes: 65_536,
            max_workflow_output_bytes: 256 * 1024 * 1024, // 256 MiB por workflow
            output_wait_min_elapsed: std::time::Duration::ZERO,
        }
    }
}

/// Estado por workflow no runtime.
struct WfRuntime {
    intent: w::WorkflowIntent,
    graph: PlanGraph,
    state: EngineState,
    /// node_id -> prompt_template do candidato (para publicar a Task).
    prompts: HashMap<String, String>,
    failover: bool,
    terminal: bool,
    failed_reason: Option<String>,
    qos: Option<QosTelemetryRecord>,
    /// QoS de APLICAÇÃO efetiva (knobs levados para a Task): prioridade de
    /// admissão, restrição de modelo e streaming (B3.7).
    effective_qos: Option<qos_mapper::EffectiveQos>,
    /// Identificador da decisão efetiva (telemetria de estado, B3.13).
    effective_decision_id: String,
    /// Hash do plano compilado (B3.6/B3.11).
    plan_hash: String,
    /// ReasonCode do estado quando o workflow falha.
    failed_reason_code: i32,
    /// B3.10: workflow em `plan_only` aguardando aprovação — o scheduler
    /// NÃO materializa Tasks enquanto isto for true.
    approval_pending: bool,
}

/// O runtime do engine (uma instância por processo — engine único, ADR-004).
/// Parâmetros de execução materializados do PlanNode (P1 review PR#10):
/// a Task publicada carrega model/target/max_tokens declarados no nó.
struct TaskSpec<'a> {
    /// Mensagens de usuário (ENTRADA + artefatos), na ordem.
    prompt: &'a [String],
    /// Mensagem de sistema (M4): `None` quando o nó não tem instrução própria.
    system: Option<&'a str>,
    priority: i32,
    deadline_ns: u64,
    model_id: &'a str,
    target_agent_id: &'a str,
    max_tokens: u32,
    stream: bool,
}

/// Assinatura da janela do cache para uma task: (comprimento, menor
/// `seq_num`, maior `seq_num`).
type OutputWindow = (usize, u32, u32);

/// Estado do coletor incremental ([`EngineRuntime::tick_collect_outputs`])
/// para uma task. P2 do review de 2026-12-18.
#[derive(Default)]
struct Collected {
    /// Assinatura da janela no último tick com entrega. A janela só muda por
    /// inserção — acima do maior, ou no meio (e, com a janela cheia, o menor
    /// sai) — então assinatura igual significa janela igual.
    window: Option<OutputWindow>,
    /// `seq_num`s oferecidos ao journal, em ordem. Depois de cada entrega
    /// espelha a janela do cache, logo fica limitado ao cap do cache.
    offered: Vec<u32>,
    /// A task já foi observada terminal: a janela do cache não muda mais.
    closed: bool,
}

impl Collected {
    fn closed() -> Self {
        Self {
            closed: true,
            ..Default::default()
        }
    }

    /// Fecha a task e libera o que o estado de coleta retinha.
    fn close(&mut self) {
        self.closed = true;
        self.offered = Vec::new();
        self.window = None;
    }
}

/// Marca a task como fechada no coletor (sem clonar a chave quando ela já existe).
fn close_collected(collected: &mut HashMap<String, Collected>, task_id: &str) {
    match collected.get_mut(task_id) {
        Some(c) => c.close(),
        None => {
            collected.insert(task_id.to_string(), Collected::closed());
        }
    }
}

pub struct EngineRuntime<DS: DataSpaceApi, WS: WorkflowSpaceApi> {
    dataspace: Arc<DS>,
    wspace: Arc<WS>,
    journal: Journal,
    planner: Box<dyn Planner>,
    cfg: RuntimeConfig,
    workflows: HashMap<String, WfRuntime>,
    /// task_id -> (workflow, node)
    task_index: HashMap<String, (String, String)>,
    /// P2 (review de 2026-12-18): chunks de cada task já entregues ao
    /// journal pelo coletor incremental.
    collected: HashMap<String, Collected>,
    /// P1 (review PR#10): tasks já marcadas IN_DOUBT por este processo —
    /// evita re-marcar a cada tick (atividade falsa no timeout global).
    in_doubt_marked: HashSet<String>,
    /// Tasks DONE cujos outputs ainda não chegaram ao cache (tópico
    /// diferente do `Tasks`): contagem de ticks observados + instante inicial.
    empty_outputs: HashMap<String, (u32, std::time::Instant)>,
    /// Maior `retry_count` já observado por `task_id` (O-4b): um DONE com
    /// `retry_count` menor é resultado de tentativa obsoleta.
    seen_retry: HashMap<String, u32>,
    /// FIX12: orçamento de bytes de output por workflow.
    output_budget: WorkflowOutputBudget,
}

/// Registro mutável de um workflow carregado. P2 (review de 2026-12-18): no
/// lugar dos dez `expect("wf")` — a invariante quebrada vira
/// [`RuntimeError::UnknownWorkflow`], não pânico.
///
/// Recebe o MAPA, não `&mut self`: os sítios usam `self.journal` e `self.cfg`
/// com o guard vivo, e um método carregaria o borrow de `self` inteiro.
fn workflow_mut<'a>(
    workflows: &'a mut HashMap<String, WfRuntime>,
    wf: &str,
) -> Result<&'a mut WfRuntime, RuntimeError> {
    workflows
        .get_mut(wf)
        .ok_or_else(|| RuntimeError::UnknownWorkflow(wf.to_owned()))
}

impl<DS: DataSpaceApi, WS: WorkflowSpaceApi> EngineRuntime<DS, WS> {
    pub fn new(
        dataspace: Arc<DS>,
        wspace: Arc<WS>,
        journal: Journal,
        planner: Box<dyn Planner>,
        cfg: RuntimeConfig,
    ) -> Self {
        let output_budget = WorkflowOutputBudget::new(cfg.max_workflow_output_bytes);
        Self {
            dataspace,
            wspace,
            journal,
            planner,
            cfg,
            workflows: HashMap::new(),
            task_index: HashMap::new(),
            collected: HashMap::new(),
            in_doubt_marked: HashSet::new(),
            empty_outputs: HashMap::new(),
            seen_retry: HashMap::new(),
            output_budget,
        }
    }

    /// Registra UMA intenção (stream): cria o registro aguardando decisão.
    pub async fn on_intent(&mut self, intent: &w::WorkflowIntent) -> Result<(), RuntimeError> {
        let wf = intent.workflow_id.to_string();
        // B5 (cancelamento): CANCEL encerra o workflow como terminal — nada
        // novo é materializado; revisão esperada deve casar (IC_CANCEL=1).
        if intent.command == 1 {
            if let Some(wfr) = self.workflows.get_mut(&wf) {
                // P1 (review PR#10): `expected_plan_revision` refere-se à
                // revisão do PLANO corrente — comparar contra
                // `graph.plan_revision` (a partir do momento em que há
                // plano); sem plano ainda, o cancelamento de nível de
                // intenção casa com a revisão da própria intenção.
                let current_rev = if wfr.graph.plan_revision > 0 {
                    wfr.graph.plan_revision
                } else {
                    wfr.intent.intent_revision
                };
                if current_rev == intent.expected_plan_revision
                    || intent.expected_plan_revision == 0
                {
                    wfr.terminal = true;
                    wfr.failed_reason = None; // CANCELLED não é falha
                    self.publish_state(&wf, 6).await?; // WS_CANCELLED (=6; era 7=IN_DOUBT)
                    return Ok(());
                }
            }
            return Ok(());
        }
        if self.workflows.contains_key(&wf) {
            return Ok(());
        }
        self.workflows.insert(
            wf.clone(),
            WfRuntime {
                intent: intent.clone(),
                graph: PlanGraph {
                    workflow_id: wf,
                    plan_revision: 0,
                    nodes: vec![],
                },
                state: EngineState::default(),
                prompts: HashMap::new(),
                failover: self.cfg.failover_enabled,
                terminal: false,
                failed_reason: None,
                qos: None,
                effective_qos: None,
                effective_decision_id: String::new(),
                plan_hash: String::new(),
                failed_reason_code: RC_INVALID_PLAN,
                approval_pending: false,
            },
        );
        Ok(())
    }

    /// Intake de UMA decisão. Retorna true se o workflow foi admitido/aceito.
    pub async fn on_decision(
        &mut self,
        decision: &w::RoutingDecision,
    ) -> Result<bool, RuntimeError> {
        let wf = match self.pending_intent_for(&decision.request_id.to_string()) {
            Some(w) => w,
            None => return Ok(false), // decisão sem intent registrada
        };
        let intent = self.workflows[&wf].intent.clone();
        // P1 (review PR#10): now REAL — `None` desativa a checagem de
        // expiração e admitiria decisão vencida (replay de histórico DDS).
        let verdict = validate(decision, &intent, &self.cfg.decision_policy, Some(now_ns()));

        // P1 (review PR#10): decisão SHADOW mantém a fronteira — NADA é
        // materializado (sem journal, sem planner, sem Plan, sem Tasks).
        // A decisão foi OBSERVADA (o tópico já a carrega; o QoS telemetry
        // abaixo registra o mapeamento p/ comparação shadow×ativo). O
        // workflow segue aguardando: uma decisão futura com pin casando
        // (`shadow_only=false`) percorre o caminho normal.
        if let Verdict::Accept {
            shadow_only: true, ..
        } = &verdict
        {
            let mapping = qos_mapper::map(&verdict, &intent, &self.cfg.mapper_policy);
            let qos_record = match &mapping {
                qos_mapper::QosMapping::Applied(e) => Some(QosTelemetryRecord::applied(
                    &intent.workflow_id.to_string(),
                    e,
                )),
                qos_mapper::QosMapping::Rejected(_) => None,
            };
            let wfr = workflow_mut(&mut self.workflows, &wf)?;
            wfr.qos = qos_record;
            tracing::info!(
                wf = %intent.workflow_id.to_string(),
                decision = %decision.decision_id.to_string(),
                "decisão aceita em SHADOW (pin ausente/divergente): nada materializado"
            );
            return Ok(false);
        }

        let mapping = match &verdict {
            Verdict::Accept { .. } => qos_mapper::map(&verdict, &intent, &self.cfg.mapper_policy),
            _ => qos_mapper::map_fallback(&intent, &self.cfg.mapper_policy),
        };
        let (qos_record, failover) = match &mapping {
            qos_mapper::QosMapping::Applied(e) => {
                let failover = e.failover_retries && self.cfg.failover_enabled;
                (
                    QosTelemetryRecord::applied(&intent.workflow_id.to_string(), e),
                    failover,
                )
            }
            qos_mapper::QosMapping::Rejected(r) => {
                // Política (fallback) recusou: workflow FAILED com causa.
                let wfr = workflow_mut(&mut self.workflows, &wf)?;
                wfr.terminal = true;
                wfr.failed_reason = Some(format!("qos: {r}"));
                self.publish_state(&wf, 5).await?;
                return Ok(false);
            }
        };

        let effective_qos = match &mapping {
            qos_mapper::QosMapping::Applied(e) => Some(e.clone()),
            qos_mapper::QosMapping::Rejected(_) => None,
        };

        match self.journal.admit_workflow(
            &intent.workflow_id.to_string(),
            &intent.request_id.to_string(),
            &decision.decision_id.to_string(),
            &decision.payload_hash.to_string(),
            &verdict_name(&verdict),
            intent.max_cost_microunits,
            u64::from(intent.max_tokens),
            &intent.prompt.to_string(),
            intent.created_at_ns,
            intent.deadline_ns,
            intent.intent_revision,
            intent.questions_revision,
            intent.policy_revision,
            intent.capability_catalog_revision,
            &intent.checkpoint_revision.to_string(),
        )? {
            AdmitOutcome::Conflict => {
                tracing::warn!(wf = %intent.workflow_id.to_string(), "decisão conflitante ignorada");
                return Ok(false);
            }
            AdmitOutcome::Replay => return Ok(true),
            AdmitOutcome::Admitted => {}
        }

        let request = crate::engine::PlanRequest {
            workflow_id: intent.workflow_id.to_string(),
            prompt: intent.prompt.to_string(),
        };
        let candidate = self.planner.plan(&request).map_err(RuntimeError::Planner)?;
        dag::validate_candidate(&candidate, &intent, now_ns())?;
        // B3.12: a chamada ao planner entra no orçamento agregado (reserva
        // transacional, idempotente por revisão) e fica registrada.
        self.journal.reserve(
            &wf,
            &format!("planner:{wf}:1"),
            "planner",
            candidate.planner_tokens,
            self.cfg.planner_call_microunits,
        )?;
        // M8: telemetria da chamada (latência, custo real, generation id).
        let call_info = self.planner.planner_call_info(&wf);
        self.journal.record_planner_call(
            &wf,
            1,
            &candidate.planner_id,
            &candidate.planner_revision,
            candidate.planner_tokens,
            self.cfg.planner_call_microunits,
            call_info.as_ref().map(|c| c.latency_ms).unwrap_or(0),
            call_info.as_ref().and_then(|c| c.cost_microusd),
            call_info
                .as_ref()
                .map(|c| c.generation_id.as_str())
                .unwrap_or(""),
        )?;
        // B3.11: o plano compilado e PERSISTIDO antes de publicar; o
        // recovery reidrata daqui e nao chama o planner de novo.
        let plan_json = candidate_to_json(&candidate).to_string();
        let plan_hash = format!("{:x}", Sha256::digest(plan_json.as_bytes()));
        self.journal
            .save_plan(&intent.workflow_id.to_string(), 1, &plan_hash, &plan_json)?;
        // B3.10: diretiva de aprovação do request canônico (informada pelo
        // adaptador). `plan_only` publica o plano e NENHUMA Task.
        let approval_pending = self.planner.approval_gate(&wf) == ApprovalGate::PlanOnly;
        self.journal.set_approval_gate(
            &wf,
            1,
            if approval_pending {
                "plan_only"
            } else {
                "none"
            },
            if approval_pending {
                "pending"
            } else {
                "not_required"
            },
        )?;
        let graph = PlanGraph::from_candidate(&intent.workflow_id.to_string(), 1, &candidate);
        let prompts: HashMap<String, String> = candidate
            .nodes
            .iter()
            .map(|n| (n.node_id.clone(), n.prompt_template.clone()))
            .collect();
        let state = EngineState::recover(&self.journal, &graph)?;

        let wfr = workflow_mut(&mut self.workflows, &wf)?;
        wfr.graph = graph;
        wfr.state = state;
        wfr.prompts = prompts;
        wfr.failover = failover;
        wfr.qos = Some(qos_record);
        wfr.effective_qos = effective_qos;
        wfr.effective_decision_id = decision.decision_id.to_string();
        wfr.plan_hash = plan_hash.clone();
        wfr.approval_pending = approval_pending;

        self.publish_plan(&wf, &candidate).await?;
        let status = if approval_pending {
            WS_WAITING_PLAN
        } else {
            WS_RUNNING
        };
        self.publish_state(&wf, status).await?;
        Ok(true)
    }

    /// B3.11 (parte 2): reidrata workflows admitidos do JOURNAL a partir do
    /// plano PERSISTIDO — o planner NUNCA é rechamado (chamada remota paga
    /// e DAG possivelmente diferente do original). A MESMA tentativa ativa
    /// continua (mesmo task_id), reconstruída do journal.
    ///
    /// Workflow admitido SEM plano persistido, com JSON ilegível ou com
    /// hash divergente é encerrado como FAILED com RC_INVALID_PLAN: nada é
    /// materializado e nenhum plano é republicado.
    pub async fn recover_from_journal(&mut self) -> Result<usize, RuntimeError> {
        let stored = self.journal.stored_intents()?;
        let mut recovered = 0;
        for si in stored {
            if self.workflows.contains_key(&si.workflow_id) {
                continue;
            }
            let decision_id = self
                .journal
                .decision_id_for(&si.workflow_id)?
                .unwrap_or_default();
            let Some(plan) = self.journal.load_plan_entry(&si.workflow_id, 1)? else {
                self.fail_recovered_workflow(
                    &si,
                    &decision_id,
                    "admitido sem plano persistido (recovery nao replaneja)",
                )
                .await?;
                continue;
            };
            // Integridade: o hash gravado tem de bater com o JSON relido.
            let recomputed = format!("{:x}", Sha256::digest(plan.plan_json.as_bytes()));
            if recomputed != plan.plan_hash {
                self.fail_recovered_workflow(
                    &si,
                    &decision_id,
                    "plano persistido com hash divergente",
                )
                .await?;
                continue;
            }
            let parsed: serde_json::Value = match serde_json::from_str(&plan.plan_json) {
                Ok(v) => v,
                Err(e) => {
                    self.fail_recovered_workflow(
                        &si,
                        &decision_id,
                        &format!("plano persistido ilegivel: {e}"),
                    )
                    .await?;
                    continue;
                }
            };
            let Some(candidate) = candidate_from_json(&parsed) else {
                self.fail_recovered_workflow(
                    &si,
                    &decision_id,
                    "plano persistido fora do contrato de candidato",
                )
                .await?;
                continue;
            };
            let graph = PlanGraph::from_candidate(&si.workflow_id, 1, &candidate);
            let prompts: HashMap<String, String> = candidate
                .nodes
                .iter()
                .map(|n| (n.node_id.clone(), n.prompt_template.clone()))
                .collect();
            let state = EngineState::recover(&self.journal, &graph)?;
            // B3.10: o gate de aprovação sobrevive ao restart.
            let approval_pending =
                self.journal.approval_state(&si.workflow_id)?.as_deref() == Some("pending");
            self.workflows.insert(
                si.workflow_id.clone(),
                WfRuntime {
                    intent: stored_intent_to_wire(&si)?,
                    graph,
                    state,
                    prompts,
                    failover: self.cfg.failover_enabled,
                    terminal: false,
                    failed_reason: None,
                    qos: None,
                    effective_qos: None,
                    effective_decision_id: decision_id,
                    plan_hash: plan.plan_hash.clone(),
                    failed_reason_code: RC_INVALID_PLAN,
                    approval_pending,
                },
            );
            // publica Plan (a barreira dos agentes exige Plan+State na malha;
            // o crash do wf-run anterior derrubou o TransientLocal)
            self.publish_plan(&si.workflow_id, &candidate).await?;
            recovered += 1;
        }
        Ok(recovered)
    }

    /// Workflow admitido cujo plano não pode ser reidratado: FAILED tipado
    /// (RC_INVALID_PLAN), sem plano publicado e sem Task materializada.
    async fn fail_recovered_workflow(
        &mut self,
        si: &crate::journal::StoredIntent,
        decision_id: &str,
        why: &str,
    ) -> Result<(), RuntimeError> {
        tracing::error!(wf = %si.workflow_id, reason = %why, "recovery: plano invalido");
        self.workflows.insert(
            si.workflow_id.clone(),
            WfRuntime {
                intent: stored_intent_to_wire(si)?,
                graph: PlanGraph {
                    workflow_id: si.workflow_id.clone(),
                    plan_revision: 1,
                    nodes: vec![],
                },
                state: EngineState::default(),
                prompts: HashMap::new(),
                failover: false,
                terminal: true,
                failed_reason: Some(format!("RC_INVALID_PLAN: {why}")),
                qos: None,
                effective_qos: None,
                effective_decision_id: decision_id.to_string(),
                plan_hash: String::new(),
                failed_reason_code: RC_INVALID_PLAN,
                approval_pending: false,
            },
        );
        self.publish_state(&si.workflow_id, WS_FAILED).await?;
        Ok(())
    }

    /// Tick do scheduler: materializa nós prontos (journal+outbox → Task).
    pub async fn tick_scheduler(&mut self) -> Result<usize, RuntimeError> {
        let mut published = 0;
        let ids: Vec<String> = self.workflows.keys().cloned().collect();
        for wf in ids {
            let ready: Vec<String> = {
                let wfr = &self.workflows[&wf];
                // B3.10: `plan_only` sem aprovação não materializa NADA.
                if wfr.terminal || wfr.approval_pending {
                    continue;
                }
                let done = wfr.state.done_set();
                wfr.graph
                    .ready_nodes(&done)
                    .iter()
                    .map(|n| n.node_id.clone())
                    .collect()
            };
            // Teto de paralelismo (B3.8): conta nós já publicados e não
            // terminais deste workflow e só materializa o que cabe no teto.
            let in_flight = {
                let wfr = &self.workflows[&wf];
                self.task_index
                    .values()
                    .filter(|(w, n)| {
                        w == &wf
                            && wfr
                                .state
                                .nodes
                                .get(n)
                                .map(|pr| !pr.done && !pr.failed && !pr.in_doubt)
                                .unwrap_or(true)
                    })
                    .count()
            };
            let budget = self
                .cfg
                .max_parallelism
                .map(|m| usize::from(m).saturating_sub(in_flight))
                .unwrap_or(usize::MAX);
            for node_id in ready.into_iter().take(budget) {
                // B3.3/B3.4: o prompt final (template + artefatos dos inputs
                // declarados) é montado ANTES de materializar — se um input
                // declarado não existe ou o prompt estoura o teto, nada é
                // reservado e o workflow falha tipado (RC_INVALID_INPUT).
                let (system, prompt) = match self.build_node_prompt(&wf, &node_id) {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::error!(wf = %wf, node = %node_id, error = %e, "prompt do no nao pode ser montado");
                        let wfr = workflow_mut(&mut self.workflows, &wf)?;
                        wfr.terminal = true;
                        wfr.failed_reason = Some(format!("prompt do no {node_id}: {e}"));
                        wfr.failed_reason_code = RC_INVALID_INPUT;
                        self.publish_state(&wf, WS_FAILED).await?;
                        continue;
                    }
                };
                let task_id = {
                    let wfr = workflow_mut(&mut self.workflows, &wf)?;
                    match wfr.state.materialize(
                        &self.journal,
                        &wfr.graph,
                        &node_id,
                        self.cfg.per_attempt_microunits,
                    ) {
                        Ok(tid) => tid,
                        Err(crate::engine::EngineError::AlreadyDone(_)) => continue,
                        // P1 (review PR#10): tentativa IN_DOUBT/consumida —
                        // bloqueada, o tick segue nos demais nós.
                        Err(crate::engine::EngineError::ReservationConsumed(_, _)) => continue,
                        Err(e) => {
                            return Err(RuntimeError::Journal(
                                crate::journal::JournalError::Corrupted(format!(
                                    "materialize: {e}"
                                )),
                            ))
                        }
                    }
                };
                if self.task_index.contains_key(&task_id) {
                    continue; // já publicada nesta tentativa: aguardar terminal
                }
                // EXP7 Cenário 4 (opt-in): falha controlada após gravação no
                // journal+outbox e ANTES da publicação da Task no DDS.
                if std::env::var("TESE_FAILPOINT_AFTER_OUTBOX_WRITE").as_deref() == Ok("1") {
                    tracing::warn!(
                        wf = %wf,
                        node = %node_id,
                        task_id = %task_id,
                        "TESE_FAILPOINT_AFTER_OUTBOX_WRITE acionado; encerrando antes do publish DDS"
                    );
                    std::process::exit(99);
                }
                self.task_index
                    .insert(task_id.clone(), (wf.clone(), node_id.clone()));
                // P1 (review PR#10): os parâmetros de execução do nó
                // VALIDADO são materializados na Task (model/target/
                // max_tokens) — antes a Task ia vazia com 256 tokens,
                // ignorando o plano (até o DirectTemplate declarava 512
                // e recebia 256).
                {
                    let wfr = self
                        .workflows
                        .get(&wf)
                        .ok_or_else(|| RuntimeError::UnknownWorkflow(wf.clone()))?;
                    let node = wfr
                        .graph
                        .node(&node_id)
                        .ok_or_else(|| crate::engine::EngineError::UnknownNode(node_id.clone()))?;
                    let deadline_ns = if wfr.intent.deadline_ns > 0 {
                        wfr.intent.deadline_ns
                    } else {
                        now_ns() + self.cfg.default_task_deadline_ns
                    };
                    // B3.7: os knobs EFETIVOS de QoS de aplicação vão
                    // para a Task (prioridade de admissão, restrição de
                    // modelo e streaming).
                    let (priority, model, stream) = match &wfr.effective_qos {
                        Some(e) => (
                            e.admission_priority,
                            e.model_constraint
                                .clone()
                                .unwrap_or_else(|| node.model_id.clone()),
                            e.streaming,
                        ),
                        None => (node.priority, node.model_id.clone(), false),
                    };
                    self.publish_task(
                        &task_id,
                        TaskSpec {
                            prompt: &prompt,
                            system: system.as_deref(),
                            priority,
                            deadline_ns,
                            model_id: &model,
                            target_agent_id: &node.target_agent_id,
                            max_tokens: try_u32("task.max_tokens", node.max_tokens)?,
                            stream,
                        },
                    )
                    .await?;
                }
                self.publish_state(&wf, 3).await?;
                published += 1;
            }
        }
        Ok(published)
    }

    /// FIX13: coleta incremental — persiste no journal os chunks de
    /// `TaskOutput` já recebidos das tasks em voo, para que o artefato não
    /// dependa de o cache reter o stream inteiro até o DONE.
    ///
    /// P2 (review de 2026-12-18): cada chunk é entregue UMA vez. O coletor
    /// re-oferecia ao journal, a cada tick de 250 ms, todos os chunks que o
    /// cache ainda retia de todas as tasks já vistas — um INSERT por chunk por
    /// tick, para sempre, porque o `task_index` não remove tasks DONE. O
    /// `task_index` também serve à projeção de proveniência, então quem
    /// lembra o que já foi entregue é este coletor, não ele.
    ///
    /// Devolve quantos chunks entraram no journal neste tick.
    pub async fn tick_collect_outputs(&mut self) -> Result<usize, RuntimeError> {
        let mut seen = 0usize;
        // Chunks novos do tick — viram UMA transação no journal — e o estado
        // de coleta que só passa a valer depois do commit.
        let mut batch: Vec<(&str, &str, u32, Arc<TaskOutput>)> = Vec::new();
        let mut pending: Vec<(&str, Vec<u32>, Option<OutputWindow>)> = Vec::new();
        for (task_id, (wf, node)) in &self.task_index {
            // Task já observada terminal: a janela do cache não muda mais e
            // tudo o que ela reteve já foi entregue.
            if self.collected.get(task_id).is_some_and(|c| c.closed) {
                continue;
            }
            let attempt = self
                .workflows
                .get(wf)
                .and_then(|w| w.state.nodes.get(node))
                .map(|p| p.active_attempt)
                .unwrap_or(1);
            let outputs = self.dataspace.read_task_outputs(task_id).await?;
            let mut window: Option<OutputWindow> = None;
            for o in &outputs {
                window = Some(match window {
                    None => (1, o.seq_num, o.seq_num),
                    Some((len, lo, hi)) => (len + 1, lo.min(o.seq_num), hi.max(o.seq_num)),
                });
            }
            let entry = self.collected.entry(task_id.clone()).or_default();
            if entry.window == window {
                continue; // a janela não mudou: nenhum chunk novo
            }
            // Em ordem de `seq_num` (o cache devolve ordenado, mas a entrega
            // fora de ordem é suportada — não dependa disso) e só o que ainda
            // não foi oferecido: merge de duas pontas sobre `offered`.
            let mut order: Vec<usize> = (0..outputs.len()).collect();
            if !order.is_sorted_by_key(|&i| outputs[i].seq_num) {
                order.sort_unstable_by_key(|&i| outputs[i].seq_num);
            }
            let mut next = 0usize;
            let fresh_before = batch.len();
            for &i in &order {
                let chunk = &outputs[i];
                while next < entry.offered.len() && entry.offered[next] < chunk.seq_num {
                    next += 1;
                }
                if entry.offered.get(next) == Some(&chunk.seq_num) {
                    continue; // já entregue
                }
                batch.push((wf.as_str(), node.as_str(), attempt, Arc::clone(chunk)));
            }
            let offered: Vec<u32> = order.iter().map(|&i| outputs[i].seq_num).collect();
            if batch.len() == fresh_before {
                // A janela mudou só porque o cache despejou o menor seq: nada
                // a persistir, o estado já pode avançar.
                entry.offered = offered;
                entry.window = window;
            } else {
                seen += batch.len() - fresh_before;
                pending.push((task_id.as_str(), offered, window));
            }
        }
        // O commit é o que custa no SQLite (ver `Journal::append_chunks`):
        // os chunks novos do tick inteiro entram numa transação só.
        if !batch.is_empty() {
            self.journal.append_chunks(
                batch
                    .iter()
                    .map(|(wf, node, attempt, chunk)| (*wf, *node, *attempt, chunk.as_ref())),
            )?;
        }
        // O estado de coleta só avança DEPOIS do commit: se ele falhar, o
        // `?` acima devolve o erro e o tick seguinte oferece os mesmos chunks
        // de novo (idempotente) em vez de pulá-los.
        for (task_id, offered, window) in pending {
            if let Some(entry) = self.collected.get_mut(task_id) {
                entry.offered = offered;
                entry.window = window;
            }
        }
        Ok(seen)
    }

    /// Tick do watcher: tasks terminais → on_done/on_failed.
    pub async fn tick_watch_tasks(&mut self) -> Result<usize, RuntimeError> {
        // FIX13: coleta incremental antes de decidir sobre terminais.
        self.tick_collect_outputs().await?;
        let mut handled = 0;
        let all = self.dataspace.all_tasks().await?;
        for task in all {
            let task_id = task.task_id.to_string();
            let Some((wf, node)) = self.task_index.get(&task_id).cloned() else {
                continue;
            };
            // P2 (review de 2026-12-18): terminal observado — a entrega final
            // é dos handlers abaixo (eles próprios persistem a janela do
            // cache); o coletor incremental não volta a olhar esta task.
            if task.status == TS_DONE || task.status == TS_FAILED {
                close_collected(&mut self.collected, &task_id);
            }
            let attempt = {
                let Some(wfr) = self.workflows.get(&wf) else {
                    continue;
                };
                wfr.state
                    .nodes
                    .get(&node)
                    .map(|p| p.active_attempt)
                    .unwrap_or(1)
            };
            let Some(wfr) = self.workflows.get_mut(&wf) else {
                continue;
            };
            if wfr.terminal {
                // Workflow encerrado: as tasks dele não mudam mais.
                close_collected(&mut self.collected, &task_id);
                continue;
            }
            match task.status {
                TS_DONE => {
                    // O-4b: resultado de tentativa OBSOLETA não pode ser aceito.
                    let seen = self.seen_retry.get(&task_id).copied().unwrap_or(0);
                    if is_obsolete_retry(seen, task.retry_count) {
                        tracing::warn!(
                            task_id,
                            seen_retry = seen,
                            incoming_retry = task.retry_count,
                            "DONE obsoleto (tentativa anterior): ignorado"
                        );
                        continue;
                    }
                    self.seen_retry.insert(task_id.clone(), task.retry_count);

                    let from_cache = self.dataspace.read_task_outputs(&task_id).await?;
                    // FIX13: persistência incremental — os chunks vão para o
                    // journal (idempotente por (workflow, nó, tentativa, seq))
                    // e a montagem passa a usar o que está PERSISTIDO, não o
                    // que o cache ainda retém (o cache despeja os mais antigos
                    // acima de 8 192 chunks por task).
                    self.journal.append_chunks(
                        from_cache
                            .iter()
                            .map(|o| (wf.as_str(), node.as_str(), attempt, o.as_ref())),
                    )?;
                    let outputs: Vec<Arc<TaskOutput>> = self
                        .journal
                        .chunks_for(&wf, &node, attempt)?
                        .into_iter()
                        .map(Arc::new)
                        .collect();
                    // FIX12: orçamento de bytes de output POR WORKFLOW.
                    // Estourar é falha tipada do nó — nunca truncar.
                    if let Err(why) =
                        self.output_budget
                            .account(&wf, &task_id, output_bytes_of(&outputs))
                    {
                        tracing::error!(
                            task_id,
                            reason = ?why,
                            "orcamento de bytes de output do workflow excedido"
                        );
                        let wfr = workflow_mut(&mut self.workflows, &wf)?;
                        if let Some(pr) = wfr.state.nodes.get_mut(&node) {
                            pr.failed = true;
                        }
                        wfr.terminal = true;
                        wfr.failed_reason =
                            Some(format!("orcamento de bytes de output excedido: {why:?}"));
                        self.publish_state(&wf, 5).await?;
                        continue;
                    }
                    // O-4b: chunks de outra tentativa (outro agente) invalidam
                    // o resultado — falha tipada IMEDIATA (esperar não resolve).
                    // FIX09: a base da tentativa vem do `retry_count` da task; a
                    // validação e a montagem passam a exigir a numeração dela.
                    let seq_base = dds_contract::attempt::seq_base(task.retry_count);
                    if let Err(why) = validate_attempt_outputs_from(
                        &outputs,
                        task.assigned_agent.to_string().as_str(),
                        seq_base,
                    ) {
                        tracing::error!(
                            task_id,
                            reason = ?why,
                            "resultado de tentativa misturada; o no falha em vez de aceitar artefato contaminado"
                        );
                        let wfr = workflow_mut(&mut self.workflows, &wf)?;
                        if let Some(pr) = wfr.state.nodes.get_mut(&node) {
                            pr.failed = true;
                        }
                        wfr.terminal = true;
                        wfr.failed_reason =
                            Some(format!("tentativa misturada na task {task_id}: {why:?}"));
                        self.publish_state(&wf, 5).await?;
                        continue;
                    }
                    // `TaskOutput` é outro tópico: o DONE pode chegar antes dos
                    // chunks, e o cache pode entregá-los fora de ordem. Sem
                    // nova tentativa o artefato ficaria VAZIO ou TRUNCADO.
                    let content = match assemble_task_output_from(&outputs, seq_base) {
                        Ok(c) => {
                            self.empty_outputs.remove(&task_id);
                            c
                        }
                        Err(why) => {
                            let (n, elapsed) = {
                                let e = self
                                    .empty_outputs
                                    .entry(task_id.clone())
                                    .or_insert_with(|| (0, std::time::Instant::now()));
                                e.0 = e.0.saturating_add(1);
                                (e.0, e.1.elapsed())
                            };
                            if n < OUTPUT_WAIT_TICKS || elapsed < self.cfg.output_wait_min_elapsed {
                                if n <= 3 || n % 20 == 0 {
                                    tracing::warn!(
                                        task_id,
                                        n,
                                        elapsed_ms = elapsed.as_millis() as u64,
                                        reason = ?why,
                                        "DONE sem stream completo no cache; nova tentativa no proximo tick"
                                    );
                                }
                                continue;
                            }
                            // T-820-11: nunca gravar artefato vazio/truncado —
                            // depois do orçamento de ticks + janela mínima é FALHA TIPADA.
                            tracing::error!(
                                task_id,
                                reason = ?why,
                                ticks = n,
                                elapsed_ms = elapsed.as_millis() as u64,
                                "stream incompleto; o no falha em vez de gravar artefato truncado"
                            );
                            let wfr = workflow_mut(&mut self.workflows, &wf)?;
                            if let Some(pr) = wfr.state.nodes.get_mut(&node) {
                                pr.failed = true;
                            }
                            wfr.terminal = true;
                            wfr.failed_reason =
                                Some(format!("stream incompleto na task {task_id}: {why:?}"));
                            self.publish_state(&wf, 5).await?;
                            continue;
                        }
                    };
                    let hash = format!("{:x}", Sha256::digest(content.as_bytes()));
                    let out_name = node_output_name(&wfr.graph, &node);
                    // B3.4: o artefato produzido é persistido (imutável por
                    // (workflow, nó, saída)) — é a fonte dos input_refs dos
                    // nós consumidores e dos outputs na projeção de estado.
                    self.journal
                        .save_artifact(&wf, &node, &out_name, &hash, &content, &task_id)?;
                    match wfr.state.on_done(
                        &self.journal,
                        &wfr.graph,
                        &node,
                        attempt,
                        &[(out_name, hash)],
                    ) {
                        Ok(_) => {
                            handled += 1;
                            let all_done = wfr.state.nodes.values().all(|p| p.done);
                            if all_done {
                                wfr.terminal = true;
                                self.publish_state(&wf, 4).await?;
                            } else {
                                self.publish_state(&wf, 3).await?;
                            }
                        }
                        Err(crate::engine::EngineError::AlreadyDone(_))
                        | Err(crate::engine::EngineError::StaleAttempt { .. }) => {}
                        // B3.9: saída inválida é FALHA TIPADA de nó, nunca
                        // stall silencioso até o timeout global.
                        Err(crate::engine::EngineError::InvalidOutput(_)) => {
                            let wfr = workflow_mut(&mut self.workflows, &wf)?;
                            if let Some(pr) = wfr.state.nodes.get_mut(&node) {
                                pr.failed = true;
                            }
                            wfr.terminal = true;
                            wfr.failed_reason = Some(format!("output invalido no no {node}"));
                            self.publish_state(&wf, 5).await?;
                        }
                        Err(_) => {}
                    }
                }
                TS_FAILED => {
                    let failover = wfr.failover;
                    match wfr
                        .state
                        .on_failed(&self.journal, &wfr.graph, &node, attempt, failover)
                    {
                        Ok(Some(_)) => {
                            handled += 1;
                            self.task_index.remove(&task.task_id); // nova tentativa = novo id
                            self.collected.remove(&task.task_id);
                            self.publish_state(&wf, 3).await?;
                        }
                        Ok(None) => {
                            wfr.terminal = true;
                            let detail = task.finish_reason.trim();
                            wfr.failed_reason = Some(if detail.is_empty() {
                                format!("nó {node} falhou sem retry")
                            } else {
                                format!("nó {node} falhou sem retry: {detail}")
                            });
                            self.publish_state(&wf, 5).await?;
                            handled += 1;
                        }
                        Err(_) => {}
                    }
                }
                _ => {}
            }
        }
        // FIX10: confirmações terminais gravadas no journal são publicadas
        // pelo outbox (at-least-once), inclusive as que ficaram pendentes
        // antes de um restart.
        self.drain_outbox().await?;
        Ok(handled)
    }

    /// FIX10: drena o outbox — a publicação sai do JOURNAL, não da memória.
    ///
    /// `publish_state`: republica o estado ATUAL do workflow (revisão nova e
    /// monotônica) e só então marca a entrada. Um crash entre a decisão
    /// terminal (`on_done`/`on_failed`, que já gravou journal + outbox) e a
    /// publicação deixa a entrada pendente; o drain seguinte — inclusive
    /// depois de um restart — completa a confirmação terminal.
    ///
    /// `publish_task`: a entrada só é marcada quando a task correspondente já
    /// está no mesh. Quem publica task é o scheduler (que republica nós
    /// prontos após o recovery); o drain não duplica esse papel.
    ///
    /// Kind desconhecido fica pendente — nada é marcado em silêncio.
    pub async fn drain_outbox(&mut self) -> Result<usize, RuntimeError> {
        let pending = self.journal.outbox_pending()?;
        if pending.is_empty() {
            return Ok(0);
        }
        let mesh: std::collections::HashSet<String> = self
            .dataspace
            .all_tasks()
            .await?
            .into_iter()
            .map(|t| t.task_id.to_string())
            .collect();
        let mut published = 0;
        // Uma projeção por workflow por drain: as demais entradas de estado
        // do mesmo workflow são supersedidas por ela.
        let mut state_done: std::collections::HashSet<String> = std::collections::HashSet::new();
        for (seq, wf, kind, payload) in pending {
            match kind.as_str() {
                "publish_state" => {
                    if !self.workflows.contains_key(&wf) {
                        continue; // ainda não reidratado: tenta no próximo drain
                    }
                    if !state_done.insert(wf.clone()) {
                        self.journal.outbox_mark_published(seq)?;
                        published += 1;
                        continue;
                    }
                    let status = {
                        let wfr = &self.workflows[&wf];
                        let all_done =
                            !wfr.state.nodes.is_empty() && wfr.state.nodes.values().all(|p| p.done);
                        if wfr.failed_reason.is_some() {
                            5 // WS_FAILED
                        } else if all_done {
                            4 // WS_COMPLETED
                        } else {
                            3 // WS_RUNNING
                        }
                    };
                    self.publish_state(&wf, status).await?;
                    self.journal.outbox_mark_published(seq)?;
                    published += 1;
                }
                "publish_task" => {
                    let task_id = serde_json::from_str::<serde_json::Value>(&payload)
                        .ok()
                        .and_then(|v| {
                            v.get("task_id")
                                .and_then(|t| t.as_str())
                                .map(str::to_string)
                        });
                    match task_id {
                        Some(tid) if mesh.contains(&tid) => {
                            self.journal.outbox_mark_published(seq)?;
                            published += 1;
                        }
                        _ => {
                            tracing::debug!(
                                seq,
                                wf,
                                payload,
                                "outbox: publish_task pendente (o scheduler republica)"
                            );
                        }
                    }
                }
                other => {
                    tracing::warn!(
                        seq,
                        kind = other,
                        "outbox: kind desconhecido; entrada fica pendente"
                    );
                }
            }
        }
        Ok(published)
    }

    /// Sweeper: tentativas que não terminaram antes do prazo → IN_DOUBT
    /// (nunca re-tenta efeito incerto automaticamente).
    ///
    /// P1 (review PR#10): cada tentativa vencida é marcada UMA vez (conjunto
    /// `in_doubt_marked`) e o workflow recebe `WS_IN_DOUBT` na primeira
    /// marcação — antes a mesma task era re-marcada a cada tick, o contador
    /// de atividade nunca zerava e o timeout global do wf-run não disparava.
    pub async fn tick_timeouts(&mut self) -> Result<usize, RuntimeError> {
        let now = now_ns();
        let all = self.dataspace.all_tasks().await?;
        let mut marked = 0;
        let mut in_doubt_workflows: Vec<String> = Vec::new();
        for task in all {
            if task.status == TS_DONE || task.status == TS_FAILED {
                continue;
            }
            if task.deadline_ns > 0 && now > task.deadline_ns {
                let task_id = task.task_id.to_string();
                if !self.in_doubt_marked.insert(task_id.clone()) {
                    continue; // já marcada neste processo
                }
                self.journal.mark_in_doubt(&task_id)?;
                if let Some((wf, _)) = self.task_index.get(&task_id).cloned() {
                    if let Some(wfr) = self.workflows.get_mut(&wf) {
                        wfr.terminal = true;
                        wfr.failed_reason =
                            Some(format!("in_doubt: task {task_id} venceu o prazo"));
                    }
                    in_doubt_workflows.push(wf);
                }
                marked += 1;
            }
        }
        for wf in in_doubt_workflows {
            self.publish_state(&wf, 7).await?; // WS_IN_DOUBT
        }
        Ok(marked)
    }

    /// B3.10: aprova um workflow em `plan_only` — só então o scheduler
    /// materializa Tasks. Devolve `false` quando não havia gate pendente
    /// (nada muda; aprovação é idempotente).
    pub async fn approve_workflow(&mut self, wf: &str) -> Result<bool, RuntimeError> {
        if !self.journal.approve(wf)? {
            return Ok(false);
        }
        if let Some(wfr) = self.workflows.get_mut(wf) {
            wfr.approval_pending = false;
        }
        self.publish_state(wf, WS_RUNNING).await?;
        Ok(true)
    }

    /// Estado do orçamento do workflow (teto, reservado, consumido).
    pub fn budget_status(&self, wf: &str) -> Option<(u64, u64, u64)> {
        self.journal.budget_status(wf).ok()
    }

    /// Chamada ao planejador registrada (B3.12).
    pub fn planner_call(
        &self,
        wf: &str,
        plan_revision: u32,
    ) -> Option<crate::journal::StoredPlannerCall> {
        self.journal.planner_call(wf, plan_revision).ok().flatten()
    }

    pub fn workflow_done(&self, wf: &str) -> Option<bool> {
        self.workflows
            .get(wf)
            .map(|w| w.terminal && w.failed_reason.is_none())
    }

    pub fn workflows_summary(&self) -> Vec<(String, bool, Option<String>)> {
        self.workflows
            .iter()
            .map(|(k, w)| (k.clone(), w.terminal, w.failed_reason.clone()))
            .collect()
    }

    // ---------- helpers ----------

    fn pending_intent_for(&self, request_id: &str) -> Option<String> {
        self.workflows
            .iter()
            .find(|(_, w)| w.intent.request_id.to_string() == request_id)
            .map(|(k, _)| k.clone())
    }

    /// Monta o prompt final do nó: template do plano + artefatos resolvidos
    /// dos `inputs` declarados (B3.3/B3.4). Falha tipada quando um artefato
    /// declarado não existe — nunca materializa com input ausente — e quando
    /// o prompt montado estoura `max_prompt_bytes` (B3.5).
    fn build_node_prompt(
        &self,
        wf: &str,
        node_id: &str,
    ) -> Result<(Option<String>, Vec<String>), NodePromptError> {
        let wfr = &self.workflows[wf];
        let node = wfr
            .graph
            .node(node_id)
            .ok_or(NodePromptError::UnknownNode)?;
        let entry = wfr.intent.prompt.to_string();
        // M4: paridade estrutural com os baselines — o template do nó é a
        // mensagem de SISTEMA (inteiro, como `load_prompt` devolve) e a
        // ENTRADA + cada artefato viram mensagens de USUÁRIO separadas.
        let system = wfr.prompts.get(node_id).cloned();
        let mut artifacts: Vec<(String, String)> = Vec::new();
        for (producer, output) in &node.inputs {
            let art = self
                .journal
                .artifact(wf, producer, output)
                .map_err(|e| NodePromptError::Journal(e.to_string()))?
                .ok_or_else(|| NodePromptError::MissingArtifact {
                    producer: producer.clone(),
                    output: output.clone(),
                })?;
            // Rótulo = referência COMPLETA do input declarado (`produtor.saída`):
            // só o nome da saída seria ambíguo quando dois producers declaram a
            // mesma saída, e o teste de regressão do frontier-runtime exige a
            // referência completa no prompt do nó consumidor.
            artifacts.push((format!("{producer}.{output}"), art.content.clone()));
        }
        let user_messages = build_user_messages(&entry, &artifacts);
        let total: usize = system.as_ref().map(|s| s.len()).unwrap_or(0)
            + user_messages.iter().map(|m| m.len()).sum::<usize>();
        if total > self.cfg.max_prompt_bytes {
            return Err(NodePromptError::TooLong {
                len: total,
                bound: self.cfg.max_prompt_bytes,
            });
        }
        Ok((system, user_messages))
    }

    async fn publish_task(&self, task_id: &str, spec: TaskSpec<'_>) -> Result<(), RuntimeError> {
        let TaskSpec {
            prompt,
            system,
            priority,
            deadline_ns,
            model_id,
            target_agent_id,
            max_tokens,
            stream,
        } = spec;
        // M4: preserva papéis (system + user) em vez de concatenar tudo em
        // um único user prompt.
        let messages = build_messages_json(system, prompt);
        let task = Task {
            task_id: try_plain("task.task_id", task_id.to_string())?,
            client_id: try_plain("task.client_id", "wf-engine".to_string())?,
            assigned_agent: try_plain("task.assigned_agent", String::new())?,
            // P1 (review PR#10): execução conforme o PLANO validado —
            // target/model/tokens vêm do PlanNode (vazio = herda o claim
            // livre legado; max_tokens do nó substitui o default 256).
            target_agent: try_plain("task.target_agent", target_agent_id.to_string())?,
            model_required: 0,
            model_name: try_plain("task.model_name", model_id.to_string())?,
            messages_json: try_plain("task.messages_json", messages)?,
            temperature: 0.1,
            max_tokens,
            stream,
            status: 0, // PENDING
            priority,
            created_at_ns: now_ns(),
            assigned_at_ns: 0,
            started_at_ns: 0,
            completed_at_ns: 0,
            deadline_ns,
            retry_count: 0,
            finish_reason: try_plain("task.finish_reason", String::new())?,
            t_serialization_ns: 0,
            t_transport_send_ns: 0,
            t_agent_queue_ns: 0,
            t_inference_ns: 0,
            t_transport_return_ns: 0,
            t_deserialization_ns: 0,
        };
        self.dataspace.write_task(task).await?;
        Ok(())
    }

    async fn publish_plan(&self, wf: &str, candidate: &PlanCandidate) -> Result<(), RuntimeError> {
        let wfr = &self.workflows[wf];
        // B3.5: toda conversão para o fio é CHECADA (nada é truncado em
        // silêncio); B3.6: os inputs declarados vão para o Plan.
        let mut nodes: Vec<w::PlanNode> = Vec::with_capacity(candidate.nodes.len());
        for n in &candidate.nodes {
            let mut caps = Vec::with_capacity(n.required_capabilities.len());
            for c in &n.required_capabilities {
                caps.push(try_ws("plan.capability", c.clone())?);
            }
            let mut deps = Vec::with_capacity(n.dependencies.len());
            for d in &n.dependencies {
                deps.push(try_ws("plan.dependency", d.clone())?);
            }
            let mut inputs = Vec::with_capacity(n.inputs.len());
            for (producer, output) in &n.inputs {
                inputs.push(w::InputRef {
                    producer_node_id: try_ws("plan.input.producer", producer.clone())?,
                    output_name: try_ws("plan.input.output", output.clone())?,
                });
            }
            let mut outs = Vec::with_capacity(n.output_names.len());
            for o in &n.output_names {
                outs.push(try_ws("plan.output_name", o.clone())?);
            }
            nodes.push(w::PlanNode {
                node_id: try_ws("plan.node_id", n.node_id.clone())?,
                kind: 0,
                required_capabilities: try_seq_n::<_, 16>("plan.required_capabilities", caps)?,
                model_id: try_ws("plan.model_id", n.model_id.clone())?,
                target_agent_id: try_ws("plan.target_agent_id", n.target_agent_id.clone())?,
                prompt_template: try_ws("plan.prompt_template", n.prompt_template.clone())?,
                dependencies: try_seq_n::<_, 32>("plan.dependencies", deps)?,
                inputs: try_seq_n::<_, 16>("plan.inputs", inputs)?,
                output_names: try_seq_n::<_, 8>("plan.output_names", outs)?,
                max_attempts: try_u16("plan.max_attempts", n.max_attempts)?,
                deadline_ns: n.deadline_ns,
                max_tokens: try_u32("plan.max_tokens", n.max_tokens)?,
                max_output_bytes: try_u32("plan.max_output_bytes", n.max_output_bytes)?,
                security_context_ref: try_ws("plan.security_context_ref", String::new())?,
                priority: n.priority,
                side_effect_key: try_ws("plan.side_effect_key", n.side_effect_key.clone())?,
            });
        }
        let plan = w::WorkflowPlan {
            workflow_id: try_ws("plan.workflow_id", wf.to_string())?,
            plan_revision: 1,
            schema_version: 1,
            request_id: try_ws("plan.request_id", wfr.intent.request_id.to_string())?,
            intent_revision: wfr.intent.intent_revision,
            // B3.6: identidade REAL do plano — decisão efetiva, perfil de
            // QoS aceito e hash do plano compilado (nada sintetizado).
            effective_decision_id: try_ws(
                "plan.effective_decision_id",
                wfr.effective_decision_id.clone(),
            )?,
            policy_revision: wfr.intent.policy_revision,
            capability_catalog_revision: wfr.intent.capability_catalog_revision,
            planner_id: try_ws("plan.planner_id", candidate.planner_id.clone())?,
            planner_revision: try_ws("plan.planner_revision", candidate.planner_revision.clone())?,
            created_at_ns: now_ns(),
            deadline_ns: wfr.intent.deadline_ns,
            qos_profile: wfr
                .effective_qos
                .as_ref()
                .map(|e| e.accepted_objective)
                .unwrap_or(0),
            nodes: try_seq_n::<_, 32>("plan.nodes", nodes)?,
            plan_hash: try_ws("plan.plan_hash", wfr.plan_hash.clone())?,
        };
        self.wspace.write_plan(plan).await?;
        Ok(())
    }

    /// Publica a projeção de estado e, com sucesso, marca como publicadas
    /// as entradas `publish_state` pendentes do workflow (FIX10): a
    /// projeção mais recente SUPERSEDE as anteriores, então o drain do
    /// outbox só republica o que ficou pendente por crash.
    async fn publish_state(&mut self, wf: &str, status: i32) -> Result<(), RuntimeError> {
        self.publish_state_projection(wf, status).await?;
        if let Err(e) = self.journal.outbox_supersede(wf, "publish_state") {
            tracing::warn!(wf, error = %e, "outbox: falha ao marcar publish_state");
        }
        Ok(())
    }

    async fn publish_state_projection(
        &mut self,
        wf: &str,
        status: i32,
    ) -> Result<(), RuntimeError> {
        // Revisão de estado DURÁVEL (journal): cada projeção publica uma
        // revisão nova e um restart nunca reutiliza uma revisão anterior
        // (mesma revisão com conteúdo diferente = conflito no WorkflowSpace).
        let state_rev = self.journal.next_state_revision(wf)?;
        // B3.13: task_id fisico por no (proveniencia na projecao de estado).
        let node_tasks: std::collections::HashMap<String, String> = self
            .task_index
            .iter()
            .filter(|(_, (w, _))| w.as_str() == wf)
            .map(|(tid, (_, n))| (n.clone(), tid.clone()))
            .collect();
        // B3.6/B3.13: proveniência da execução por nó — agente que assumiu,
        // início e fim reais da task (nada sintetizado).
        let task_info: HashMap<String, (String, u64, u64)> = self
            .dataspace
            .all_tasks()
            .await?
            .into_iter()
            .map(|t| {
                (
                    t.task_id.to_string(),
                    (
                        t.assigned_agent.to_string(),
                        t.started_at_ns,
                        t.completed_at_ns,
                    ),
                )
            })
            .collect();
        // B3.4: artefatos produzidos (outputs por nó na projeção).
        let artifacts = self.journal.artifacts_for_workflow(wf)?;
        let wfr = &self.workflows[wf];
        let failed = wfr.failed_reason.is_some();
        let mut nodes: Vec<w::NodeState> = Vec::with_capacity(wfr.graph.nodes.len());
        for n in &wfr.graph.nodes {
            let p = wfr.state.nodes.get(&n.node_id);
            let tid = node_tasks.get(&n.node_id).cloned().unwrap_or_default();
            let (agent, started, completed) = node_tasks
                .get(&n.node_id)
                .and_then(|t| task_info.get(t))
                .cloned()
                .unwrap_or_default();
            let mut outs = Vec::new();
            for a in artifacts.iter().filter(|a| a.node_id == n.node_id) {
                outs.push(w::OutputRef {
                    name: try_ws("state.output.name", a.output_name.clone())?,
                    context_ref: try_ws("state.output.context_ref", String::new())?,
                    content_hash: try_ws("state.output.content_hash", a.content_hash.clone())?,
                    byte_count: try_u32("state.output.byte_count", a.byte_count)?,
                    source_task_id: try_ws(
                        "state.output.source_task_id",
                        a.source_task_id.clone(),
                    )?,
                });
            }
            nodes.push(w::NodeState {
                node_id: try_ws("state.node_id", n.node_id.clone())?,
                status: match p.map(|p| (p.done, p.failed)) {
                    Some((true, _)) => 5,     // DONE
                    Some((false, true)) => 6, // FAILED
                    // PUBLISHED: o task_id laya1- só casa depois de
                    // materializada — barreira do agente exige
                    // READY/PUBLISHED para claim.
                    _ => 2,
                },
                attempt_id: p.map(|p| p.active_attempt).unwrap_or(0),
                task_id: try_ws("state.task_id", tid)?,
                assigned_agent_id: try_ws("state.assigned_agent_id", agent)?,
                ready: true,
                started_at_ns: started,
                completed_at_ns: completed,
                outputs: try_seq_n::<_, 8>("state.outputs", outs)?,
                reason_code: if failed { wfr.failed_reason_code } else { 0 },
            });
        }
        let state = w::WorkflowState {
            workflow_id: try_ws("state.workflow_id", wf.to_string())?,
            plan_revision: wfr.graph.plan_revision,
            schema_version: 1,
            state_revision: state_rev,
            request_id: try_ws("state.request_id", wfr.intent.request_id.to_string())?,
            effective_decision_id: try_ws(
                "state.effective_decision_id",
                wfr.effective_decision_id.clone(),
            )?,
            plan_hash: try_ws("state.plan_hash", wfr.plan_hash.clone())?,
            status,
            reason_code: if failed { wfr.failed_reason_code } else { 0 },
            nodes: try_seq_n::<_, 32>("state.nodes", nodes)?,
            created_at_ns: now_ns(),
            updated_at_ns: now_ns(),
            expires_at_ns: wfr.intent.deadline_ns,
            cancelled_by_request_id: try_ws("state.cancelled_by", String::new())?,
            effective_qos_config_hash: try_ws(
                "state.effective_qos_config_hash",
                wfr.qos
                    .as_ref()
                    .map(|q| q.effective_config_hash.clone())
                    .unwrap_or_default(),
            )?,
            fallback_template_id: try_ws("state.fallback_template_id", String::new())?,
        };
        self.wspace.write_state(state).await?;
        Ok(())
    }
}

#[cfg(feature = "dds")]
fn stored_intent_to_wire(
    si: &crate::journal::StoredIntent,
) -> Result<w::WorkflowIntent, RuntimeError> {
    Ok(w::WorkflowIntent {
        request_id: try_ws("intent.request_id", si.request_id.clone())?,
        workflow_id: try_ws("intent.workflow_id", si.workflow_id.clone())?,
        client_id: try_ws("intent.client_id", "recovered".to_string())?,
        schema_version: 1,
        intent_revision: si.intent_revision,
        command: 0,
        expected_plan_revision: 0,
        prompt: try_ws("intent.prompt", si.prompt.clone())?,
        created_at_ns: si.created_at_ns,
        deadline_ns: si.deadline_ns,
        security_context_ref: try_ws("intent.security_context_ref", String::new())?,
        policy_revision: si.policy_revision,
        questions_revision: si.questions_revision,
        capability_catalog_revision: si.capability_catalog_revision,
        checkpoint_revision: try_ws("intent.checkpoint_revision", si.checkpoint_revision.clone())?,
        max_tokens: try_u32("intent.max_tokens", si.max_tokens)?,
        max_cost_microunits: si.max_cost_microunits,
        budget_unit: try_ws("intent.budget_unit", "MICRO_USD".to_string())?,
        fallback_template_id: try_ws("intent.fallback_template_id", String::new())?,
        payload_hash: try_ws("intent.payload_hash", String::new())?,
    })
}

/// Serializa o PlanCandidate (o tipo so deriva Deserialize).
pub fn candidate_to_json(c: &PlanCandidate) -> serde_json::Value {
    serde_json::json!({
        "planner_id": c.planner_id,
        "planner_revision": c.planner_revision,
        "planner_tokens": c.planner_tokens,
        "nodes": c.nodes.iter().map(|n| serde_json::json!({
            "node_id": n.node_id,
            "kind": match n.kind {
                dag::NodeKindCand::Inference => "inference",
                dag::NodeKindCand::Tool => "tool",
            },
            "required_capabilities": n.required_capabilities,
            "model_id": n.model_id,
            "target_agent_id": n.target_agent_id,
            "prompt_template": n.prompt_template,
            "dependencies": n.dependencies,
            "output_names": n.output_names,
            "inputs": n.inputs.iter().map(|(p, o)| serde_json::json!([p, o])).collect::<Vec<_>>(),
            "max_attempts": n.max_attempts,
            "max_tokens": n.max_tokens,
            "max_output_bytes": n.max_output_bytes,
            "deadline_ns": n.deadline_ns,
            "priority": n.priority,
            "side_effect_key": n.side_effect_key,
        })).collect::<Vec<_>>(),
    })
}

/// Reconstroi o PlanCandidate a partir do JSON persistido.
pub fn candidate_from_json(v: &serde_json::Value) -> Option<PlanCandidate> {
    serde_json::from_value(v.clone()).ok()
}

fn node_output_name(graph: &PlanGraph, node: &str) -> String {
    graph
        .node(node)
        .and_then(|n| n.output_names.first().cloned())
        .unwrap_or_else(|| "out".into())
}

fn verdict_name(v: &Verdict) -> String {
    match v {
        Verdict::Accept { .. } => "accept".into(),
        Verdict::Error { .. } => "error".into(),
        Verdict::Reject { .. } => "reject".into(),
    }
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}

/// Ticks que o runtime espera por um stream completo (`TaskOutput`) depois
/// de observar a task DONE, antes de falhar o nó de forma tipada.
const OUTPUT_WAIT_TICKS: u32 = 20;

/// Motivo pelo qual os chunks de uma task terminal ainda não formam um
/// artefato completo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputIncomplete {
    /// Nenhum chunk `is_final` no cache: o DONE pode ter chegado antes dos
    /// chunks (tópicos diferentes, readers independentes).
    NoFinalChunk,
    /// Buraco na sequência (T-820-11): chunk intermediário perdido.
    SeqGap { expected: u32, got: u32 },
    /// Chunks de OUTRA tentativa (outro agente) no mesmo `task_id`: o
    /// resultado não pertence à tentativa válida e NÃO pode ser aceito
    /// (O-4b: requeue com o mesmo `task_id` mistura execuções).
    MixedAttempts {
        expected_agent: String,
        foreign_chunks: usize,
    },
    /// FIX09: chunks de outra TENTATIVA do **mesmo** agente — a base de
    /// `seq_num` não é a da tentativa esperada. A validação por `agent_id`
    /// não pega este caso; a numeração por tentativa, sim.
    WrongAttemptBase {
        expected_base: u32,
        foreign_chunks: usize,
    },
}

/// Valida que todos os chunks pertencem à tentativa válida.
///
/// `assigned_agent` é o agente dono do estado terminal. Vazio = informação
/// ausente (caminho legado): a validação é pulada, sem inventar identidade.
/// Chunks de outro agente são de tentativa obsoleta: aceitar produz artefato
/// contaminado (medido no observador do O-4b: A publica `seq=0`, B publica
/// `seq=1,2` no mesmo `task_id`).
/// FIX09: valida também a **base de `seq_num`** da tentativa — chunks de
/// outra tentativa do mesmo agente (base diferente) são rejeitados.
pub fn validate_attempt_outputs_from(
    outputs: &[Arc<TaskOutput>],
    assigned_agent: &str,
    base: u32,
) -> Result<(), OutputIncomplete> {
    let foreign = outputs
        .iter()
        .filter(|o| !dds_contract::attempt::belongs_to_attempt(o.seq_num, base))
        .count();
    if foreign > 0 {
        return Err(OutputIncomplete::WrongAttemptBase {
            expected_base: base,
            foreign_chunks: foreign,
        });
    }
    validate_attempt_outputs(outputs, assigned_agent)
}

pub fn validate_attempt_outputs(
    outputs: &[Arc<TaskOutput>],
    assigned_agent: &str,
) -> Result<(), OutputIncomplete> {
    if assigned_agent.is_empty() {
        return Ok(());
    }
    let foreign = outputs
        .iter()
        .filter(|o| o.agent_id != assigned_agent)
        .count();
    if foreign > 0 {
        return Err(OutputIncomplete::MixedAttempts {
            expected_agent: assigned_agent.to_string(),
            foreign_chunks: foreign,
        });
    }
    Ok(())
}

/// Um `DONE` com `retry_count` MENOR que o já observado para o mesmo
/// `task_id` é resultado de tentativa obsoleta.
pub fn is_obsolete_retry(seen_retry: u32, incoming_retry: u32) -> bool {
    incoming_retry < seen_retry
}

/// FIX12: bytes contabilizados de um conjunto de chunks de `TaskOutput`
/// (conteúdo + chaves + overhead fixo), mesma conta do cache.
pub fn output_bytes_of(outputs: &[Arc<TaskOutput>]) -> u64 {
    outputs
        .iter()
        .map(|o| (o.content.len() + o.task_id.len() + o.agent_id.len() + 32) as u64)
        .sum()
}

/// Teto de bytes de output do workflow estourado (FIX12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputBudgetExceeded {
    pub workflow: String,
    pub task_id: String,
    pub total: u64,
    pub limit: u64,
}

/// Orçamento de bytes de `TaskOutput` por workflow (FIX12).
///
/// O cache do dataspace é chaveado por `task_id` e já tem tetos por task e
/// por processo; o limite por workflow vive no engine, que conhece o
/// mapeamento task → workflow. Cada task é contada UMA vez (o watcher
/// relê os outputs enquanto o stream não está completo).
#[derive(Debug, Default)]
pub struct WorkflowOutputBudget {
    limit: u64,
    per_workflow: HashMap<String, u64>,
    accounted: HashSet<String>,
}

impl WorkflowOutputBudget {
    pub fn new(limit: u64) -> Self {
        Self {
            limit,
            per_workflow: HashMap::new(),
            accounted: HashSet::new(),
        }
    }

    /// Conta os bytes de uma task (uma vez) e devolve o total do workflow;
    /// estourar o teto é erro tipado — nunca truncar em silêncio.
    pub fn account(
        &mut self,
        workflow: &str,
        task_id: &str,
        bytes: u64,
    ) -> Result<u64, OutputBudgetExceeded> {
        if !self.accounted.insert(format!("{workflow}:{task_id}")) {
            return Ok(self.per_workflow.get(workflow).copied().unwrap_or(0));
        }
        let total = self.per_workflow.entry(workflow.to_string()).or_insert(0);
        *total = total.saturating_add(bytes);
        if *total > self.limit {
            return Err(OutputBudgetExceeded {
                workflow: workflow.to_string(),
                task_id: task_id.to_string(),
                total: *total,
                limit: self.limit,
            });
        }
        Ok(*total)
    }

    pub fn total_of(&self, workflow: &str) -> u64 {
        self.per_workflow.get(workflow).copied().unwrap_or(0)
    }

    pub fn limit(&self) -> u64 {
        self.limit
    }
}

/// Serializa `messages_json` preservando papéis, no MESMO formato dos
/// baselines (`baselines/systems/assembly.py::build_messages`):
/// `system` opcional + uma mensagem `user` por item (ENTRADA e saídas
/// anteriores, na ordem).
pub fn build_messages_json(system: Option<&str>, user_messages: &[String]) -> String {
    let mut msgs: Vec<serde_json::Value> = Vec::with_capacity(user_messages.len() + 1);
    if let Some(s) = system {
        if !s.trim().is_empty() {
            msgs.push(serde_json::json!({"role": "system", "content": s}));
        }
    }
    for m in user_messages {
        msgs.push(serde_json::json!({"role": "user", "content": m}));
    }
    serde_json::to_string(&msgs).unwrap_or_else(|_| "[]".to_string())
}

/// Monta as mensagens de usuário de um nó: `ENTRADA` + uma mensagem por
/// artefato de entrada, no formato `"{rótulo}: {conteúdo}"` — o mesmo dos
/// baselines. O rótulo é escolhido por quem monta: o engine usa
/// `produtor.saída` (referência completa do input declarado).
pub fn build_user_messages(entry: &str, artifacts: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::with_capacity(artifacts.len() + 1);
    out.push(format!("ENTRADA: {entry}"));
    for (label, content) in artifacts {
        out.push(format!("{label}: {content}"));
    }
    out
}

/// Monta o conteúdo do artefato de uma task terminal a partir dos chunks de
/// `TaskOutput`.
///
/// Os engines publicam DELTAS: `is_final` marca a COMPLETUDE do stream, não
/// carrega o conteúdo completo. Concatenar apenas os chunks `is_final`
/// truncava toda resposta em streaming ao último delta — defeito encontrado
/// na paridade M6/G19 (o artefato guardava só a segunda metade do reply e o
/// prompt dos nós consumidores perdia o resto).
///
/// Regras:
/// 1. dedup por `seq_num` (chave do contrato `(task_id, seq_num)`);
/// 2. ordena por `seq_num` (o pool de writers pode entregar fora de ordem);
/// 3. exige contiguidade a partir de 0 — buraco é stream incompleto;
/// 4. exige ao menos um chunk `is_final`;
/// 5. concatena TODOS os chunks.
///
/// Monta o artefato exigindo contiguidade **a partir da base** da tentativa
/// (FIX09). Com `base = 0` equivale ao comportamento anterior.
pub fn assemble_task_output_from(
    outputs: &[Arc<TaskOutput>],
    base: u32,
) -> Result<String, OutputIncomplete> {
    let mut by_seq: BTreeMap<u32, &Arc<TaskOutput>> = BTreeMap::new();
    for o in outputs {
        by_seq.insert(o.seq_num, o);
    }
    if by_seq.is_empty() {
        return Err(OutputIncomplete::NoFinalChunk);
    }
    // Pré-aloca o total exato: sem isso o `push_str` cresce por duplicação
    // (~20 realocações + ~2× memcpy para um stream de 4 MB).
    let total_len: usize = by_seq.values().map(|o| o.content.len()).sum();
    let mut content = String::with_capacity(total_len);
    let mut has_final = false;
    // `by_seq` itera em ordem crescente de `seq_num`: o esperado avança a
    // partir da base da tentativa (contiguidade dentro da tentativa).
    let mut expected = base;
    for (seq, o) in by_seq.iter() {
        if *seq != expected {
            return Err(OutputIncomplete::SeqGap {
                expected,
                got: *seq,
            });
        }
        has_final |= o.is_final;
        content.push_str(&o.content);
        expected = expected.saturating_add(1);
    }
    if !has_final {
        return Err(OutputIncomplete::NoFinalChunk);
    }
    Ok(content)
}

/// Monta o artefato a partir de `seq_num` 0 (compatibilidade: producers
/// legados e a primeira tentativa).
pub fn assemble_task_output(outputs: &[Arc<TaskOutput>]) -> Result<String, OutputIncomplete> {
    assemble_task_output_from(outputs, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(seq: u32, content: &str, is_final: bool) -> Arc<TaskOutput> {
        Arc::new(TaskOutput {
            task_id: "laya1-t".into(),
            seq_num: seq,
            content: content.into(),
            is_final,
            finish_reason: if is_final { 1 } else { 0 },
            agent_id: "agent-01".into(),
            token_count: 1,
            emitted_at_ns: 0,
        })
    }

    /// Regressão M6/G19: o artefato é a concatenação de TODOS os deltas.
    #[test]
    fn concatenates_every_delta_in_seq_order() {
        // entregue fora de ordem de propósito (pool de writers)
        let chunks = vec![out(2, "C", true), out(0, "A", false), out(1, "B", false)];
        assert_eq!(assemble_task_output(&chunks).expect("completo"), "ABC");
    }

    #[test]
    fn single_final_chunk_keeps_working() {
        let chunks = vec![out(0, "TUDO", true)];
        assert_eq!(assemble_task_output(&chunks).expect("completo"), "TUDO");
    }

    #[test]
    fn missing_final_chunk_is_incomplete() {
        let chunks = vec![out(0, "A", false), out(1, "B", false)];
        assert_eq!(
            assemble_task_output(&chunks),
            Err(OutputIncomplete::NoFinalChunk)
        );
        assert_eq!(
            assemble_task_output(&[]),
            Err(OutputIncomplete::NoFinalChunk)
        );
    }

    #[test]
    fn seq_gap_is_incomplete_never_truncated() {
        let chunks = vec![out(0, "A", false), out(2, "C", true)];
        assert_eq!(
            assemble_task_output(&chunks),
            Err(OutputIncomplete::SeqGap {
                expected: 1,
                got: 2
            })
        );
    }

    #[test]
    fn duplicated_seq_num_is_deduplicated() {
        let chunks = vec![out(0, "A", false), out(0, "A", false), out(1, "B", true)];
        assert_eq!(assemble_task_output(&chunks).expect("completo"), "AB");
    }

    fn out_from(seq: u32, content: &str, is_final: bool, agent: &str) -> Arc<TaskOutput> {
        Arc::new(TaskOutput {
            task_id: "laya1-t".into(),
            seq_num: seq,
            content: content.into(),
            is_final,
            finish_reason: if is_final { 1 } else { 0 },
            agent_id: agent.into(),
            token_count: 1,
            emitted_at_ns: 0,
        })
    }

    /// O-4b: o observador mediu A publicando `seq=0` e B publicando
    /// `seq=1,2` no MESMO `task_id` após requeue. Aceitar isso produziria
    /// artefato contaminado por duas execuções.
    #[test]
    fn chunks_from_another_attempt_are_rejected() {
        let chunks = vec![
            out_from(0, "A0", false, "o4b-a"),
            out_from(1, "B1", false, "o4b-b"),
            out_from(2, "B2", true, "o4b-b"),
        ];
        assert_eq!(
            validate_attempt_outputs(&chunks, "o4b-b"),
            Err(OutputIncomplete::MixedAttempts {
                expected_agent: "o4b-b".to_string(),
                foreign_chunks: 1,
            })
        );
    }

    #[test]
    fn single_attempt_outputs_are_accepted() {
        let chunks = vec![
            out_from(0, "B0", false, "o4b-b"),
            out_from(1, "B1", true, "o4b-b"),
        ];
        assert!(validate_attempt_outputs(&chunks, "o4b-b").is_ok());
    }

    /// FIX09: a base da tentativa deriva do `retry_count` e a montagem exige
    /// contiguidade a partir dela (não de 0).
    #[test]
    fn attempt_base_derives_from_retry_count_and_assembly_starts_at_it() {
        assert_eq!(dds_contract::attempt::seq_base(0), 0);
        let base = dds_contract::attempt::seq_base(1);
        assert_eq!(base, dds_contract::attempt::ATTEMPT_SEQ_STRIDE);
        assert!(dds_contract::attempt::belongs_to_attempt(base, base));
        assert!(!dds_contract::attempt::belongs_to_attempt(base - 1, base));
        assert!(!dds_contract::attempt::belongs_to_attempt(0, base));

        // entregue fora de ordem (pool de writers): monta a partir da base
        let chunks = vec![
            out(base + 2, "C", true),
            out(base, "A", false),
            out(base + 1, "B", false),
        ];
        assert_eq!(
            assemble_task_output_from(&chunks, base).expect("completo"),
            "ABC"
        );

        // buraco DENTRO da tentativa é falha tipada
        let gap = vec![out(base, "A", false), out(base + 2, "C", true)];
        assert_eq!(
            assemble_task_output_from(&gap, base),
            Err(OutputIncomplete::SeqGap {
                expected: base + 1,
                got: base + 2,
            })
        );

        // compatibilidade: a primeira tentativa (base 0) e a API antiga
        let legacy = vec![out(0, "A", false), out(1, "B", true)];
        assert_eq!(assemble_task_output(&legacy).expect("completo"), "AB");
        assert_eq!(
            assemble_task_output_from(&legacy, 0).expect("completo"),
            "AB"
        );
    }

    /// FIX09: chunks de outra TENTATIVA do **mesmo** agente são rejeitados
    /// pela base de `seq_num` — a validação por `agent_id` não pega este caso.
    #[test]
    fn chunks_from_another_attempt_of_the_same_agent_are_rejected() {
        let base = dds_contract::attempt::seq_base(1);
        // tentativa anterior (base 0) do MESMO agente
        let old = vec![
            out_from(0, "A0", false, "agent-01"),
            out_from(1, "A1", true, "agent-01"),
        ];
        assert_eq!(
            validate_attempt_outputs_from(&old, "agent-01", base),
            Err(OutputIncomplete::WrongAttemptBase {
                expected_base: base,
                foreign_chunks: 2,
            })
        );
        // a validação antiga (só agent_id) aceita — é exatamente a lacuna
        assert!(validate_attempt_outputs(&old, "agent-01").is_ok());

        // tentativa correta: base certa e agente certo
        let current = vec![
            out_from(base, "B0", false, "agent-01"),
            out_from(base + 1, "B1", true, "agent-01"),
        ];
        assert!(validate_attempt_outputs_from(&current, "agent-01", base).is_ok());

        // base certa, agente errado: continua sendo MixedAttempts
        assert!(matches!(
            validate_attempt_outputs_from(&current, "outro-agente", base),
            Err(OutputIncomplete::MixedAttempts { .. })
        ));
    }

    /// Caminho legado sem `assigned_agent`: a validação é pulada, sem inventar
    /// identidade (compatibilidade).
    #[test]
    fn empty_assigned_agent_keeps_legacy_behaviour() {
        let chunks = vec![
            out_from(0, "A0", false, "o4b-a"),
            out_from(1, "B1", true, "o4b-b"),
        ];
        assert!(validate_attempt_outputs(&chunks, "").is_ok());
    }

    #[test]
    fn obsolete_retry_is_detected() {
        assert!(is_obsolete_retry(2, 1));
        assert!(!is_obsolete_retry(1, 1));
        assert!(!is_obsolete_retry(1, 2));
    }

    /// FIX12: o orçamento de output por workflow conta cada task UMA vez,
    /// isola workflows e falha de forma tipada ao estourar o teto.
    #[test]
    fn workflow_output_budget_counts_once_and_is_typed() {
        let mut b = WorkflowOutputBudget::new(100);
        assert_eq!(b.account("wf1", "t1", 60).unwrap(), 60);
        // replay da mesma task (o watcher relê os outputs) não conta de novo
        assert_eq!(b.account("wf1", "t1", 60).unwrap(), 60);
        // outro workflow é isolado
        assert_eq!(b.account("wf2", "t9", 90).unwrap(), 90);
        // estourar o teto do workflow é erro tipado
        let err = b.account("wf1", "t2", 60).unwrap_err();
        assert_eq!(err.total, 120);
        assert_eq!(err.limit, 100);
        assert_eq!(err.workflow, "wf1");
        assert_eq!(b.total_of("wf1"), 120, "o total permanece registrado");
        assert_eq!(b.limit(), 100);

        // bytes por chunk: conteúdo + chaves + overhead fixo (32)
        let outs = vec![out(0, "abcd", false), out(1, "ef", true)];
        let expected = (4 + "laya1-t".len() + "agent-01".len() + 32)
            + (2 + "laya1-t".len() + "agent-01".len() + 32);
        assert_eq!(output_bytes_of(&outs), expected as u64);
    }

    /// FIX10 — drain do outbox de ponta a ponta: um crash entre a decisão
    /// terminal e a publicação deixa entradas PENDENTES no journal; o
    /// processo seguinte recupera o workflow e o drain publica o que ficou
    /// pendente (at-least-once), sem republicar depois.
    #[cfg(feature = "dds")]
    /// P2 (review de 2026-12-18): o coletor incremental re-oferecia ao
    /// journal, a cada tick, TODOS os chunks retidos no cache de TODAS as
    /// tasks já vistas — um INSERT por chunk por tick, para sempre. Cada
    /// chunk passa a entrar uma vez; entrega fora de ordem segue suportada.
    #[tokio::test]
    async fn collect_outputs_offers_each_chunk_once() {
        let dir = std::env::temp_dir().join(format!("wf-collect-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ds = Arc::new(dds_dataspace::in_memory::InMemoryDataSpace::new());
        let ws = Arc::new(dds_dataspace::workflow_space::InMemoryWorkflowSpace::new(
            dds_dataspace::workflow_space::WorkflowSpaceLimits::default(),
        ));
        let journal = Journal::open(&dir).unwrap();
        let mut rt = EngineRuntime::new(
            ds.clone(),
            ws,
            journal,
            Box::new(crate::engine::DirectTemplatePlanner),
            RuntimeConfig::default(),
        );
        rt.task_index.insert("t1".into(), ("wf".into(), "a".into()));

        let push = |seq: u32, content: &'static str| TaskOutput {
            task_id: "t1".into(),
            seq_num: seq,
            content: content.into(),
            ..Default::default()
        };
        // Fora de ordem de propósito (pool de writers).
        for (seq, content) in [(2, "C"), (0, "A"), (1, "B")] {
            ds.write_task_output(push(seq, content)).await.unwrap();
        }
        assert_eq!(rt.tick_collect_outputs().await.unwrap(), 3);
        // Janela inalterada: nada a oferecer.
        assert_eq!(rt.tick_collect_outputs().await.unwrap(), 0);
        assert_eq!(rt.tick_collect_outputs().await.unwrap(), 0);

        // Chunks atrasados, um deles com seq menor que o maior já visto:
        // entram uma vez cada.
        ds.write_task_output(push(4, "E")).await.unwrap();
        ds.write_task_output(push(3, "D")).await.unwrap();
        assert_eq!(rt.tick_collect_outputs().await.unwrap(), 2);
        assert_eq!(rt.tick_collect_outputs().await.unwrap(), 0);
        let stored: Vec<u32> = rt
            .journal
            .chunks_for("wf", "a", 1)
            .unwrap()
            .iter()
            .map(|c| c.seq_num)
            .collect();
        assert_eq!(stored, [0, 1, 2, 3, 4]);
        let collected = rt.collected.get("t1").unwrap();
        assert_eq!(collected.offered, [0, 1, 2, 3, 4]);
        assert!(!collected.closed);

        // Task observada terminal: o coletor fecha a task e libera o que
        // retinha, mesmo se um chunk aparecer depois (a entrega final é do
        // handler de terminal).
        ds.write_task(Task {
            task_id: "t1".into(),
            status: TS_DONE,
            ..Default::default()
        })
        .await
        .unwrap();
        rt.tick_watch_tasks().await.unwrap();
        let collected = rt.collected.get("t1").unwrap();
        assert!(collected.closed, "task DONE não foi fechada no coletor");
        assert!(
            collected.offered.is_empty(),
            "o estado de coleta de uma task fechada deve sair: {:?}",
            collected.offered
        );
        ds.write_task_output(push(5, "F")).await.unwrap();
        assert_eq!(rt.tick_collect_outputs().await.unwrap(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn outbox_drain_publishes_pending_state_after_recovery() {
        let dir = std::env::temp_dir().join(format!("wf-drain-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let deadline_ns = now_ns() + 3_600_000_000_000;
        let plan_json = serde_json::json!({
            "planner_id": "direct",
            "planner_revision": "v1",
            "planner_tokens": 0,
            "nodes": [{
                "node_id": "a",
                "kind": "inference",
                "required_capabilities": [],
                "model_id": "m",
                "target_agent_id": "",
                "prompt_template": "oi",
                "dependencies": [],
                "output_names": ["out"],
                "inputs": [],
                "max_attempts": 1,
                "max_tokens": 16,
                "max_output_bytes": 1024,
                "deadline_ns": deadline_ns,
                "priority": 5,
                "side_effect_key": ""
            }]
        })
        .to_string();

        // 1) "processo anterior": decisão terminal gravada (journal) e
        //    entrada de outbox PENDENTE — a publicação não chegou a sair.
        {
            let j = Journal::open(&dir).unwrap();
            j.admit_workflow(
                "wf-d", "req-1", "dec-1", "hash-1", "accept", 1_000, 100, "prompt", 1, 9, 1, 1, 1,
                1, "",
            )
            .unwrap();
            let hash = format!("{:x}", Sha256::digest(plan_json.as_bytes()));
            j.save_plan("wf-d", 1, &hash, &plan_json).unwrap();
            j.outbox_append(
                &|_| Ok(()),
                "wf-d",
                "publish_state",
                r#"{"node":"a","status":"done"}"#,
            )
            .unwrap();
            assert_eq!(j.outbox_pending().unwrap().len(), 1);
        } // journal fechado = crash simulado

        // 2) "processo novo": runtime recupera e drena.
        let ds = Arc::new(dds_dataspace::in_memory::InMemoryDataSpace::new());
        let ws = Arc::new(dds_dataspace::workflow_space::InMemoryWorkflowSpace::new(
            dds_dataspace::workflow_space::WorkflowSpaceLimits::default(),
        ));
        let journal = Journal::open(&dir).unwrap();
        let mut rt = EngineRuntime::new(
            ds,
            ws.clone(),
            journal,
            Box::new(crate::engine::DirectTemplatePlanner),
            RuntimeConfig::default(),
        );

        let recovered = rt.recover_from_journal().await.unwrap();
        assert_eq!(recovered, 1, "o workflow tem de ser recuperado do journal");

        // Antes do drain NADA foi publicado: a decisão ficou só no journal.
        assert!(
            ws.read_state("wf-d", 1).await.unwrap().is_none(),
            "nao deveria haver projecao de estado antes do drain"
        );

        let published = rt.drain_outbox().await.unwrap();
        assert_eq!(published, 1, "a entrada pendente tem de ser publicada");

        let state = ws.read_state("wf-d", 1).await.unwrap();
        assert!(
            state.is_some(),
            "a projeção de estado tem de existir no espaço de workflow"
        );

        // at-least-once: o segundo drain não republica nada
        assert_eq!(rt.drain_outbox().await.unwrap(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// FIX10 — lado FILHO do teste com kill real: só age com
    /// `TESE_CRASH_CHILD_DIR` no ambiente (o pai a define ao lançar o
    /// subprocesso). Grava a decisão terminal + outbox e depois **nunca
    /// termina** — o pai mata o processo.
    #[test]
    fn crash_child_writes_terminal_and_hangs() {
        let Some(dir) = std::env::var_os("TESE_CRASH_CHILD_DIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let plan_json = crash_plan_json();
        let j = Journal::open(&dir).expect("filho abre o journal");
        j.admit_workflow(
            "wf-k", "req-k", "dec-k", "hash-k", "accept", 1_000, 100, "prompt", 1, 9, 1, 1, 1, 1,
            "",
        )
        .expect("admissão");
        let hash = format!("{:x}", Sha256::digest(plan_json.as_bytes()));
        j.save_plan("wf-k", 1, &hash, &plan_json).expect("plano");
        j.outbox_append(
            &|_| Ok(()),
            "wf-k",
            "publish_state",
            r#"{"node":"a","status":"done"}"#,
        )
        .expect("outbox");
        std::fs::write(dir.join("child.ready"), "ok").expect("marcador");
        // nunca termina: o pai mata o processo (crash real, sem cleanup)
        std::thread::sleep(std::time::Duration::from_secs(120));
    }

    fn crash_plan_json() -> String {
        serde_json::json!({
            "planner_id": "direct",
            "planner_revision": "v1",
            "planner_tokens": 0,
            "nodes": [{
                "node_id": "a",
                "kind": "inference",
                "required_capabilities": [],
                "model_id": "m",
                "target_agent_id": "",
                "prompt_template": "oi",
                "dependencies": [],
                "output_names": ["out"],
                "inputs": [],
                "max_attempts": 1,
                "max_tokens": 16,
                "max_output_bytes": 1024,
                "deadline_ns": now_ns() + 3_600_000_000_000,
                "priority": 5,
                "side_effect_key": ""
            }]
        })
        .to_string()
    }

    /// FIX10 — crash **real**: o processo que decide o terminal é morto com
    /// `kill` depois de gravar journal + outbox (sem nenhum cleanup). O
    /// processo seguinte recupera o workflow, drena a entrada pendente e
    /// publica a projeção — e o segundo drain não republica.
    #[cfg(feature = "dds")]
    #[tokio::test]
    async fn outbox_drain_recovers_after_a_real_process_kill() {
        let dir = std::env::temp_dir().join(format!("wf-kill-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let exe = std::env::current_exe().unwrap();
        let mut child = std::process::Command::new(exe)
            .args([
                "--exact",
                "runtime::tests::crash_child_writes_terminal_and_hangs",
                "--test-threads=1",
            ])
            .env("TESE_CRASH_CHILD_DIR", &dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("lançar o processo filho");

        let ready = dir.join("child.ready");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !ready.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "o filho não sinalizou que gravou a decisão terminal"
            );
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        // KILL REAL: sem destructors, sem flush, sem unlock explícito.
        child.kill().expect("matar o filho");
        let status = child.wait().expect("filho terminou");
        assert!(!status.success(), "o filho deveria ter sido morto");

        let ds = Arc::new(dds_dataspace::in_memory::InMemoryDataSpace::new());
        let ws = Arc::new(dds_dataspace::workflow_space::InMemoryWorkflowSpace::new(
            dds_dataspace::workflow_space::WorkflowSpaceLimits::default(),
        ));
        // O lock de instância é por handle: morto o processo, o SO libera.
        let journal = Journal::open(&dir).expect("reabrir o journal após o kill");
        assert_eq!(
            journal.outbox_pending().unwrap().len(),
            1,
            "a entrada pendente sobreviveu ao kill"
        );
        let mut rt = EngineRuntime::new(
            ds,
            ws.clone(),
            journal,
            Box::new(crate::engine::DirectTemplatePlanner),
            RuntimeConfig::default(),
        );
        assert_eq!(rt.recover_from_journal().await.unwrap(), 1);
        assert!(ws.read_state("wf-k", 1).await.unwrap().is_none());
        assert_eq!(rt.drain_outbox().await.unwrap(), 1);
        assert!(ws.read_state("wf-k", 1).await.unwrap().is_some());
        assert_eq!(rt.drain_outbox().await.unwrap(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M4: o formato é o MESMO dos baselines
    /// (`baselines/systems/assembly.py::build_messages`): system + `ENTRADA`
    /// + uma mensagem por saída anterior, na ordem.
    #[test]
    fn user_messages_follow_the_baseline_shape() {
        let msgs = build_user_messages(
            "texto da entrada",
            &[
                ("analysis".to_string(), "conteudo A".to_string()),
                ("review".to_string(), "conteudo B".to_string()),
            ],
        );
        assert_eq!(
            msgs,
            vec![
                "ENTRADA: texto da entrada".to_string(),
                "analysis: conteudo A".to_string(),
                "review: conteudo B".to_string(),
            ]
        );
    }

    #[test]
    fn messages_json_preserves_roles_and_order() {
        let user = build_user_messages("entrada", &[("analysis".to_string(), "A".to_string())]);
        let json = build_messages_json(Some("instrucao"), &user);
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("json valido");
        let arr = parsed.as_array().expect("array");
        assert_eq!(arr.len(), 3);
        assert_eq!(arr[0]["role"], "system");
        assert_eq!(arr[0]["content"], "instrucao");
        assert_eq!(arr[1]["role"], "user");
        assert_eq!(arr[1]["content"], "ENTRADA: entrada");
        assert_eq!(arr[2]["role"], "user");
        assert_eq!(arr[2]["content"], "analysis: A");
    }

    #[test]
    fn messages_json_without_system_has_only_user_messages() {
        let user = build_user_messages("entrada", &[]);
        let json = build_messages_json(None, &user);
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("json valido");
        let arr = parsed.as_array().expect("array");
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["role"], "user");
        assert_eq!(arr[0]["content"], "ENTRADA: entrada");
    }

    /// P2 (review de 2026-12-18): workflow sem registro carregado é erro
    /// tipado (`UnknownWorkflow`), não pânico — eram dez `expect("wf")`.
    #[test]
    fn workflow_sem_registro_e_erro_tipado() {
        let mut workflows: HashMap<String, WfRuntime> = HashMap::new();
        match workflow_mut(&mut workflows, "wf-fantasma") {
            Err(RuntimeError::UnknownWorkflow(id)) => assert_eq!(id, "wf-fantasma"),
            other => panic!("esperava UnknownWorkflow, veio {:?}", other.map(|_| ())),
        }
    }
}
