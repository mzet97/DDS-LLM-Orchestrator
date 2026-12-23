//! Testes de fases monotônicas do claim e contagem bruta de inícios de execução
//! antes de qualquer deduplicação (T07 / T-914-17).

use agent::claim::{controlled_claim_jitter_ms, ClaimPhaseTimings};

#[test]
fn claim_phase_timings_separa_espera_deliberada_do_overhead_real() {
    let p = ClaimPhaseTimings {
        slot_wait_ns: 200_000,
        write_assigned_ns: 450_000,
        confirm_delay_ns: 50_100_000,
        readback_ns: 180_000,
        readback_polls: 1,
        exec_start_ns: 370_000,
        inference_ns: 256_000_000,
        output_publish_ns: 500_000,
    };
    assert_eq!(p.claim_to_running_ns(), 51_100_000);
    assert_eq!(p.non_delay_overhead_ns(), 1_000_000);
    assert_eq!(
        p.claim_to_running_ns() - p.confirm_delay_ns,
        p.non_delay_overhead_ns()
    );
}

#[test]
fn controlled_claim_jitter_zero_e_delimitado() {
    assert_eq!(controlled_claim_jitter_ms("a1", "t1", 0, 0), 0);
    for i in 0..50 {
        let j = controlled_claim_jitter_ms("agent-1", &format!("task-{i}"), 0, 15);
        assert!(j <= 15, "jitter fora do limite: {j}");
    }
    assert_eq!(
        controlled_claim_jitter_ms("a1", "t9", 1, 20),
        controlled_claim_jitter_ms("a1", "t9", 1, 20)
    );
}

#[cfg(feature = "dds")]
mod dds_tests {
    use std::collections::{HashMap, HashSet};
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use agent::claim::Specialization;
    use agent::dds::AgentDds;
    use agent::engine::{Chunk, Engine, EngineError, InferRequest, MockEngine};
    use agent::AgentConfig;
    use dds_contract::generated::dds_llm_orchestrator::Task;
    use dds_dataspace::api::DataSpaceApi;
    use dds_dataspace::DataSpace;
    use futures_core::Stream;
    use futures_util::StreamExt;

    const DOMAIN: u32 = 223;

    /// Wrapper que conta cada início bruto de `infer_stream` por `request_id`
    /// (`{task_id}#{retry_count}`) ANTES de qualquer deduplicação de saída.
    struct CountingEngine {
        inner: MockEngine,
        starts: Arc<Mutex<HashMap<String, Vec<String>>>>,
        agent_id: String,
    }

    impl Engine for CountingEngine {
        fn infer_stream(
            &self,
            req: InferRequest,
        ) -> Pin<Box<dyn Stream<Item = Result<Chunk, EngineError>> + Send>> {
            self.starts
                .lock()
                .unwrap()
                .entry(req.request_id.clone())
                .or_default()
                .push(self.agent_id.clone());
            self.inner.infer_stream(req)
        }
    }

    fn now_ns() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 8)]
    async fn tres_agentes_em_disputa_contam_inicios_brutos_sem_duplicacao() {
        let starts: Arc<Mutex<HashMap<String, Vec<String>>>> = Arc::new(Mutex::new(HashMap::new()));
        let mut agents = Vec::new();
        let mut shutdowns = Vec::new();
        let mut handles = Vec::new();

        for idx in 0..3 {
            let id = format!("t07-agent-{idx}");
            let cfg = AgentConfig {
                agent_id: id.clone(),
                hostname: "testhost".into(),
                model: "qwen".into(),
                specialization: Specialization::Text,
                slots: 8,
                dds_domain: DOMAIN,
                target_agent_prefix: String::new(),
            };
            let rt = Arc::new(AgentDds::new(cfg).unwrap());
            let engine = Arc::new(CountingEngine {
                inner: MockEngine::new("ok", 2, 10),
                starts: Arc::clone(&starts),
                agent_id: id,
            });
            let (tx, rx) = tokio::sync::oneshot::channel::<()>();
            let r = Arc::clone(&rt);
            handles.push(tokio::spawn(async move {
                let _ = r
                    .run_until(engine, async move {
                        let _ = rx.await;
                    })
                    .await;
            }));
            agents.push(rt);
            shutdowns.push(tx);
        }

        let client_ds = DataSpace::new(DOMAIN, DataSpace::STRENGTH_CLIENT).unwrap();
        let mut stream = Box::pin(client_ds.stream_tasks());
        tokio::time::sleep(Duration::from_millis(2000)).await;

        let n_tasks = 18usize;
        let ts = now_ns();
        for i in 0..n_tasks {
            let task = Task {
                task_id: format!("t07-task-{i}"),
                client_id: "t07-client".into(),
                model_name: "qwen".into(),
                messages_json: format!(r#"[{{"role":"user","content":"t07-{i}"}}]"#),
                max_tokens: 16,
                status: 0,
                priority: 5,
                created_at_ns: ts,
                deadline_ns: ts + 15_000_000_000,
                ..Task::default()
            };
            client_ds.write_task(task).await.unwrap();
        }

        let mut done: HashSet<String> = HashSet::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        while done.len() < n_tasks {
            let next = tokio::time::timeout_at(deadline, stream.next())
                .await
                .expect("timeout aguardando 18 tasks DONE");
            let Some(t) = next else {
                panic!("stream_tasks encerrou cedo");
            };
            if t.status == 3 {
                assert!(t.t_agent_queue_ns > 0, "t_agent_queue_ns zerado");
                assert!(t.t_inference_ns > 0, "t_inference_ns zerado");
                done.insert(t.task_id.clone());
            } else if t.status == 4 {
                panic!("task {} falhou: {}", t.task_id, t.finish_reason);
            }
        }

        for tx in shutdowns {
            let _ = tx.send(());
        }
        for h in handles {
            let _ = h.await;
        }

        let total_starts: u64 = agents.iter().map(|a| a.exec_starts_total()).sum();
        assert_eq!(total_starts, n_tasks as u64, "soma bruta de inicios != N");

        let map = starts.lock().unwrap();
        assert_eq!(map.len(), n_tasks);
        let dupes: Vec<_> = map.iter().filter(|(_, v)| v.len() > 1).collect();
        assert!(
            dupes.is_empty(),
            "execucoes duplicadas detectadas antes de deduplicacao: {dupes:?}"
        );
    }
}
