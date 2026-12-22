//! Testes dos caches concorrentes (T-303).
//!
//! Aceite: teste concorrente sem corrupção; disputa sem regressão.

use dds_contract::generated::dds_llm_orchestrator::{StudioNodePresence, Task, TaskOutput};
use dds_dataspace::cache::{OutputBudget, TopicCaches};
use std::sync::Arc;

fn make_presence(node_id: &str, last_seen_ns: u64) -> StudioNodePresence {
    StudioNodePresence {
        node_id: node_id.into(),
        url: "http://127.0.0.1:4317".into(),
        protocol_major: 1,
        protocol_minor: 0,
        token_required: false,
        services_hint: "dds-agent".into(),
        last_seen_ns,
    }
}

fn make_task(id: &str, status: i32, ts: u64) -> Task {
    Task {
        task_id: id.into(),
        client_id: "c".into(),
        assigned_agent: String::new(),
        target_agent: String::new(),
        model_required: 0,
        model_name: "qwen".into(),
        messages_json: "[]".into(),
        temperature: 0.7,
        max_tokens: 8,
        stream: false,
        status,
        priority: 5,
        created_at_ns: ts,
        assigned_at_ns: if status >= 1 { ts + 1 } else { 0 },
        started_at_ns: if status >= 2 { ts + 2 } else { 0 },
        completed_at_ns: if status >= 3 { ts + 3 } else { 0 },
        deadline_ns: ts + 60_000_000_000,
        retry_count: 0,
        finish_reason: String::new(),
        t_serialization_ns: 0,
        t_transport_send_ns: 0,
        t_agent_queue_ns: 0,
        t_inference_ns: 0,
        t_transport_return_ns: 0,
        t_deserialization_ns: 0,
    }
}

fn budget_output(task: &str, seq: u32, content: &str) -> TaskOutput {
    TaskOutput {
        task_id: task.into(),
        seq_num: seq,
        content: content.into(),
        is_final: false,
        finish_reason: 0,
        agent_id: "agent-01".into(),
        token_count: 1,
        emitted_at_ns: u64::from(seq),
    }
}

/// FIX12: teto de bytes POR TASK — a admissão é rejeitada de forma tipada
/// (a amostra não fica legível) e a rejeição é contabilizada.
#[test]
fn output_budget_per_key_rejects_typed_and_is_counted() {
    let mut caches = TopicCaches::new();
    caches.set_output_budget(OutputBudget::with_caps(64, 1 << 20));

    // 4 (conteúdo) + 1 (task_id) + 8 (agent_id) + 32 (overhead) = 45 bytes
    let (_, ok1) = caches.push_output(budget_output("t", 0, "aaaa"));
    assert!(ok1, "primeiro chunk entra");
    let (_, ok2) = caches.push_output(budget_output("t", 1, "bbbb"));
    assert!(!ok2, "acima do teto por task a admissão é rejeitada");
    assert_eq!(
        caches.outputs_of("t").len(),
        1,
        "rejeitada não fica legível"
    );
    assert_eq!(caches.output_bytes_of("t"), 45);
    assert!(caches.cache_rejections() >= 1, "rejeição contabilizada");

    // o teto é POR TASK: outra task continua entrando
    let (_, ok3) = caches.push_output(budget_output("u", 0, "cccc"));
    assert!(ok3);
}

/// FIX12: teto GLOBAL de bytes — rejeita mesmo com a task abaixo do teto
/// por task; o pico é medido e `clear_all` zera a contabilidade.
#[test]
fn output_budget_global_cap_and_peak() {
    let mut caches = TopicCaches::new();
    caches.set_output_budget(OutputBudget::with_caps(1 << 20, 60));

    let (_, ok1) = caches.push_output(budget_output("t", 0, "aaaa"));
    assert!(ok1);
    let (_, ok2) = caches.push_output(budget_output("u", 0, "bbbb"));
    assert!(!ok2, "45 + 45 ultrapassa o teto global de 60");
    assert_eq!(caches.output_bytes(), 45);
    assert_eq!(caches.output_bytes_peak(), 45);

    // dedup do MESMO seq_num não dobra a contabilidade
    let (_, ok3) = caches.push_output(budget_output("t", 0, "aaaa"));
    assert!(ok3);
    assert_eq!(caches.output_bytes(), 45);

    caches.clear_all();
    assert_eq!(caches.output_bytes(), 0, "clear_all zera a contabilidade");
}

