//! Admissão sob pressão do cache de tasks (fase 914, REQ-914-02; T-914-06).
//!
//! Causa verificada na T01 (`evidence/t01/`): cheio, o cache só liberava
//! terminais com mais de 30 s; com terminais recentes (o caso de qualquer
//! corrida curta), toda chave nova era recusada nos dois processos.
//!
//! Aceite: sob pressão nunca sai tarefa ativa; sai a terminal mais antiga,
//! seja de que idade for; só com tudo ativo há recusa, e ela é tipada e
//! contada. Sem DDS — só o cache.

use dds_contract::generated::dds_llm_orchestrator::Task;
use dds_dataspace::cache::{CacheKind, CacheLimits, RejectReason, TopicCaches};

/// `MAX_TASKS_IN_CACHE` (cache.rs): `pub(crate)`, espelhado aqui como nos
/// outros testes de proteção.
const CAP: usize = 2048;

const PENDING: i32 = 0;
const ASSIGNED: i32 = 1;
const DONE: i32 = 3;

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}

fn task(id: &str, status: i32, completed_at_ns: u64) -> Task {
    Task {
        task_id: id.into(),
        client_id: "c".into(),
        assigned_agent: if status >= ASSIGNED {
            "agent-01".into()
        } else {
            String::new()
        },
        target_agent: String::new(),
        model_required: 0,
        model_name: "qwen".into(),
        messages_json: "[]".into(),
        temperature: 0.7,
        max_tokens: 8,
        stream: false,
        status,
        priority: 5,
        created_at_ns: 1,
        assigned_at_ns: if status >= ASSIGNED { 2 } else { 0 },
        started_at_ns: if status >= 2 { 3 } else { 0 },
        completed_at_ns,
        deadline_ns: 0,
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

/// Pressão com terminal recente no cache: sai a terminal MAIS ANTIGA, e só ela.
/// Antes da 914 as duas terminais tinham menos de 30 s e a task nova era recusada.
#[test]
fn sob_pressao_sai_a_terminal_mais_antiga_mesmo_recente() {
    let caches = TopicCaches::new();
    let now = now_ns();
    for i in 0..(CAP - 2) {
        let r = caches.upsert_task(task(&format!("ativa-{i}"), PENDING, 0));
        assert!(r.is_accepted(), "ativa-{i} deveria entrar");
    }
    assert!(caches
        .upsert_task(task("terminal-velha", DONE, now - 10_000_000))
        .is_accepted());
    assert!(caches
        .upsert_task(task("terminal-nova", DONE, now))
        .is_accepted());
    assert_eq!(caches.task_cache_stats().tasks_len, CAP);

    let nova = caches.upsert_task(task("nova", PENDING, 0));
    assert!(
        nova.is_accepted(),
        "com terminal no cache a task nova tem de entrar: sob pressão sai a terminal mais antiga, não a task nova"
    );
    assert!(
        caches.read_task("nova").is_some(),
        "toda amostra Accepted tem de ser legível"
    );
    assert!(
        caches.read_task("terminal-velha").is_none(),
        "a terminal mais antiga deveria ter saído"
    );
    assert!(
        caches.read_task("terminal-nova").is_some(),
        "a terminal mais nova deveria ficar"
    );
    for i in 0..(CAP - 2) {
        assert!(
            caches.read_task(&format!("ativa-{i}")).is_some(),
            "ativa-{i} não pode sair"
        );
    }
    let stats = caches.task_cache_stats();
    assert_eq!(stats.tasks_len, CAP);
    assert_eq!(stats.tasks_rejected, 0, "nada deveria ser recusado");
    assert_eq!(stats.tasks_evicted, 1);
}

/// Fluxo contínuo de 5.000 IDs (cada um nasce PENDING e termina logo depois):
/// nada é recusado, o cache fica no teto e ficam as mais recentes. As ativas de
/// longa duração, postas no início, estão lá do começo ao fim.
#[test]
fn fluxo_continuo_de_5000_ids_nao_recusa_nada_e_fica_no_teto() {
    const N: usize = 5_000;
    const LONGAS: usize = 8;
    let caches = TopicCaches::new();
    let now = now_ns();
    for i in 0..LONGAS {
        assert!(caches
            .upsert_task(task(&format!("longa-{i}"), ASSIGNED, 0))
            .is_accepted());
    }
    for i in 0..N {
        let id = format!("fluxo-{i}");
        let r = caches.upsert_task(task(&id, PENDING, 0));
        assert!(
            r.is_accepted(),
            "fluxo contínuo: a task {i} foi recusada com o cache cheio de terminais recentes"
        );
        assert!(caches
            .upsert_task(task(&id, DONE, now + i as u64))
            .is_accepted());
    }
    let stats = caches.task_cache_stats();
    assert_eq!(stats.tasks_rejected, 0);
    assert_eq!(stats.tasks_len, CAP, "o teto de memória continua valendo");
    assert_eq!(stats.tasks_evicted as usize, N - (CAP - LONGAS));
    for i in 0..LONGAS {
        assert!(
            caches.read_task(&format!("longa-{i}")).is_some(),
            "longa-{i} não pode sair"
        );
    }
    for k in 0..(CAP - LONGAS) {
        let id = format!("fluxo-{}", N - 1 - k);
        assert!(
            caches.read_task(&id).is_some(),
            "a terminal recente {id} deveria estar no cache"
        );
    }
    assert!(
        caches.read_task("fluxo-0").is_none(),
        "a mais antiga deveria ter saído"
    );
}

/// Proteção que já valia (RUST-CACHE-006): com o cache cheio de ATIVAS, a
/// chave nova é recusada sem entrar e é contada; chave existente continua
/// atualizável.
#[test]
fn so_com_ativas_a_chave_nova_e_recusada_e_contada() {
    let caches = TopicCaches::new();
    for i in 0..CAP {
        assert!(caches
            .upsert_task(task(&format!("ativa-{i}"), PENDING, 0))
            .is_accepted());
    }
    let r = caches.upsert_task(task("além", PENDING, 0));
    assert!(
        !r.is_accepted(),
        "sem terminal a remover, a chave nova tem de ser recusada"
    );
    assert!(
        caches.read_task("além").is_none(),
        "amostra recusada não fica no cache"
    );
    for i in 0..CAP {
        assert!(
            caches.read_task(&format!("ativa-{i}")).is_some(),
            "ativa-{i} não pode sair"
        );
    }
    let stats = caches.task_cache_stats();
    assert_eq!(stats.tasks_len, CAP);
    assert_eq!(stats.tasks_rejected, 1);
    assert_eq!(stats.tasks_evicted, 0, "tarefa ativa nunca é removida");
    assert!(caches
        .upsert_task(task("ativa-0", ASSIGNED, 0))
        .is_accepted());
    assert_eq!(caches.read_task("ativa-0").unwrap().status, ASSIGNED);
}

/// Só com ativas no cache: a recusa diz o motivo e conta no tópico de tasks.
/// (Capacidade pequena via `CacheLimits`; o comportamento é o mesmo do cap
/// default — ver `so_com_ativas_a_chave_nova_e_recusada_e_contada`.)
#[test]
fn so_com_ativas_a_recusa_e_tipada_e_contada_por_topico() {
    let mut caches = TopicCaches::new();
    caches.set_limits(CacheLimits { max_tasks: 3 });
    assert_eq!(caches.max_tasks(), 3);
    for id in ["a", "b", "c"] {
        assert!(caches.upsert_task(task(id, PENDING, 0)).is_accepted());
    }
    let r = caches.upsert_task(task("d", PENDING, 0));
    assert!(!r.is_accepted());
    assert_eq!(r.rejection_reason(), Some(RejectReason::CacheFullActive));
    assert_eq!(r.rejection_reason().unwrap().as_str(), "CacheFullActive");
    assert_eq!(caches.rejections_of(CacheKind::Tasks), 1);
    assert_eq!(caches.task_cache_stats().tasks_rejected, 1);
    // O total dos DEMAIS caches não inclui a recusa de tasks.
    assert_eq!(caches.cache_rejections(), 0);
    // A chave existente continua atualizável e a atualização nunca é recusa tipada.
    let up = caches.upsert_task(task("a", ASSIGNED, 0));
    assert!(up.is_accepted() && up.rejection_reason().is_none());
    assert_eq!(caches.rejections_of(CacheKind::Tasks), 1);
}

/// Abaixo do limite não há retirada por idade nem recusa: a retirada de 30 s
/// só entra sob pressão (ou na limpeza explícita de quem chama).
#[test]
fn abaixo_do_limite_nada_sai_nada_e_recusado() {
    let mut caches = TopicCaches::new();
    caches.set_limits(CacheLimits { max_tasks: 4 });
    let now = now_ns();
    assert!(caches.upsert_task(task("ativa", PENDING, 0)).is_accepted());
    // Terminal de dois minutos atrás: além da retirada de 30 s, e fica.
    assert!(caches
        .upsert_task(task("antiga", DONE, now - 120_000_000_000))
        .is_accepted());
    assert!(caches.upsert_task(task("outra", ASSIGNED, 0)).is_accepted());
    assert!(caches.upsert_task(task("mais", PENDING, 0)).is_accepted());
    assert!(
        caches.read_task("antiga").is_some(),
        "abaixo do teto ela fica"
    );
    let stats = caches.task_cache_stats();
    assert_eq!(
        (stats.tasks_len, stats.tasks_rejected, stats.tasks_evicted),
        (4, 0, 0)
    );
}
