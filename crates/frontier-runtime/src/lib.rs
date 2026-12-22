//! Runtime do caminho de fronteira (B3, decisao: nova crate).
//!
//! O `wf-run` do workflow-engine continua servindo o caminho legado. Este
//! runtime faz o mesmo loop do engine, mas com:
//! - o adaptador Luna (`LunaPlannerAdapter`) no lugar do planner direto/LLM;
//! - a politica de admissao de fronteira (catalogo rev 2 + pin);
//! - o consumo do `Workflow.Request` v2 (diretivas canonicas).
//!
//! Nao ha ciclo: frontier-runtime depende de workflow-engine E de
//! luna-planner; nenhum dos dois depende deste.
//!
//! A crate é **exclusiva para a feature `dds`**: o runtime do engine
//! (`workflow_engine::runtime`) é gated por `dds`, e o binário `luna-run`
//! exige `dds`. Sem a feature, a lib fica vazia (compila, mas não expõe API).

#![cfg(feature = "dds")]

use anyhow::{Context, Result};
use dds_contract::workflow_v3::dds_llm_workflow_v3::TierDirective;
use dds_dataspace::api::DataSpaceApi;
use dds_dataspace::workflow_space::WorkflowSpaceApi;
use dds_dataspace::workflow_space_v2::WorkflowSpaceV2Api;
use dds_dataspace::workflow_space_v3::WorkflowSpaceV3Api;
use luna_planner::adapter::{AdapterConfig, LunaPlannerAdapter};
use luna_planner::adapter_v2::{AdapterConfigV2, LunaPlannerAdapterV2};
use luna_planner::backend::MockBackend;
use luna_planner::backend_openrouter::{MockBackendV2, OpenRouterLunaBackend, PlannerBackendV2};
use luna_planner::compiler_v2::CompiledPlanV2;
use luna_planner::plan_meta::{approval_state_for, to_plan_meta, PlanMetaContext};
use luna_planner::prompt::{AgentEntry, ToolEntry};
use luna_planner::proposal::PlanProposal;
use luna_planner::proposal_v2::PlanProposalV2;
use luna_planner::request::{AdminPolicy, WorkflowRequest};
use luna_planner::request_v2::TierChoice;
use luna_planner::wire::{frontier_decision_policy, workflow_id_for, FRONTIER_CATALOG_REVISION};
use openrouter::{Budget, ModelCatalog, OpenRouterConfig};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use workflow_engine::engine::Planner;
use workflow_engine::journal::Journal;
use workflow_engine::runtime::{EngineRuntime, RuntimeConfig};

/// Mapa de requests canônicos por workflow (chave = workflow_id derivado).
pub type RequestsMap = Arc<Mutex<HashMap<String, WorkflowRequest>>>;
/// Mapa de tier do usuário por workflow (imutável para o modelo).
pub type TiersMap = Arc<Mutex<HashMap<String, TierChoice>>>;
/// Mapa de planos compilados v2 por workflow (fonte do `Workflow.PlanMeta`).
pub type CompiledMap = Arc<Mutex<HashMap<String, CompiledPlanV2>>>;

/// Peças do planner selecionado (adaptador + mapas + teto do catálogo).
struct PlannerWiring {
    planner: Box<dyn Planner>,
    requests: RequestsMap,
    tiers: Option<TiersMap>,
    compiled: Option<CompiledMap>,
    catalog_cap: Option<u16>,
}

/// Qual planner usar.
pub enum PlannerKind {
    /// Luna via OpenRouter (caminho ativo cloud-only; exige
    /// --allow-paid-api e teto). Produz plan-proposal.v2 com tier por nó.
    Luna,
    /// Proposta v2 fixa (testes offline do caminho ativo; nunca chama rede).
    MockV2(PlanProposalV2),
    /// Proposta v1 fixa (caminho legado/histórico, sem tier; nunca chama rede).
    MockV1(PlanProposal),
}