#[test]
fn upsert_bloqueia_regressao_de_status() {
    let caches = TopicCaches::new();

    // status avança: aceito
    let t1 = caches.upsert_task(make_task("t1", 0, 100));
    assert_eq!(t1.status, 0);
    let t2 = caches.upsert_task(make_task("t1", 2, 200));
    assert_eq!(t2.status, 2);

    // regressão: rejeitado (fica o status 2)
    let t3 = caches.upsert_task(make_task("t1", 1, 300));
    assert_eq!(t3.status, 2, "regressão de status passou!");

    // mesmo status: o incoming vence (last-write-wins por chegada — reflete a
    // arbitragem do mesh; timestamps NÃO decidem)
    let t4 = caches.upsert_task(make_task("t1", 2, 400));
    assert_eq!(t4.assigned_at_ns, 401);
    let t5 = caches.upsert_task(make_task("t1", 2, 150));
    assert_eq!(
        t5.assigned_at_ns, 151,
        "last-write-wins: o incoming deve vencer"
    );
}

// T-890: presença de Studio é monotônica por `last_seen_ns` (heartbeat) —
// heartbeat atrasado/reordenado NÃO rebaixa a última presença vista.
#[test]
fn studio_node_presence_vence_maior_last_seen_ns() {
    let caches = TopicCaches::new();

    let (p1, aceito1) = caches.upsert_studio_node_presence(make_presence("no-1", 100));
    assert!(aceito1);
    assert_eq!(p1.last_seen_ns, 100);

    let (p2, aceito2) = caches.upsert_studio_node_presence(make_presence("no-1", 200));
    assert!(aceito2);
    assert_eq!(p2.last_seen_ns, 200);

    let (p3, _aceito3) = caches.upsert_studio_node_presence(make_presence("no-1", 150));
    assert_eq!(
        p3.last_seen_ns, 200,
        "heartbeat atrasado não deve rebaixar a presença vista"
    );

    // Instâncias (@key node_id) distintas coexistem.
    let _ = caches.upsert_studio_node_presence(make_presence("no-2", 50));
    let mut ids: Vec<String> = caches
        .all_studio_node_presences()
        .iter()
        .map(|p| p.node_id.clone())
        .collect();
    ids.sort();
    assert_eq!(ids, vec!["no-1".to_string(), "no-2".to_string()]);
}

// T-890: cap dedicado de presença (`MAX_STUDIO_PRESENCES = 256`, cache.rs) —
// `node_id` forjado não pode inundar o cache; a instância EXISTENTE sempre
// atualiza mesmo com o cap saturado (semântica "soft" dos demais caps).
#[test]
fn studio_node_presence_respeita_cap_de_256_instancias() {
    let caches = TopicCaches::default();
    for i in 0..256 {
        let (p, aceito) =
            caches.upsert_studio_node_presence(make_presence(&format!("no-{i}"), i as u64));
        assert!(aceito, "instância {i} dentro do cap deve ser admitida");
        assert_eq!(p.node_id, format!("no-{i}"));
    }
    // Cap saturado: instância NOVA é rejeitada...
    let (fora, aceito) = caches.upsert_studio_node_presence(make_presence("no-fora-do-cap", 999));
    assert!(!aceito, "instância além do cap 256 deve ser rejeitada");
    assert_eq!(fora.node_id, "no-fora-do-cap");
    let todas = caches.all_studio_node_presences();
    assert_eq!(todas.len(), 256, "cache deve parar no cap");
    assert!(
        todas.iter().all(|p| p.node_id != "no-fora-do-cap"),
        "rejeitada não pode ter entrado no cache"
    );
    // ...mas a EXISTENTE (heartbeat do nó já admitido) continua atualizando.
    let (_, renova) = caches.upsert_studio_node_presence(make_presence("no-0", 10_000));
    assert!(
        renova,
        "heartbeat de instância existente não pode ser barrado"
    );
    assert!(caches
        .all_studio_node_presences()
        .iter()
        .any(|p| p.node_id == "no-0" && p.last_seen_ns == 10_000));
}

#[test]
fn outputs_dedup_por_seq_num() {
    let caches = TopicCaches::new();
    let out = |seq: u32, ts: u64| dds_contract::generated::dds_llm_orchestrator::TaskOutput {
        task_id: "t1".into(),
        seq_num: seq,
        content: format!("c{seq}"),
        is_final: false,
        finish_reason: 0,
        agent_id: "a".into(),
        token_count: 1,
        emitted_at_ns: ts,
    };
    caches.push_output(out(0, 10));
    caches.push_output(out(1, 20));
    caches.push_output(out(0, 30)); // reentrega com ts maior → substitui
    caches.push_output(out(0, 15)); // reentrega antiga → ignora

    let outs = caches.outputs_of("t1");
    assert_eq!(outs.len(), 2, "reentrega duplicou seq_num");
    assert_eq!(outs[0].emitted_at_ns, 30);
}

