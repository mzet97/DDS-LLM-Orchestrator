//! Executor nativo de DAG em Rust para `wf-daemon` (Fase 919 A5).
//!
//! Coordena criação do DAG, validação acíclica (Kahn), agendamento concorrente
//! dirigido por dependências (`tokio::task::JoinSet`), montagem canônica de
//! prompts (`ENTRY=...` + `[pred]=...` ordenado), controle de timeout,
//! cancelamento limpo, rejeição de duplicatas/respostas tardias e descarte
//! imediato de estado concluído — sem qualquer ida ao Python.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// Especificação de um grafo direcionado acíclico.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DagSpec {
    pub name: String,
    pub nodes: Vec<String>,
    pub edges: Vec<(String, String)>,
}

impl DagSpec {
    /// Retorna uma das 3 estruturas canônicas do EXT0/EXT3.
    pub fn canonical(name: &str) -> Result<Self, String> {
        match name {
            "seq_3" => Ok(Self {
                name: "seq_3".to_string(),
                nodes: vec!["A".into(), "B".into(), "C".into()],
                edges: vec![("A".into(), "B".into()), ("B".into(), "C".into())],
            }),
            "fork_join_4" => Ok(Self {
                name: "fork_join_4".to_string(),
                nodes: vec!["A".into(), "B".into(), "C".into(), "D".into()],
                edges: vec![
                    ("A".into(), "B".into()),
                    ("A".into(), "C".into()),
                    ("B".into(), "D".into()),
                    ("C".into(), "D".into()),
                ],
            }),
            "dag_6_two_joins" => Ok(Self {
                name: "dag_6_two_joins".to_string(),
                nodes: vec![
                    "A".into(),
                    "B".into(),
                    "C".into(),
                    "D".into(),
                    "E".into(),
                    "F".into(),
                ],
                edges: vec![
                    ("A".into(), "B".into()),
                    ("A".into(), "C".into()),
                    ("B".into(), "D".into()),
                    ("C".into(), "D".into()),
                    ("D".into(), "E".into()),
                    ("C".into(), "F".into()),
                    ("E".into(), "F".into()),
                ],
            }),
            other => Err(format!("estrutura de DAG desconhecida: {other}")),
        }
    }

    /// Valida unicidade de nós, validade das arestas e aciclicidade (Kahn).
    pub fn validate(&self) -> Result<(), String> {
        if self.nodes.is_empty() {
            return Err("DAG vazio".into());
        }
        let mut node_set = BTreeSet::new();
        for n in &self.nodes {
            if n.is_empty() {
                return Err("nó com identificador vazio".into());
            }
            if !node_set.insert(n.as_str()) {
                return Err(format!("nó duplicado no DAG: {n}"));
            }
        }
        let mut in_deg: HashMap<&str, usize> = self.nodes.iter().map(|n| (n.as_str(), 0)).collect();
        let mut succs: HashMap<&str, Vec<&str>> = self
            .nodes
            .iter()
            .map(|n| (n.as_str(), Vec::new()))
            .collect();
        for (u, v) in &self.edges {
            if !node_set.contains(u.as_str()) || !node_set.contains(v.as_str()) {
                return Err(format!("aresta ({u} -> {v}) referencia nó inexistente"));
            }
            if u == v {
                return Err(format!("auto-laço detectado em {u}"));
            }
            succs.get_mut(u.as_str()).unwrap().push(v.as_str());
            *in_deg.get_mut(v.as_str()).unwrap() += 1;
        }
        let mut q: VecDeque<&str> = in_deg
            .iter()
            .filter_map(|(&k, &d)| (d == 0).then_some(k))
            .collect();
        let mut visited = 0usize;
        while let Some(u) = q.pop_front() {
            visited += 1;
            for &v in &succs[u] {
                let d = in_deg.get_mut(v).unwrap();
                *d -= 1;
                if *d == 0 {
                    q.push_back(v);
                }
            }
        }
        if visited != self.nodes.len() {
            return Err(format!(
                "ciclo detectado no DAG '{}' ({visited}/{} nós ordenáveis)",
                self.name,
                self.nodes.len()
            ));
        }
        Ok(())
    }
}