/// Configuracao do runtime de fronteira.
pub struct FrontierRunConfig {
    pub journal_dir: PathBuf,
    pub planner: PlannerKind,
    /// Pin de calibracao: sem ele, a decisao fica em shadow e nada materializa.
    pub calibration_pin: Option<String>,
    pub catalog_revision: u32,
    pub budget_micro_usd: u64,
    pub allow_paid: bool,
    pub env_file: PathBuf,
    pub model: String,
    pub reasoning_effort: String,
    pub max_retries: u32,
    pub timeout_ms: u64,
    pub agents: Vec<AgentEntry>,
    pub tools: Vec<ToolEntry>,
    pub timeout_s: u64,
    pub expect: usize,
    /// Catálogo de modelos (tier -> modelo). Obrigatório no caminho v2.
    pub catalog_path: PathBuf,
    /// Tier do usuário (imutável para o modelo). Enquanto o tier não viaja
    /// no wire (W4), vem da configuração do runtime.
    pub user_tier: TierChoice,
    /// Teto de bytes do prompt montado por nó (None = default do engine).
    pub max_prompt_bytes: Option<usize>,
    /// Teto de nós em voo por workflow (None = sem teto).
    pub max_parallelism: Option<u16>,
    /// Teto AGREGADO de tokens do plano (`executor_max_tokens`). Precisa ser o
    /// MESMO valor usado no intent publicado, senão o validador do DAG rejeita
    /// o plano ("orçamento agregado excedido").
    pub max_tokens: Option<u32>,
    /// Teto EXPLÍCITO de saída por nó (REQ-TOKEN-001). Quando presente, o
    /// compilador usa este valor e o valida contra o agregado — se não couber,
    /// a compilação FALHA (nunca reduz em silêncio). `None` preserva a
    /// derivação legada `(agregado - planner) / nós`.
    pub node_max_tokens: Option<u32>,
    /// Perfil de geração (REQ-TOKEN-002): `standard-16k`, `standard-32k`,
    /// `extended-64k`, `stress-128k`, `model-max`. Define o teto por nó
    /// quando `node_max_tokens` não é informado.
    pub generation_profile: Option<String>,
    /// Ledger financeiro da campanha (M1). Quando presente, a reserva do
    /// planner é autoritativa e fail-closed.
    pub ledger_path: Option<PathBuf>,
    /// Identificador da campanha no ledger.
    pub campaign_id: String,
    /// Perfil financeiro no ledger.
    pub ledger_profile: String,
}

impl Default for FrontierRunConfig {
    fn default() -> Self {
        Self {
            journal_dir: PathBuf::from("/tmp/luna-run-journal"),
            planner: PlannerKind::Luna,
            calibration_pin: None,
            catalog_revision: FRONTIER_CATALOG_REVISION,
            budget_micro_usd: 0,
            allow_paid: false,
            env_file: PathBuf::from(".env"),
            model: "gpt-6-luna".into(),
            reasoning_effort: "none".into(),
            max_retries: 0,
            timeout_ms: 180_000,
            agents: vec![],
            tools: vec![],
            timeout_s: 300,
            expect: 1,
            catalog_path: PathBuf::from("config/models.openrouter.toml"),
            user_tier: TierChoice::Auto,
            max_prompt_bytes: None,
            max_parallelism: None,
            max_tokens: None,
            node_max_tokens: None,
            generation_profile: None,
            ledger_path: None,
            campaign_id: "default".to_string(),
            ledger_profile: "development".to_string(),
        }
    }
}

/// Carrega o catálogo de modelos (tier -> modelo). Sem catálogo válido o
/// caminho v2 não roda: o modelo de cada nó NUNCA vem do texto do LLM.
pub fn load_catalog(path: &std::path::Path) -> Result<ModelCatalog> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("catalogo de modelos ausente: {}", path.display()))?;
    ModelCatalog::from_toml(&text).map_err(|e| anyhow::anyhow!("catalogo invalido: {e}"))
}