#[test]
fn outputs_limitam_chunks_e_chaves_distintas() {
    let caches = TopicCaches::new();
    let output =
        |task_id: String, seq_num: u32| dds_contract::generated::dds_llm_orchestrator::TaskOutput {
            task_id,
            seq_num,
            content: String::new(),
            is_final: false,
            finish_reason: 0,
            agent_id: "a".into(),
            token_count: 0,
            emitted_at_ns: seq_num as u64,
        };

    // Teto por chave: `MAX_CHUNKS_PER_KEY` (8192 desde 2026-12-09; era 256,
    // que falhava todo stream real com mais de 256 chunks). A constante é
    // `pub(crate)` e o valor é espelhado aqui de propósito: mudou o teto,
    // este teste tem de mudar junto.
    const MAX_CHUNKS_PER_KEY: usize = 8192;
    let total = MAX_CHUNKS_PER_KEY as u32 + 100;
    for seq_num in 0..total {
        caches.push_output(output("uma-task".into(), seq_num));
    }
    let outs = caches.outputs_of("uma-task");
    assert_eq!(outs.len(), MAX_CHUNKS_PER_KEY);
    // A política descarta o chunk MAIS ANTIGO (o final do stream fica intacto).
    assert_eq!(outs[0].seq_num, 100, "o chunk mais antigo foi descartado");
    assert_eq!(outs[MAX_CHUNKS_PER_KEY - 1].seq_num, total - 1);

    for task_num in 0..2050 {
        caches.push_output(output(format!("task-{task_num}"), 0));
    }
    assert!(caches.outputs.len() <= 2048);
}

#[test]
fn beyond_the_cap_the_oldest_chunks_are_evicted_and_the_stream_becomes_gappy() {
    // Com os novos perfis de geração (até 131 072 tokens por chamada), um
    // stream pode passar de 8192 chunks. O cache descarta os MAIS ANTIGOS: o
    // que sobra começa em seq > 0 e a montagem do artefato falha de forma
    // tipada (nunca trunca em silêncio). Limitação registrada em
    // specs/experimental-readiness/STREAMING_VALIDATION_REPORT.md.
    let caches = TopicCaches::new();
    for seq in 0..20_000u32 {
        caches.push_output(dds_contract::generated::dds_llm_orchestrator::TaskOutput {
            task_id: "stream-longo".into(),
            seq_num: seq,
            content: String::new(),
            is_final: seq + 1 == 20_000,
            finish_reason: if seq + 1 == 20_000 { 1 } else { 0 },
            agent_id: "a".into(),
            token_count: 8,
            emitted_at_ns: seq as u64,
        });
    }
    let outs = caches.outputs_of("stream-longo");
    assert_eq!(outs.len(), 8192, "teto por chave");
    assert_eq!(
        outs[0].seq_num,
        20_000 - 8_192,
        "o chunk mais antigo foi descartado"
    );
    assert!(outs[0].seq_num > 0, "o stream montado começa com buraco");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 16)]