/// Montagem canônica de prompt por nó — réplica byte-a-byte de `execute_dag_concurrent`:
/// `ENTRY={entry}` seguido de `[{p}]={output}` em ordem alfabética de predecessores.
pub fn build_node_prompt(
    entry: &str,
    preds_sorted: &[String],
    outputs: &HashMap<String, String>,
) -> String {
    if preds_sorted.is_empty() {
        return format!("ENTRY={entry}");
    }
    let mut prompt = format!("ENTRY={entry}");
    for p in preds_sorted {
        if let Some(val) = outputs.get(p) {
            prompt.push('\n');
            prompt.push('[');
            prompt.push_str(p);
            prompt.push_str("]=");
            prompt.push_str(val);
        }
    }
    prompt
}

/// Montagem canônica das mensagens OpenAI idêntica a `PersistentDdsClient.submit_stage`.
pub fn build_stage_messages_json(stage: &str, prompt: &str, tag: &str) -> String {
    let sys = if tag.is_empty() {
        format!("PROMPT_VERSION:v1 STAGE:{stage}")
    } else {
        format!("PROMPT_VERSION:v1 STAGE:{stage} TAG:{tag}")
    };
    serde_json::json!([
        {"role": "system", "content": sys},
        {"role": "user", "content": prompt}
    ])
    .to_string()
}