/// Constrói o backend v2 do planejador (fail-closed para o modo pago).
///
/// O egress externo é SEMPRE o OpenRouter (`openrouter` crate): o
/// `frontier-openai` (Responses API direta) é research-only e não é usado
/// por este runtime.
pub fn build_backend_v2(
    cfg: &FrontierRunConfig,
    catalog: ModelCatalog,
) -> Result<Arc<dyn PlannerBackendV2>> {
    match &cfg.planner {
        PlannerKind::MockV2(proposal) => Ok(Arc::new(MockBackendV2::new(proposal.clone()))),
        PlannerKind::MockV1(_) => {
            anyhow::bail!("MockV1 usa o backend v1 (caminho legado)")
        }
        PlannerKind::Luna => {
            if !cfg.allow_paid {
                anyhow::bail!(
                    "RECUSADO: modo Luna exige --allow-paid-api (gasto nunca automatico)"
                );
            }
            if cfg.budget_micro_usd == 0 {
                anyhow::bail!("RECUSADO: modo Luna exige --budget-micro-usd > 0");
            }
            // M5: dupla chave de opt-in — a flag do CLI e o catalogo. Sem
            // `live_requests_enabled` no catalogo, nenhuma chamada real sai.
            if !catalog.openrouter.live_requests_enabled {
                anyhow::bail!(
                    "RECUSADO: o catalogo tem openrouter.live_requests_enabled = false; \
                     chamadas reais exigem opt-in explicito no catalogo, alem de --allow-paid-api"
                );
            }
            let or_cfg = OpenRouterConfig {
                max_retries: cfg.max_retries,
                live_requests_enabled: true,
                ..OpenRouterConfig::default()
            }
            .with_timeout(std::time::Duration::from_millis(cfg.timeout_ms));
            // M1: ledger autoritativo quando configurado (fail-closed).
            // TESE_REQUIRE_LEDGER=1 torna o ledger OBRIGATÓRIO (campanha).
            if cfg.ledger_path.is_none() && std::env::var("TESE_REQUIRE_LEDGER").is_ok() {
                anyhow::bail!(
                    "TESE_REQUIRE_LEDGER=1: o planner Luna exige --ledger (nenhuma chamada \
                     paga pode contornar a autorizacao financeira)"
                );
            }
            let budget = match &cfg.ledger_path {
                Some(path) => Budget::with_ledger(
                    cfg.budget_micro_usd,
                    openrouter::LedgerConfig {
                        path: path.clone(),
                        campaign_id: cfg.campaign_id.clone(),
                        profile: cfg.ledger_profile.clone(),
                        process_id: format!("luna-run-{}", std::process::id()),
                        holder: "luna-run".to_string(),
                        framework: "planner".to_string(),
                    },
                )
                .map_err(|e| anyhow::anyhow!("ledger: {e}"))?,
                None => {
                    tracing::warn!(
                        "planner Luna SEM ledger: protecao financeira limitada ao processo"
                    );
                    Budget::new(cfg.budget_micro_usd)
                }
            };
            let backend =
                OpenRouterLunaBackend::from_env_or_dotenv(or_cfg, budget, &cfg.env_file, catalog)
                    .map_err(|e| anyhow::anyhow!("openrouter: {e}"))?;
            Ok(Arc::new(backend))
        }
    }
}