async fn stress_concorrencia_sem_corrupcao() {
    let caches = Arc::new(TopicCaches::new());
    const WRITERS: usize = 8;
    const PER_WRITER: usize = 200;

    let mut handles = Vec::new();
    for w in 0..WRITERS {
        let c = Arc::clone(&caches);
        handles.push(tokio::spawn(async move {
            for i in 0..PER_WRITER {
                let id = format!("task-{w}-{i}");
                c.upsert_task(make_task(&id, 0, 100));
                // avança status (monotônico)
                c.upsert_task(make_task(&id, 3, 200));
            }
        }));
    }
    // Leitores concorrentes
    for _ in 0..4 {
        let c = Arc::clone(&caches);
        handles.push(tokio::spawn(async move {
            for _ in 0..500 {
                let all = c.all_tasks();
                for t in all {
                    // leitura consistente: status nunca regride numa mesma leitura
                    assert!(
                        t.status == 0 || t.status == 3,
                        "status intermediário corrompido: {}",
                        t.status
                    );
                }
                tokio::task::yield_now().await;
            }
        }));
    }
    for h in handles {
        h.await.unwrap();
    }

    let all = caches.all_tasks();
    assert_eq!(all.len(), WRITERS * PER_WRITER);
    assert!(
        all.iter().all(|t| t.status == 3),
        "nem toda task chegou ao status 3"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn disputa_mesmo_id_sem_regressao() {
    // Regressão de RUST-CACHE-006B: duas primeiras-inserções concorrentes do
    // mesmo task_id, em ordens inversas de status/timestamp por rodada.
    // 10.000 disputas (aceite da Fase 2.1 do plano de correção).
    for round in 0..10_000 {
        let caches = Arc::new(TopicCaches::new());
        let c1 = Arc::clone(&caches);
        let c2 = Arc::clone(&caches);
        let id = format!("race-{round}");
        let id2 = id.clone();
        // Alterna quem dispara primeiro entre a versão fraca e a forte.
        let (h1, h2) = if round % 2 == 0 {
            (
                tokio::spawn(async move { c1.upsert_task(make_task(&id, 1, 100)) }),
                tokio::spawn(async move { c2.upsert_task(make_task(&id2, 2, 50)) }),
            )
        } else {
            (
                tokio::spawn(async move { c1.upsert_task(make_task(&id, 2, 50)) }),
                tokio::spawn(async move { c2.upsert_task(make_task(&id2, 1, 100)) }),
            )
        };
        let _ = tokio::join!(h1, h2);
        let final_ = caches.read_task(&format!("race-{round}")).unwrap();
        assert_eq!(final_.status, 2, "versão mais fraca venceu a disputa");
    }
}

#[test]
fn primeira_insercao_deterministica_ambas_as_ordens() {
    // Versão sequencial (determinística) da disputa: cobre as duas ordens
    // sem depender de scheduling.
    for (s1, s2) in [(1, 2), (2, 1)] {
        let caches = TopicCaches::new();
        caches.upsert_task(make_task("det", s1, 100));
        let out = caches.upsert_task(make_task("det", s2, 50));
        assert!(out.is_accepted());
        assert_eq!(
            caches.read_task("det").unwrap().status,
            2,
            "ordem ({s1} -> {s2}) regrediu o status"
        );
    }
}

#[test]
fn cache_saturado_rejeita_sem_entregar_e_recupera_apos_eviction() {
    // RUST-CACHE-006: toda amostra Accepted é imediatamente legível; após o
    // cap, eviction de terminais volta a aceitar tasks novas.
    let caches = TopicCaches::new();
    for i in 0..2048 {
        let r = caches.upsert_task(make_task(&format!("fill-{i}"), 0, 100 + i as u64));
        assert!(r.is_accepted(), "inserção {i} deveria ser aceita");
    }

    // Saturado: task nova é rejeitada e NÃO pode ser lida de volta.
    let rejected = caches.upsert_task(make_task("overflow-1", 0, 9999));
    assert!(
        !rejected.is_accepted(),
        "task nova deveria ser rejeitada no cap"
    );
    assert!(
        caches.read_task("overflow-1").is_none(),
        "amostra rejeitada não pode estar no cache"
    );
    let stats = caches.task_cache_stats();
    assert_eq!(stats.tasks_rejected, 1);
    assert_eq!(stats.tasks_len, 2048);

    // Tasks existentes continuam atualizáveis mesmo no cap (Occupied path).
    assert!(caches
        .upsert_task(make_task("fill-0", 1, 200))
        .is_accepted());

    // Marca uma task como terminal antiga → o próximo upsert de id novo
    // dispara eviction sob pressão e passa a ser aceito.
    let mut terminal = make_task("fill-1", 3, 50);
    terminal.completed_at_ns = 53; // ns epoch → muito mais velho que o TTL
    assert!(caches.upsert_task(terminal).is_accepted());

    let accepted = caches.upsert_task(make_task("overflow-2", 0, 8888));
    assert!(
        accepted.is_accepted(),
        "após eviction de terminais o cache deve aceitar novas tasks"
    );
    assert!(
        caches.read_task("overflow-2").is_some(),
        "toda amostra Accepted deve ser legível via read_task"
    );
    assert!(
        caches.read_task("fill-1").is_none(),
        "terminal antiga deveria ter sido evictada sob pressão"
    );
    let stats = caches.task_cache_stats();
    assert!(stats.tasks_evicted >= 1);
    assert_eq!(stats.tasks_rejected, 1);
}