pub fn sha256_hex(s: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(s.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[derive(Debug, Clone)]
pub struct StageRequest {
    pub workflow_id: String,
    pub stage: String,
    pub prompt: String,
    pub messages_json: String,
    pub model: String,
    pub temperature: f32,
    pub max_tokens: u32,
    pub timeout_ms: u64,
    pub target_agent: String,
}

#[derive(Debug, Clone)]
pub struct StageOutcome {
    pub task_id: String,
    pub content: String,
    pub latency_ms: u64,
}

pub type StageFuture<'a> = Pin<Box<dyn Future<Output = Result<StageOutcome, String>> + Send + 'a>>;

/// Abstração mínima para submeter um nó (permite `DdsClientDds` real e mocks determinísticos em testes).
pub trait StageSubmitter: Send + Sync + 'static {
    fn submit_stage(&self, req: StageRequest) -> StageFuture<'_>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeTiming {
    pub start_rel_ns: u64,
    pub done_rel_ns: u64,
    pub task_id: String,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DagRunResult {
    pub workflow_id: String,
    pub structure: String,
    pub final_node: String,
    pub final_output: String,
    pub final_sha256: String,
    pub node_sha256: BTreeMap<String, String>,
    pub node_times: BTreeMap<String, NodeTiming>,
    pub events: Vec<String>,
    pub total_ms: f64,
    pub tasks_submitted: usize,
    pub duplicates_ignored: usize,
}

#[derive(Debug, Clone)]
pub struct DagExecOptions {
    pub workflow_id: String,
    pub entry: String,
    pub model: String,
    pub tag: String,
    pub temperature: f32,
    pub max_tokens: u32,
    pub node_timeout_ms: u64,
    pub workflow_timeout_ms: u64,
    pub target_agent: String,
}

/// Executa um DAG completo 100% em Rust usando `JoinSet` dirigido por dependências.
pub async fn execute_dag_native<S: StageSubmitter>(
    spec: &DagSpec,
    opts: DagExecOptions,
    submitter: Arc<S>,
) -> Result<DagRunResult, String> {
    spec.validate()?;
    let wf_start = Instant::now();
    let wf_deadline = wf_start + Duration::from_millis(opts.workflow_timeout_ms.max(1));

    let mut preds: HashMap<String, Vec<String>> =
        spec.nodes.iter().map(|n| (n.clone(), Vec::new())).collect();
    let mut succs: HashMap<String, Vec<String>> =
        spec.nodes.iter().map(|n| (n.clone(), Vec::new())).collect();
    let mut in_deg: HashMap<String, usize> = spec.nodes.iter().map(|n| (n.clone(), 0)).collect();

    for (u, v) in &spec.edges {
        preds.get_mut(v).unwrap().push(u.clone());
        succs.get_mut(u).unwrap().push(v.clone());
        *in_deg.get_mut(v).unwrap() += 1;
    }
    for plist in preds.values_mut() {
        plist.sort();
    }

    let mut outputs: HashMap<String, String> = HashMap::with_capacity(spec.nodes.len());
    let mut node_times: BTreeMap<String, NodeTiming> = BTreeMap::new();
    let mut events: Vec<String> = Vec::with_capacity(spec.nodes.len() * 2);
    let mut join_set: JoinSet<(String, u64, Result<StageOutcome, String>)> = JoinSet::new();
    let mut tasks_submitted = 0usize;
    let mut duplicates_ignored = 0usize;

    let spawn_node =
        |node: String,
         outputs_ref: &HashMap<String, String>,
         preds_ref: &HashMap<String, Vec<String>>,
         opts_ref: &DagExecOptions,
         sub: Arc<S>,
         js: &mut JoinSet<(String, u64, Result<StageOutcome, String>)>| {
            let prompt = build_node_prompt(&opts_ref.entry, &preds_ref[&node], outputs_ref);
            let messages_json = build_stage_messages_json(&node, &prompt, &opts_ref.tag);
            let start_rel_ns = wf_start.elapsed().as_nanos() as u64;
            let req = StageRequest {
                workflow_id: opts_ref.workflow_id.clone(),
                stage: node.clone(),
                prompt,
                messages_json,
                model: opts_ref.model.clone(),
                temperature: opts_ref.temperature,
                max_tokens: opts_ref.max_tokens,
                timeout_ms: opts_ref.node_timeout_ms,
                target_agent: opts_ref.target_agent.clone(),
            };
            let node_timeout = Duration::from_millis(opts_ref.node_timeout_ms.max(1));
            js.spawn(async move {
                let res = match tokio::time::timeout(node_timeout, sub.submit_stage(req)).await {
                    Ok(inner) => inner,
                    Err(_) => Err(format!(
                        "timeout no nó {node} após {} ms",
                        node_timeout.as_millis()
                    )),
                };
                (node, start_rel_ns, res)
            });
        };

    // Dispara todos os nós raiz (in_degree == 0) imediatamente em paralelo
    for n in &spec.nodes {
        if in_deg[n] == 0 {
            events.push(format!("start:{n}"));
            tasks_submitted += 1;
            spawn_node(
                n.clone(),
                &outputs,
                &preds,
                &opts,
                Arc::clone(&submitter),
                &mut join_set,
            );
        }
    }

    while outputs.len() < spec.nodes.len() {
        let now = Instant::now();
        if now >= wf_deadline {
            join_set.abort_all();
            while join_set.join_next().await.is_some() {}
            return Err(format!(
                "timeout do workflow '{}' após {} ms ({}/{} nós concluídos)",
                opts.workflow_id,
                opts.workflow_timeout_ms,
                outputs.len(),
                spec.nodes.len()
            ));
        }
        let rem = wf_deadline.saturating_duration_since(now);
        let next = match tokio::time::timeout(rem, join_set.join_next()).await {
            Ok(Some(res)) => res,
            Ok(None) => {
                return Err(format!(
                    "JoinSet encerrado prematuramente ({}/{} nós)",
                    outputs.len(),
                    spec.nodes.len()
                ));
            }
            Err(_) => {
                join_set.abort_all();
                while join_set.join_next().await.is_some() {}
                return Err(format!(
                    "timeout do workflow '{}' após {} ms",
                    opts.workflow_id, opts.workflow_timeout_ms
                ));
            }
        };

        let (node, start_rel_ns, outcome_res) = match next {
            Ok(tuple) => tuple,
            Err(join_err) => {
                join_set.abort_all();
                while join_set.join_next().await.is_some() {}
                return Err(format!("falha de task Tokio: {join_err}"));
            }
        };
        let done_rel_ns = wf_start.elapsed().as_nanos() as u64;
        let outcome = match outcome_res {
            Ok(o) => o,
            Err(err_msg) => {
                // Cancelamento limpo de todos os ramos em voo ao falhar um nó
                join_set.abort_all();
                while join_set.join_next().await.is_some() {}
                return Err(format!("nó '{node}' falhou: {err_msg}"));
            }
        };

        if outputs.contains_key(&node) {
            duplicates_ignored += 1;
            continue;
        }
        outputs.insert(node.clone(), outcome.content);
        events.push(format!("done:{node}"));
        node_times.insert(
            node.clone(),
            NodeTiming {
                start_rel_ns,
                done_rel_ns,
                task_id: outcome.task_id,
                latency_ms: outcome.latency_ms,
            },
        );

        // Libera imediatamente sucessores cujas dependências foram integralmente satisfeitas
        for succ in &succs[&node] {
            let deg = in_deg.get_mut(succ).unwrap();
            *deg -= 1;
            if *deg == 0 {
                events.push(format!("start:{succ}"));
                tasks_submitted += 1;
                spawn_node(
                    succ.clone(),
                    &outputs,
                    &preds,
                    &opts,
                    Arc::clone(&submitter),
                    &mut join_set,
                );
            }
        }
    }

    // Dreno final garantindo zero tasks pendentes
    while join_set.join_next().await.is_some() {}

    events.sort();
    let final_node = spec.nodes.last().unwrap().clone();
    let final_output = outputs
        .get(&final_node)
        .cloned()
        .ok_or_else(|| format!("nó final '{final_node}' ausente"))?;
    let final_sha256 = sha256_hex(&final_output);
    let node_sha256: BTreeMap<String, String> = outputs
        .iter()
        .map(|(k, v)| (k.clone(), sha256_hex(v)))
        .collect();
    let total_ms = wf_start.elapsed().as_secs_f64() * 1000.0;

    Ok(DagRunResult {
        workflow_id: opts.workflow_id,
        structure: spec.name.clone(),
        final_node,
        final_output,
        final_sha256,
        node_sha256,
        node_times,
        events,
        total_ms,
        tasks_submitted,
        duplicates_ignored,
    })
}

/// Resultado agregado de um lote concorrente executado 100% em Rust.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchRunResult {
    pub batch_id: String,
    pub structure: String,
    pub concurrency: usize,
    pub workflows_requested: usize,
    pub workflows_ok: usize,
    pub errors: usize,
    pub makespan_ms: f64,
    pub throughput_wf_s: f64,
    pub latencies_ms: Vec<f64>,
    pub p95_ms: f64,
    pub sample_errors: Vec<String>,
    pub final_sha256_list: Vec<String>,
}

/// Quantil linear idêntico a `numpy.quantile(arr, q, method="linear")`.
pub fn quantile_linear(vals: &[f64], q: f64) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut s = vals.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    if s.len() == 1 {
        return s[0];
    }
    let pos = q.clamp(0.0, 1.0) * (s.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    let frac = pos - lo as f64;
    s[lo] + frac * (s[hi] - s[lo])
}

#[derive(Debug, Clone)]
pub struct BatchExecOptions {
    pub batch_id: String,
    pub entries: Vec<String>,
    pub concurrency: usize,
    pub model: String,
    pub node_timeout_ms: u64,
    pub workflow_timeout_ms: u64,
}

/// Executa um lote de N workflows com concorrência limitada a `concurrency` 100% em Rust.
pub async fn execute_batch_native<S: StageSubmitter>(
    spec: Arc<DagSpec>,
    opts: BatchExecOptions,
    submitter: Arc<S>,
) -> BatchRunResult {
    let BatchExecOptions {
        batch_id,
        entries,
        concurrency,
        model,
        node_timeout_ms,
        workflow_timeout_ms,
    } = opts;
    let sem = Arc::new(Semaphore::new(concurrency.max(1)));
    let mut js = JoinSet::new();
    let batch_start = Instant::now();
    let n_req = entries.len();

    for (idx, entry) in entries.into_iter().enumerate() {
        let permit_sem = Arc::clone(&sem);
        let sp = Arc::clone(&spec);
        let sub = Arc::clone(&submitter);
        let bid = batch_id.clone();
        let mdl = model.clone();
        js.spawn(async move {
            let _permit = permit_sem
                .acquire_owned()
                .await
                .map_err(|e| format!("semaforo fechado: {e}"))?;
            let opts = DagExecOptions {
                workflow_id: format!("{bid}-wf{idx}"),
                entry,
                model: mdl,
                tag: String::new(),
                temperature: 0.0,
                max_tokens: 128,
                node_timeout_ms,
                workflow_timeout_ms,
                target_agent: String::new(),
            };
            execute_dag_native(&sp, opts, sub).await.map(|r| (idx, r))
        });
    }

    let mut ordered_ok: Vec<(usize, f64, String)> = Vec::with_capacity(n_req);
    let mut sample_errors: Vec<String> = Vec::new();
    let mut errors = 0usize;

    while let Some(res) = js.join_next().await {
        match res {
            Ok(Ok((idx, wf_res))) => {
                ordered_ok.push((idx, wf_res.total_ms, wf_res.final_sha256));
            }
            Ok(Err(e)) => {
                errors += 1;
                if sample_errors.len() < 5 {
                    sample_errors.push(e);
                }
            }
            Err(je) => {
                errors += 1;
                if sample_errors.len() < 5 {
                    sample_errors.push(format!("join error: {je}"));
                }
            }
        }
    }

    let makespan_s = batch_start.elapsed().as_secs_f64().max(1e-9);
    ordered_ok.sort_by_key(|(idx, _, _)| *idx);
    let latencies_ms: Vec<f64> = ordered_ok.iter().map(|(_, l, _)| *l).collect();
    let final_sha256_list: Vec<String> = ordered_ok.iter().map(|(_, _, h)| h.clone()).collect();
    let wf_ok = ordered_ok.len();
    let throughput_wf_s = (wf_ok as f64) / makespan_s;
    let p95_ms = quantile_linear(&latencies_ms, 0.95);

    BatchRunResult {
        batch_id,
        structure: spec.name.clone(),
        concurrency,
        workflows_requested: n_req,
        workflows_ok: wf_ok,
        errors,
        makespan_ms: makespan_s * 1000.0,
        throughput_wf_s,
        latencies_ms,
        p95_ms,
        sample_errors,
        final_sha256_list,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MockSubmitter {
        delays_ms: HashMap<String, u64>,
        fail_stage: Option<String>,
        calls: AtomicUsize,
        active: AtomicUsize,
        max_active: AtomicUsize,
    }

    impl MockSubmitter {
        fn new(delays: &[(&str, u64)]) -> Self {
            Self {
                delays_ms: delays.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
                fail_stage: None,
                calls: AtomicUsize::new(0),
                active: AtomicUsize::new(0),
                max_active: AtomicUsize::new(0),
            }
        }
    }

    struct ActiveGuard<'a>(&'a AtomicUsize);
    impl Drop for ActiveGuard<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl StageSubmitter for MockSubmitter {
        fn submit_stage(&self, req: StageRequest) -> StageFuture<'_> {
            Box::pin(async move {
                let id = self.calls.fetch_add(1, Ordering::SeqCst);
                let cur = self.active.fetch_add(1, Ordering::SeqCst) + 1;
                let _guard = ActiveGuard(&self.active);
                self.max_active.fetch_max(cur, Ordering::SeqCst);
                if let Some(d) = self.delays_ms.get(&req.stage) {
                    tokio::time::sleep(Duration::from_millis(*d)).await;
                }
                if self.fail_stage.as_deref() == Some(req.stage.as_str()) {
                    return Err(format!("falha injetada em {}", req.stage));
                }
                let content = format!("OUT({}:{})", req.stage, &sha256_hex(&req.prompt)[..8]);
                Ok(StageOutcome {
                    task_id: format!("mock-{}-{id}", req.stage),
                    content,
                    latency_ms: *self.delays_ms.get(&req.stage).unwrap_or(&0),
                })
            })
        }
    }

    fn base_opts(wf_id: &str, entry: &str) -> DagExecOptions {
        DagExecOptions {
            workflow_id: wf_id.into(),
            entry: entry.into(),
            model: "det-v1".into(),
            tag: String::new(),
            temperature: 0.0,
            max_tokens: 128,
            node_timeout_ms: 2_000,
            workflow_timeout_ms: 5_000,
            target_agent: String::new(),
        }
    }

    #[tokio::test]
    async fn test_seq_3_precedence_and_determinism() {
        let spec = DagSpec::canonical("seq_3").unwrap();
        let sub = Arc::new(MockSubmitter::new(&[("A", 5), ("B", 5), ("C", 5)]));
        let r1 = execute_dag_native(&spec, base_opts("w1", "entrada-1"), Arc::clone(&sub))
            .await
            .unwrap();
        let r2 = execute_dag_native(&spec, base_opts("w2", "entrada-1"), Arc::clone(&sub))
            .await
            .unwrap();
        assert_eq!(r1.final_sha256, r2.final_sha256);
        assert_eq!(r1.tasks_submitted, 3);
        assert!(r1.node_times["A"].done_rel_ns <= r1.node_times["B"].start_rel_ns);
        assert!(r1.node_times["B"].done_rel_ns <= r1.node_times["C"].start_rel_ns);
    }

    #[tokio::test]
    async fn test_fork_join_4_asymmetric_delay_and_out_of_order() {
        // B=5ms termina muito antes de C=45ms; D só inicia após AMBOS (barreira estrita)
        let spec = DagSpec::canonical("fork_join_4").unwrap();
        let sub = Arc::new(MockSubmitter::new(&[
            ("A", 2),
            ("B", 5),
            ("C", 45),
            ("D", 2),
        ]));
        let r = execute_dag_native(&spec, base_opts("fj1", "caso-asym"), Arc::clone(&sub))
            .await
            .unwrap();
        assert!(
            sub.max_active.load(Ordering::SeqCst) >= 2,
            "B e C devem rodar em paralelo"
        );
        assert!(r.node_times["B"].done_rel_ns < r.node_times["C"].done_rel_ns);
        assert!(r.node_times["C"].done_rel_ns <= r.node_times["D"].start_rel_ns);
        assert!(r.node_times["B"].done_rel_ns <= r.node_times["D"].start_rel_ns);
        assert_eq!(r.events.len(), 8);
    }

    #[tokio::test]
    async fn test_dag_6_two_joins_asymmetric_barrier() {
        let spec = DagSpec::canonical("dag_6_two_joins").unwrap();
        let sub = Arc::new(MockSubmitter::new(&[
            ("A", 2),
            ("B", 5),
            ("C", 35),
            ("D", 2),
            ("E", 10),
            ("F", 2),
        ]));
        let r = execute_dag_native(&spec, base_opts("d6", "caso-6"), sub)
            .await
            .unwrap();
        assert_eq!(r.tasks_submitted, 6);
        assert!(r.node_times["B"].done_rel_ns <= r.node_times["D"].start_rel_ns);
        assert!(r.node_times["C"].done_rel_ns <= r.node_times["D"].start_rel_ns);
        assert!(r.node_times["D"].done_rel_ns <= r.node_times["E"].start_rel_ns);
        assert!(r.node_times["C"].done_rel_ns <= r.node_times["F"].start_rel_ns);
        assert!(r.node_times["E"].done_rel_ns <= r.node_times["F"].start_rel_ns);
    }

    #[tokio::test]
    async fn test_cycle_rejected_before_execution() {
        let bad = DagSpec {
            name: "cycle".into(),
            nodes: vec!["A".into(), "B".into()],
            edges: vec![("A".into(), "B".into()), ("B".into(), "A".into())],
        };
        let sub = Arc::new(MockSubmitter::new(&[]));
        let err = execute_dag_native(&bad, base_opts("cyc", "e"), Arc::clone(&sub))
            .await
            .unwrap_err();
        assert!(err.contains("ciclo"));
        assert_eq!(sub.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn test_node_timeout_and_clean_cancellation_no_dangling_tasks() {
        let spec = DagSpec::canonical("fork_join_4").unwrap();
        let sub = Arc::new(MockSubmitter::new(&[("A", 1), ("B", 5), ("C", 500)]));
        let mut opts = base_opts("to1", "e");
        opts.node_timeout_ms = 40;
        let err = execute_dag_native(&spec, opts, Arc::clone(&sub))
            .await
            .unwrap_err();
        assert!(err.contains("timeout"));
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(
            sub.active.load(Ordering::SeqCst),
            0,
            "zero tasks pendentes após cancelamento"
        );
    }

    #[tokio::test]
    async fn test_branch_failure_aborts_sibling_cleanly() {
        let spec = DagSpec::canonical("fork_join_4").unwrap();
        let mut mock = MockSubmitter::new(&[("A", 1), ("B", 5), ("C", 200)]);
        mock.fail_stage = Some("B".into());
        let sub = Arc::new(mock);
        let err = execute_dag_native(&spec, base_opts("fail1", "e"), Arc::clone(&sub))
            .await
            .unwrap_err();
        assert!(err.contains("falha injetada em B"));
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(sub.active.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn test_concurrent_batch_c8_no_id_mixing() {
        let spec = Arc::new(DagSpec::canonical("seq_3").unwrap());
        let sub = Arc::new(MockSubmitter::new(&[("A", 3), ("B", 3), ("C", 3)]));
        let entries: Vec<String> = (0..8).map(|k| format!("caso-unico #{k}")).collect();
        let batch = execute_batch_native(
            Arc::clone(&spec),
            BatchExecOptions {
                batch_id: "b0".into(),
                entries: entries.clone(),
                concurrency: 8,
                model: "det-v1".into(),
                node_timeout_ms: 2_000,
                workflow_timeout_ms: 5_000,
            },
            Arc::clone(&sub),
        )
        .await;
        assert_eq!(batch.workflows_ok, 8);
        assert_eq!(batch.errors, 0);
        // Cada entrada distinta deve produzir hash distinto (sem mistura de IDs)
        let uniq: BTreeSet<&str> = batch.final_sha256_list.iter().map(|s| s.as_str()).collect();
        assert_eq!(uniq.len(), 8);
        // E idêntico à execução sequencial isolada da mesma entrada
        let ref0 = execute_dag_native(&spec, base_opts("ref0", &entries[0]), sub)
            .await
            .unwrap();
        assert_eq!(batch.final_sha256_list[0], ref0.final_sha256);
    }

    #[test]
    fn test_prompt_and_messages_match_python_contract() {
        let mut outs = HashMap::new();
        outs.insert("B".to_string(), "outB".to_string());
        outs.insert("C".to_string(), "outC".to_string());
        let p = build_node_prompt("E1", &["B".into(), "C".into()], &outs);
        assert_eq!(p, "ENTRY=E1\n[B]=outB\n[C]=outC");
        let msgs: serde_json::Value =
            serde_json::from_str(&build_stage_messages_json("D", &p, "")).unwrap();
        assert_eq!(
            msgs,
            serde_json::json!([
                {"role": "system", "content": "PROMPT_VERSION:v1 STAGE:D"},
                {"role": "user", "content": "ENTRY=E1\n[B]=outB\n[C]=outC"}
            ])
        );
    }
}