/// Roda o loop do engine no caminho de fronteira.
///
/// Devolve as linhas de resumo (workflow, terminal, falha) no mesmo formato
/// do wf-run.
pub async fn run_frontier<DS, WS, V2, V3>(
    dataspace: Arc<DS>,
    wspace: Arc<WS>,
    v2space: Arc<V2>,
    v3space: Arc<V3>,
    cfg: FrontierRunConfig,
    seed: Option<FrontierSeed>,
) -> Result<Vec<serde_json::Value>>
where
    DS: DataSpaceApi + 'static,
    WS: WorkflowSpaceApi + 'static,
    V2: WorkflowSpaceV2Api + 'static,
    V3: WorkflowSpaceV3Api + 'static,
{
    // Adaptador conforme o caminho: v2 (OpenRouter + tier por nó) é o ATIVO;
    // MockV1 existe só para o caminho legado/histórico (sem tier).
    let PlannerWiring {
        planner,
        requests,
        tiers,
        compiled,
        catalog_cap,
    } = match &cfg.planner {
        PlannerKind::MockV1(proposal) => {
            let adapter = LunaPlannerAdapter::new(
                Arc::new(MockBackend::new(proposal.clone())),
                AdapterConfig {
                    agents: cfg.agents.clone(),
                    ..AdapterConfig::default()
                },
            );
            let requests = adapter.requests_handle();
            PlannerWiring {
                planner: Box::new(adapter),
                requests,
                tiers: None,
                compiled: None,
                catalog_cap: None,
            }
        }
        _ => {
            let catalog = load_catalog(&cfg.catalog_path)?;
            // M5: o teto de paralelismo do catalogo e autoridade.
            let catalog_cap = u16::try_from(catalog.limits.max_parallel_nodes).unwrap_or(u16::MAX);
            let backend = build_backend_v2(&cfg, catalog.clone())?;
            let adapter = LunaPlannerAdapterV2::new(
                backend,
                AdapterConfigV2 {
                    agents: cfg.agents.clone(),
                    tools: cfg.tools.clone(),
                    // Mesma política do intent publicado: o teto agregado tem
                    // de bater nos dois lados (compilador x validador do DAG).
                    policy: {
                        let mut policy = match cfg.max_tokens {
                            Some(mt) => AdminPolicy {
                                executor_max_tokens: mt,
                                ..AdminPolicy::default()
                            },
                            None => AdminPolicy::default(),
                        };
                        if let Some(node) = cfg.node_max_tokens {
                            policy.max_output_tokens_per_node = Some(node);
                        } else if let Some(name) = cfg.generation_profile.as_deref() {
                            let profile =
                                luna_planner::token_policy::GenerationProfile::from_name(name)
                                    .ok_or_else(|| {
                                        anyhow::anyhow!("perfil de geracao desconhecido: {name}")
                                    })?;
                            if let Some(limit) = profile.max_output_tokens() {
                                policy.max_output_tokens_per_node = Some(limit);
                            }
                        }
                        policy
                    },
                    ..AdapterConfigV2::with_catalog(catalog)
                },
            );
            let requests = adapter.requests_handle();
            let tiers = adapter.tiers_handle();
            let compiled = adapter.compiled_handle();
            PlannerWiring {
                planner: Box::new(adapter),
                requests,
                tiers: Some(tiers),
                compiled: Some(compiled),
                catalog_cap: Some(catalog_cap),
            }
        }
    };

    // Workflow.Request v2 -> mapa do adaptador (chave = workflow_id derivado)
    let mut v2_requests = v2space.subscribe_requests();
    let requests_task = requests.clone();
    let tiers_task = tiers.clone();
    let user_tier = cfg.user_tier;

    // W4: a diretiva de tier do usuário pode chegar pelo wire
    // (Workflow.TierDirective) e PREVALECE sobre o default da configuração.
    if let Some(tiers_map) = &tiers {
        let map = tiers_map.clone();
        let mut directives = v3space.subscribe_tier_directives();
        tokio::spawn(async move {
            use futures::StreamExt;
            while let Some(d) = directives.next().await {
                let choice = tier_choice_from_ordinal(d.tier);
                let workflow_id = workflow_id_for(&d.request_id.to_string());
                if let Ok(mut m) = map.lock() {
                    m.insert(workflow_id, choice);
                }
            }
        });
    }
    tokio::spawn(async move {
        use futures::StreamExt;
        while let Some(req) = v2_requests.next().await {
            let workflow_id = workflow_id_for(&req.request_id.to_string());
            if let Ok(mut map) = requests_task.lock() {
                map.insert(workflow_id.clone(), request_from_wire(&req));
            }
            // W4: enquanto o tier não viaja no wire (tópico v3), o tier do
            // usuário vem da configuração do runtime — e é imutável para o
            // modelo (o compilador v2 prevalece sobre a proposta).
            if let Some(t) = &tiers_task {
                if let Ok(mut map) = t.lock() {
                    map.insert(workflow_id, user_tier);
                }
            }
        }
    });

    let journal = Journal::open(&cfg.journal_dir)?;
    let mut decision_policy = frontier_decision_policy(cfg.calibration_pin.is_some());
    decision_policy.catalog_revision = cfg.catalog_revision;
    if let Some(pin) = &cfg.calibration_pin {
        decision_policy.calibration_pin = Some(pin.clone());
    }
    let mut rt_cfg = RuntimeConfig {
        decision_policy,
        // Proteção contra rajadas sub-milissegundo de wakeups (ex.: replay
        // TransientLocal de tasks antigas no domínio) queimando OUTPUT_WAIT_TICKS
        // antes de o chunk final chegar pelo tópico TaskOutput.
        output_wait_min_elapsed: std::time::Duration::from_secs(5),
        ..Default::default()
    };
    if let Some(bytes) = cfg.max_prompt_bytes {
        rt_cfg.max_prompt_bytes = bytes;
    }
    if let Some(par) = cfg.max_parallelism {
        rt_cfg.max_parallelism = Some(par);
    }
    if let Some(cap) = catalog_cap {
        rt_cfg.max_parallelism = Some(rt_cfg.max_parallelism.map_or(cap, |p| p.min(cap)));
    }

    let mut rt = EngineRuntime::new(dataspace.clone(), wspace.clone(), journal, planner, rt_cfg);
    let recovered = rt.recover_from_journal().await?;
    if recovered > 0 {
        tracing::info!(recovered, "workflows reidratados do journal");
    }

    // O cache de `TaskOutput` do engine só é alimentado por uma stream ativa:
    // sem este dreno, `tick_watch_tasks` lê zero outputs e os artefatos ficariam
    // vazios (achado no braço DDS da paridade offline). Além de drenar, cada
    // amostra recebida acorda o loop principal via `Notify` imediatamente (sem
    // esperar até 250 ms pelo próximo `tick`).
    let output_notify = Arc::new(tokio::sync::Notify::new());
    let output_notify_task = Arc::clone(&output_notify);
    let mut out_stream = dataspace.subscribe_task_outputs();
    let out_drain_handle = tokio::spawn(async move {
        use futures::StreamExt;
        while out_stream.next().await.is_some() {
            output_notify_task.notify_one();
        }
    });
    // Dreno dedicado de `Tasks` (mesmo padrão de `TaskOutput`): absorve rajadas
    // de histórico TransientLocal no cache sem disparar O(N) iterações de
    // `tick_scheduler`/`tick_watch_tasks` por amostra individual no `select!`.
    let task_notify = Arc::new(tokio::sync::Notify::new());
    let task_notify_task = Arc::clone(&task_notify);
    let mut task_stream = dataspace.subscribe_tasks();
    let task_drain_handle = tokio::spawn(async move {
        use futures::StreamExt;
        while task_stream.next().await.is_some() {
            task_notify_task.notify_one();
        }
    });
    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _out_drain_guard = AbortOnDrop(out_drain_handle);
    let _task_drain_guard = AbortOnDrop(task_drain_handle);

    let mut intents = wspace.subscribe_intents();
    let mut decisions = wspace.subscribe_decisions();
    let mut approvals = v2space.subscribe_approvals();
    // intent_revision por workflow (o PlanMeta correlaciona a revisão da
    // intenção que originou o plano).
    let mut intent_revs: HashMap<String, u32> = HashMap::new();

    // Semente DEPOIS das assinaturas (ver doc de `FrontierSeed`), REPUBLICADA
    // DENTRO do laço principal até o runtime admitir o workflow.
    //
    // Por que dentro do laço: os tópicos da fase 900 são `KeepLast(1)` sem
    // `DurabilityService` e o pareamento DDS é assíncrono — publicar uma única
    // vez logo após as assinaturas perde a amostra quando o reader ainda não
    // está pareado (medido no piloto cloud de 2026-12-09: 4 de 10 execuções sem
    // admissão, journal vazio). Mas `on_intent` só é chamado no laço: fora
    // dele o runtime nunca registra a intenção, `pending_intent_for` não casa
    // a decisão e NADA é admitido (defeito da tentativa anterior: 6/6 falhas).
    // `on_intent` ignora duplicatas, `on_decision` sai cedo em
    // `AdmitOutcome::Replay` e os caches v1 aceitam replay idêntico
    // reemitindo a amostra: republicar é idempotente.
    let mut seed_state: Option<(FrontierSeed, u32)> = seed.map(|s| (s, 0));
    let seed_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut seed_next_at = tokio::time::Instant::now();

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(cfg.timeout_s);
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(250));
    let mut done_count = 0usize;
    loop {
        let mut activity = false;
        // Republicação da semente (ver bloco acima): no máximo uma vez a cada
        // 200 ms, até a admissão ou até o prazo da republicação.
        let mut seed_done = false;
        if let Some((s, attempts)) = seed_state.as_mut() {
            let wf_id = s.intent.workflow_id.to_string();
            let admitted = rt.planner_call(&wf_id, 1).is_some();
            let expired = tokio::time::Instant::now() >= seed_deadline;
            if admitted || expired {
                if admitted {
                    tracing::info!(
                        request = %s.intent.request_id.to_string(),
                        attempts = *attempts,
                        "workflow admitido: republicacao da semente encerrada"
                    );
                } else {
                    tracing::warn!(
                        request = %s.intent.request_id.to_string(),
                        attempts = *attempts,
                        "semente republicada sem admissao: encerrando a republicacao"
                    );
                }
                seed_done = true;
            } else if tokio::time::Instant::now() >= seed_next_at {
                *attempts += 1;
                // Backoff progressivo curto (25 → 50 → 100 → 200 ms) para
                // admitir o workflow imediatamente após pareamento SEDP, sem
                // pagar 200 ms fixos quando a 1ª amostra se perde no startup.
                let delay_ms = match *attempts {
                    1 => 25,
                    2 => 50,
                    3 => 100,
                    _ => 200,
                };
                seed_next_at =
                    tokio::time::Instant::now() + std::time::Duration::from_millis(delay_ms);
                activity = true;
                v2space.write_request(s.wire_request.clone()).await?;
                publish_tier_directive(
                    v3space.as_ref(),
                    &s.intent.request_id.to_string(),
                    s.tier,
                    s.intent.created_at_ns,
                )
                .await?;
                wspace.write_intent(s.intent.clone()).await?;
                // A decisão só depois de o runtime ter registrado a intenção:
                // sem intent pendente `on_decision` devolve false e a amostra
                // seria consumida sem efeito.
                if rt.workflows_summary().iter().any(|(w, _, _)| w == &wf_id) {
                    wspace.write_decision(s.decision.clone()).await?;
                }
            }
        }
        if seed_done {
            seed_state = None;
        }
        tokio::select! {
            i = futures::StreamExt::next(&mut intents) => {
                if let Some(intent) = i {
                    activity = true;
                    intent_revs.insert(intent.workflow_id.to_string(), intent.intent_revision);
                    rt.on_intent(&intent).await?;
                }
            }
            d = futures::StreamExt::next(&mut decisions) => {
                if let Some(decision) = d {
                    activity = true;
                    let admitted = rt.on_decision(&decision).await?;
                    if admitted {
                        // W4: publica o Workflow.PlanMeta (superconjunto v2
                        // correlacionado por plan_hash) do plano compilado.
                        let wf = decision.workflow_id.to_string();
                        let plan = compiled.as_ref().and_then(|m| {
                            m.lock().ok().and_then(|g| g.get(&wf).cloned())
                        });
                        if let Some(plan) = plan {
                            let max_parallelism = requests
                                .lock()
                                .ok()
                                .and_then(|m| m.get(&wf).map(|r| r.directives.max_parallelism))
                                .unwrap_or(0);
                            let ctx = PlanMetaContext {
                                plan_revision: 1,
                                intent_revision: intent_revs.get(&wf).copied().unwrap_or(0),
                                effective_decision_id: decision.decision_id.to_string(),
                                approval_state: approval_state_for(plan.execution_plan.status),
                                workflow_qos_profile: decision.qos_profile,
                                max_parallelism,
                                created_at_ns: now_ns(),
                            };
                            publish_plan_meta(v2space.as_ref(), &plan, ctx).await?;
                            // W4: tier/modelo por nó no wire
                            publish_node_tiers(v3space.as_ref(), &plan, now_ns()).await?;
                        }
                    }
                }
            }
            a = futures::StreamExt::next(&mut approvals) => {
                if let Some(approval) = a {
                    activity = true;
                    // B3.10: aprovação durável do operador libera o plan_only.
                    if approval.decision == 0 {
                        let wf = approval.workflow_id.to_string();
                        if rt.approve_workflow(&wf).await? {
                            tracing::info!(wf = %wf, "aprovacao recebida: execucao liberada");
                        }
                    } else {
                        tracing::warn!(
                            wf = %approval.workflow_id.to_string(),
                            "aprovacao negada: nada e materializado"
                        );
                    }
                }
            }
            _ = task_notify.notified() => {
                activity = true;
            }
            _ = output_notify.notified() => {
                activity = true;
            }
            _ = tick.tick() => {}
        }
        let published = rt.tick_scheduler().await?;
        let handled = rt.tick_watch_tasks().await?;
        let in_doubt = rt.tick_timeouts().await?;
        if published + handled + in_doubt > 0 {
            activity = true;
        }
        let summary = rt.workflows_summary();
        let finished = summary
            .iter()
            .filter(|(_, term, fail)| *term && fail.is_none())
            .count();
        let failed: Vec<(&str, &str)> = summary
            .iter()
            .filter_map(|(wf, term, fail)| {
                if *term {
                    fail.as_deref().map(|reason| (wf.as_str(), reason))
                } else {
                    None
                }
            })
            .collect();
        if finished > done_count {
            done_count = finished;
        }
        if done_count >= cfg.expect {
            break;
        }
        if !failed.is_empty() && (finished + failed.len()) >= cfg.expect {
            let details: Vec<String> = failed
                .iter()
                .map(|(wf, reason)| format!("{wf}: {reason}"))
                .collect();
            anyhow::bail!(
                "workflow(s) falharam ({}/{} concluidos, {} falharam): {}",
                done_count,
                cfg.expect,
                failed.len(),
                details.join("; ")
            );
        }
        if !activity && tokio::time::Instant::now() >= deadline {
            anyhow::bail!(
                "timeout: {} workflows concluidos (esperava {})",
                done_count,
                cfg.expect
            );
        }
    }

    Ok(rt
        .workflows_summary()
        .into_iter()
        .map(|(wf, terminal, failed)| {
            serde_json::json!({
                "workflow": wf,
                "terminal": terminal,
                "failed": failed.unwrap_or_default(),
            })
        })
        .collect())
}

/// Mapeia o ordinal do tier no wire v3 (0=auto, 1=low, 2=medium,
/// 3=advanced, 4=ultra) para a escolha do usuário.
pub fn tier_choice_from_ordinal(ordinal: i32) -> TierChoice {
    match ordinal {
        1 => TierChoice::Low,
        2 => TierChoice::Medium,
        3 => TierChoice::Advanced,
        4 => TierChoice::Ultra,
        _ => TierChoice::Auto,
    }
}

/// Publica a diretiva de tier do usuário (`Workflow.TierDirective`, W4).
pub async fn publish_tier_directive<V3: WorkflowSpaceV3Api>(
    v3space: &V3,
    request_id: &str,
    tier: TierChoice,
    created_at_ns: u64,
) -> Result<()> {
    let ordinal = match tier {
        TierChoice::Auto => 0,
        TierChoice::Low => 1,
        TierChoice::Medium => 2,
        TierChoice::Advanced => 3,
        TierChoice::Ultra => 4,
    };
    let directive = TierDirective {
        request_id: request_id
            .to_string()
            .try_into()
            .map_err(|_| anyhow::anyhow!("request_id excede o limite do contrato"))?,
        tier: ordinal,
        created_at_ns,
        payload_hash: String::new()
            .try_into()
            .map_err(|_| anyhow::anyhow!("payload_hash"))?,
    };
    v3space
        .write_tier_directive(directive)
        .await
        .map_err(|e| anyhow::anyhow!("tier directive: {e}"))
}

/// Publica `Workflow.NodeTiers` (tier/modelo por nó do plano congelado, W4).
pub async fn publish_node_tiers<V3: WorkflowSpaceV3Api>(
    v3space: &V3,
    compiled: &CompiledPlanV2,
    created_at_ns: u64,
) -> Result<()> {
    let tiers = luna_planner::plan_meta::to_node_tiers(compiled, created_at_ns);
    v3space
        .write_node_tiers(tiers)
        .await
        .map_err(|e| anyhow::anyhow!("node tiers: {e}"))
}

/// Semente do runtime: pedido v2 + intenção + decisão determinística.
///
/// Publicada por `run_frontier` DEPOIS das assinaturas: os tópicos da fase
/// 900 usam `KeepLast(1)` sem `DurabilityService`, então publicar antes de
/// assinar faz o runtime perder a intenção/decisão (nada é admitido).
pub struct FrontierSeed {
    pub wire_request: dds_contract::workflow_v2::dds_llm_workflow_v2::WorkflowRequest,
    pub intent: dds_contract::workflow::dds_llm_workflow_v1::WorkflowIntent,
    pub decision: dds_contract::workflow::dds_llm_workflow_v1::RoutingDecision,
    pub tier: TierChoice,
}

/// Publica o `Workflow.PlanMeta` (v2) do plano compilado.
pub async fn publish_plan_meta<V2: WorkflowSpaceV2Api>(
    v2space: &V2,
    compiled: &CompiledPlanV2,
    ctx: PlanMetaContext,
) -> Result<()> {
    let meta = to_plan_meta(compiled, &ctx);
    v2space
        .write_plan_meta(meta)
        .await
        .map_err(|e| anyhow::anyhow!("plan meta: {e}"))
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

/// Converte o Workflow.Request do wire v2 no envelope canonico do planner.
fn request_from_wire(
    w: &dds_contract::workflow_v2::dds_llm_workflow_v2::WorkflowRequest,
) -> WorkflowRequest {
    use luna_planner::tags::{Approval, Mode, OutputFormat, OutputType, Privacy, QosProfile};

    let qos = match w.qos_profile {
        0 => QosProfile::Balanced,
        1 => QosProfile::Critical,
        2 => QosProfile::Stream,
        3 => QosProfile::LowCost,
        _ => QosProfile::Failover,
    };
    let mode = match w.mode {
        0 => Mode::AutoDag,
        1 => Mode::Sequential,
        _ => Mode::UserDag,
    };
    let output_format = match w.output_format {
        0 => OutputFormat::Markdown,
        1 => OutputFormat::Json,
        2 => OutputFormat::Text,
        _ => OutputFormat::Artifact,
    };
    let approval = match w.approval {
        0 => Approval::PlanOnly,
        1 => Approval::External,
        _ => Approval::Always,
    };
    let privacy = match w.privacy {
        0 => Privacy::RemoteAllowed,
        _ => Privacy::LocalOnly,
    };

    WorkflowRequest {
        schema_version: luna_planner::request::SCHEMA_VERSION.to_string(),
        request_id: w.request_id.to_string(),
        intent: w.intent.to_string(),
        directives: luna_planner::request::Directives {
            qos_profile: qos,
            mode,
            max_parallelism: w.max_parallelism,
            deadline_ms: u64::from(w.deadline_ms),
            budget_microusd: w.budget_microusd,
            output_format,
            approval,
            privacy,
        },
        requested_steps: w
            .requested_steps
            .iter()
            .map(|s| luna_planner::request::RequestedStep {
                node_id: s.node_id.to_string(),
                goal: s.goal.to_string(),
                depends_on: s.depends_on.iter().map(|d| d.to_string()).collect(),
                qos_override: match s.qos_override {
                    0 => Some(QosProfile::Balanced),
                    1 => Some(QosProfile::Critical),
                    2 => Some(QosProfile::Stream),
                    3 => Some(QosProfile::LowCost),
                    4 => Some(QosProfile::Failover),
                    _ => None,
                },
                output_type: match s.output_type {
                    0 => OutputType::Text,
                    1 => OutputType::Json,
                    _ => OutputType::ArtifactRef,
                },
            })
            .collect(),
        attachments: w
            .attachments
            .iter()
            .map(|a| luna_planner::request::Attachment {
                artifact_ref: a.artifact_ref.to_string(),
                sha256: a.sha256.to_string(),
                media_type: a.media_type.to_string(),
            })
            .collect(),
    }
}
