//! Task state machine (REQ-406, T-406).
//!
//! Transições válidas:
//! - PENDING → ASSIGNED
//! - ASSIGNED → RUNNING, PENDING (reassign), FAILED
//! - RUNNING → DONE, FAILED, PENDING (reassign)
//! - DONE, FAILED → terminal (sem transição)

use dds_contract::generated::dds_llm_orchestrator::Task;
use orch_common::FinishReason;

/// Status de task (espelha o enum IDL).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskStatus {
    Pending = 0,
    Assigned = 1,
    Running = 2,
    Done = 3,
    Failed = 4,
}

impl TaskStatus {
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Done | Self::Failed)
    }
}

impl TryFrom<i32> for TaskStatus {
    type Error = TransitionError;

    fn try_from(v: i32) -> Result<Self, Self::Error> {
        match v {
            0 => Ok(Self::Pending),
            1 => Ok(Self::Assigned),
            2 => Ok(Self::Running),
            3 => Ok(Self::Done),
            4 => Ok(Self::Failed),
            _ => Err(TransitionError::UnknownStatus { value: v }),
        }
    }
}

/// Erro de transição: inválida ou com status desconhecido no wire.
#[derive(Debug, thiserror::Error)]
pub enum TransitionError {
    #[error("transição inválida: {from:?} → {to:?}")]
    Invalid { from: TaskStatus, to: TaskStatus },
    #[error("status desconhecido no wire: {value}")]
    UnknownStatus { value: i32 },
}

/// Verifica se a transição é válida.
pub fn can_transition(from: TaskStatus, to: TaskStatus) -> bool {
    matches!(
        (from, to),
        (TaskStatus::Pending, TaskStatus::Assigned)
            | (TaskStatus::Assigned, TaskStatus::Running)
            | (TaskStatus::Assigned, TaskStatus::Pending)  // reassign
            | (TaskStatus::Assigned, TaskStatus::Failed)
            | (TaskStatus::Running, TaskStatus::Done)
            | (TaskStatus::Running, TaskStatus::Failed)
            | (TaskStatus::Running, TaskStatus::Pending) // reassign
    )
}

/// Transição segura — retorna erro se inválida ou se o status no wire
/// for desconhecido (nunca assume `Pending` silencioso).
pub fn transition(task: &mut Task, to: TaskStatus) -> Result<(), TransitionError> {
    let from = TaskStatus::try_from(task.status)?;
    if !can_transition(from, to) {
        return Err(TransitionError::Invalid { from, to });
    }
    task.status = to as i32;
    Ok(())
}

/// Assign: PENDING → ASSIGNED.
pub fn assign(task: &mut Task, agent_id: &str) -> Result<(), TransitionError> {
    transition(task, TaskStatus::Assigned)?;
    task.assigned_agent = agent_id.to_string();
    task.assigned_at_ns = now_ns();
    Ok(())
}

/// Start running: ASSIGNED → RUNNING.
pub fn start_running(task: &mut Task) -> Result<(), TransitionError> {
    transition(task, TaskStatus::Running)?;
    task.started_at_ns = now_ns();
    Ok(())
}

/// Complete: RUNNING → DONE (motivo canônico do vocabulário `FinishReason`).
pub fn complete(task: &mut Task) -> Result<(), TransitionError> {
    transition(task, TaskStatus::Done)?;
    task.completed_at_ns = now_ns();
    task.finish_reason = FinishReason::Completion.as_str().to_string();
    Ok(())
}

/// Fail: ASSIGNED/RUNNING → FAILED.
pub fn fail(task: &mut Task, reason: &str) -> Result<(), TransitionError> {
    transition(task, TaskStatus::Failed)?;
    task.completed_at_ns = now_ns();
    task.finish_reason = reason.to_string();
    Ok(())
}

/// Reassign: ASSIGNED/RUNNING → PENDING (incrementa retry_count).
///
/// Retorna `Ok(true)` se a task voltou para PENDING e `Ok(false)` se o teto
/// de retries foi atingido — nesse caso a task é transicionada para
/// FAILED com `finish_reason = "MAX_RETRIES_EXCEEDED"` (terminal; o cliente
/// deixa de esperar).
///
/// T-820-03: renova `created_at_ns = now_ns()`. A elegibilidade de claim do
/// agente rejeita task PENDING com idade > 10 s (`agent/src/claim.rs`,
/// `is_eligible`); uma task re-emitida pelo reaper com o `created_at_ns`
/// original nasceria "velha" e ficaria permanentemente in-claimável.
/// Zera também `assigned_at_ns`/`started_at_ns` para que o reaper de
/// progresso (T-820-03) não re-coleta a task recém-reatribuída.
/// EXP4: limpa `target_agent` — reatribuição é claim aberto; a decisão de
/// roteamento pertencia ao assignee que morreu, e mantê-la impediria um
/// agente com prefixo restritivo de herdar a task.
pub fn reassign(task: &mut Task, max_retries: u32) -> Result<bool, TransitionError> {
    if task.retry_count >= max_retries {
        fail(task, "MAX_RETRIES_EXCEEDED")?;
        return Ok(false);
    }
    transition(task, TaskStatus::Pending)?;
    task.retry_count += 1;
    task.assigned_agent.clear();
    task.target_agent.clear();
    task.assigned_at_ns = 0;
    task.started_at_ns = 0;
    task.created_at_ns = now_ns(); // T-820-03: renascimento — ver doc acima
    Ok(true)
}

/// O-4b: decisão do reaper ANTES de reatribuir — nunca clobrar um terminal
/// nem uma task que já está com outro dono vivo.
#[derive(Debug, Clone)]
pub enum RequeueDecision {
    /// Reatribuir a partir desta cópia (a do mesh, quando disponível).
    Requeue(Box<Task>),
    /// O mesh já mostra terminal (DONE/FAILED) — não reatribuir.
    SkipTerminal,
    /// Outro dono, com heartbeat vivo, está com a task — não reatribuir.
    SkipLiveOwner,
}

/// Igualdade por variante/campos: o `Task` gerado (feature `dds`) não
/// implementa `PartialEq`, então o derive não serve.
impl PartialEq for RequeueDecision {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (RequeueDecision::Requeue(a), RequeueDecision::Requeue(b)) => {
                a.task_id == b.task_id
                    && a.status == b.status
                    && a.assigned_agent == b.assigned_agent
            }
            (RequeueDecision::SkipTerminal, RequeueDecision::SkipTerminal) => true,
            (RequeueDecision::SkipLiveOwner, RequeueDecision::SkipLiveOwner) => true,
            _ => false,
        }
    }
}

/// Regra pura do reaper (O-4b). `stale` é a cópia do CACHE do reaper;
/// `fresh` é a releitura do mesh; `owner_alive` informa se o dono da cópia
/// fresca está com heartbeat recente.
pub fn decide_requeue(stale: &Task, fresh: Option<&Task>, owner_alive: bool) -> RequeueDecision {
    match fresh {
        Some(f) => {
            if f.status == 3 || f.status == 4 {
                return RequeueDecision::SkipTerminal;
            }
            if !f.assigned_agent.is_empty()
                && f.assigned_agent != stale.assigned_agent
                && owner_alive
            {
                return RequeueDecision::SkipLiveOwner;
            }
            RequeueDecision::Requeue(Box::new(f.clone()))
        }
        None => RequeueDecision::Requeue(Box::new(stale.clone())),
    }
}

/// Visibilidade de uma reatribuição pendente (O-4b).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReassignVisibility {
    /// O mesh já reflete o PENDING reatribuído: a entrada pode sair.
    Visible,
    /// O TTL estourou sem visibilidade: o requeue não ganhou a arbitragem
    /// (writer do dono anterior ainda registrado) — desfecho terminal.
    Expired,
    /// Ainda dentro do TTL: republicar o PENDING.
    Pending,
}

/// Regra pura do republisher (O-4b). `mesh` é a releitura do mesh; `pending` é
/// a task reatribuída que se tentou publicar; `elapsed` é o tempo desde a
/// primeira tentativa.
pub fn decide_reassign_visibility(
    mesh: Option<&Task>,
    pending: &Task,
    elapsed: std::time::Duration,
    ttl: std::time::Duration,
) -> ReassignVisibility {
    if let Some(mesh) = mesh {
        if mesh.status == 0
            && mesh.retry_count == pending.retry_count
            && mesh.assigned_agent.is_empty()
        {
            return ReassignVisibility::Visible;
        }
    }
    if elapsed > ttl {
        ReassignVisibility::Expired
    } else {
        ReassignVisibility::Pending
    }
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_task(status: i32) -> Task {
        Task {
            status,
            ..Task::default()
        }
    }

    fn pending_task(retry: u32) -> Task {
        let mut t = make_task(0);
        t.retry_count = retry;
        t
    }

    #[test]
    fn reassign_is_visible_when_mesh_matches_the_pending_requeue() {
        let pending = pending_task(1);
        let mut mesh = make_task(0);
        mesh.retry_count = 1;
        assert_eq!(
            decide_reassign_visibility(
                Some(&mesh),
                &pending,
                std::time::Duration::from_secs(1),
                std::time::Duration::from_secs(60)
            ),
            ReassignVisibility::Visible
        );
    }

    #[test]
    fn reassign_stays_pending_while_the_previous_owner_holds_the_instance() {
        let pending = pending_task(1);
        // mesh ainda mostra o dono anterior (RUNNING, retry antigo)
        let mut mesh = make_task(2);
        mesh.retry_count = 0;
        mesh.assigned_agent = "agente-antigo".to_string();
        assert_eq!(
            decide_reassign_visibility(
                Some(&mesh),
                &pending,
                std::time::Duration::from_secs(10),
                std::time::Duration::from_secs(60)
            ),
            ReassignVisibility::Pending
        );
    }

    #[test]
    fn reassign_expires_after_the_ttl_and_requires_a_terminal_outcome() {
        let pending = pending_task(1);
        let mut mesh = make_task(2);
        mesh.assigned_agent = "agente-antigo".to_string();
        assert_eq!(
            decide_reassign_visibility(
                Some(&mesh),
                &pending,
                std::time::Duration::from_secs(61),
                std::time::Duration::from_secs(60)
            ),
            ReassignVisibility::Expired
        );
        // sem amostra no mesh também expira
        assert_eq!(
            decide_reassign_visibility(
                None,
                &pending,
                std::time::Duration::from_secs(61),
                std::time::Duration::from_secs(60)
            ),
            ReassignVisibility::Expired
        );
    }

    #[test]
    fn test_valid_transitions() {
        let mut t = make_task(0); // PENDING
        assert!(assign(&mut t, "agent-1").is_ok());
        assert_eq!(t.status, 1); // ASSIGNED

        assert!(start_running(&mut t).is_ok());
        assert_eq!(t.status, 2); // RUNNING

        assert!(complete(&mut t).is_ok());
        assert_eq!(t.status, 3); // DONE
    }

    #[test]
    fn test_invalid_transition_rejected() {
        let mut t = make_task(3); // DONE (terminal)
        assert!(transition(&mut t, TaskStatus::Pending).is_err());
    }

    #[test]
    fn test_complete_emits_canonical_finish_reason() {
        // Given: RUNNING / When: completa / Then: string canônica com ida-e-volta ao FR_*
        let mut t = make_task(2);
        complete(&mut t).unwrap();
        assert_eq!(t.finish_reason, "COMPLETION");
        assert_eq!(
            FinishReason::parse(&t.finish_reason),
            Some(FinishReason::Completion)
        );
        assert_eq!(i32::from(FinishReason::Completion), 1); // FR_COMPLETION
    }

    #[test]
    fn test_unknown_wire_status_rejected() {
        // Given: status fora do enum (wire corrompido)
        let mut t = make_task(99);
        // When: tenta qualquer transição / Then: rejeita sem tocar na task
        let err = transition(&mut t, TaskStatus::Assigned).unwrap_err();
        assert!(matches!(err, TransitionError::UnknownStatus { value: 99 }));
        assert_eq!(t.status, 99);
    }

    #[test]
    fn test_mesh_terminal_blocks_requeue() {
        let mut stale = make_task(2);
        stale.assigned_agent = "o4b-a".into();
        let mut fresh = make_task(3); // DONE
        fresh.assigned_agent = "o4b-b".into();
        assert_eq!(
            decide_requeue(&stale, Some(&fresh), true),
            RequeueDecision::SkipTerminal
        );
    }

    #[test]
    fn test_live_other_owner_blocks_requeue() {
        let mut stale = make_task(2);
        stale.assigned_agent = "o4b-a".into();
        let mut fresh = make_task(2);
        fresh.assigned_agent = "o4b-b".into();
        assert_eq!(
            decide_requeue(&stale, Some(&fresh), true),
            RequeueDecision::SkipLiveOwner
        );
    }

    #[test]
    fn test_dead_other_owner_requeues_from_fresh() {
        let mut stale = make_task(2);
        stale.assigned_agent = "o4b-a".into();
        let mut fresh = make_task(2);
        fresh.assigned_agent = "o4b-b".into();
        match decide_requeue(&stale, Some(&fresh), false) {
            RequeueDecision::Requeue(t) => {
                assert_eq!(t.assigned_agent, "o4b-b", "usa a copia do mesh");
            }
            other => panic!("esperava Requeue, veio {other:?}"),
        }
    }

    #[test]
    fn test_no_fresh_falls_back_to_stale() {
        let mut stale = make_task(2);
        stale.assigned_agent = "o4b-a".into();
        match decide_requeue(&stale, None, false) {
            RequeueDecision::Requeue(t) => assert_eq!(t.assigned_agent, "o4b-a"),
            other => panic!("esperava Requeue, veio {other:?}"),
        }
    }

    #[test]
    fn test_reassign_increments_retry() {
        let mut t = make_task(1); // ASSIGNED
        t.retry_count = 0;
        assert!(reassign(&mut t, 3).unwrap());
        assert_eq!(t.retry_count, 1);
        assert_eq!(t.status, 0); // PENDING
    }

    #[test]
    fn test_reassign_max_retries_fails() {
        let mut t = make_task(1); // ASSIGNED
        t.retry_count = 3;
        assert!(!reassign(&mut t, 3).unwrap());
        assert_eq!(t.status, 4); // FAILED
                                 // T-820-03: o motivo terminal é observável pelo cliente — é o que
                                 // destrava o `submit()` que aguardava DONE/FAILED.
        assert_eq!(t.finish_reason, "MAX_RETRIES_EXCEEDED");
    }

    /// T-820-03: `reassign` renova `created_at_ns` — task re-emitida com o
    /// nascimento original (>10 s) seria rejeitada pelo filtro de idade de
    /// `agent/src/claim.rs::is_eligible` e ficaria permanentemente
    /// in-claimável (P0-2 do code review de 2026-10-04).
    #[test]
    fn test_reassign_renova_created_at_ns() {
        let mut t = make_task(1); // ASSIGNED
        t.created_at_ns = 1; // nascimento "antigo" (1 ns após a época)
        t.assigned_at_ns = 42;
        t.started_at_ns = 43;
        assert!(reassign(&mut t, 3).unwrap());
        assert_eq!(t.status, 0); // PENDING
        assert!(
            t.created_at_ns > 1_000_000_000,
            "created_at_ns deveria ter sido renovado para ~agora, veio {}",
            t.created_at_ns
        );
        // Timestamps da tentativa morta zerados: o reaper de progresso
        // (T-820-03) não pode re-coletar a task recém-reatribuída.
        assert_eq!(t.assigned_at_ns, 0);
        assert_eq!(t.started_at_ns, 0);
        // No caminho FAILED (max retries) o created_at_ns NÃO é renovado:
        // a task está terminal, não vai ser re-claimada.
        let mut dead = make_task(2);
        dead.created_at_ns = 1;
        dead.retry_count = 3;
        assert!(!reassign(&mut dead, 3).unwrap());
        assert_eq!(dead.created_at_ns, 1);
        assert_eq!(dead.status, 4);
    }

    #[test]
    fn test_reclaim_after_reassign_full_cycle() {
        // Given: tentativa 1 estagnada em RUNNING (reaper detectou inatividade)
        let mut t = make_task(2);
        t.assigned_agent = "agent-1".into();
        t.retry_count = 0;
        // When: reaper devolve a PENDING e outro agente reivindica e conclui
        assert!(reassign(&mut t, 3).unwrap());
        assert_eq!(t.status, 0); // PENDING
        assert!(t.assigned_agent.is_empty()); // sem dono — tentativa antiga invalidada
        assert_eq!(t.retry_count, 1);
        assert!(assign(&mut t, "agent-2").is_ok());
        assert!(start_running(&mut t).is_ok());
        // Then: conclusão da tentativa 2 fecha o ciclo com motivo canônico
        assert!(complete(&mut t).is_ok());
        assert_eq!(t.status, 3); // DONE
        assert_eq!(t.finish_reason, "COMPLETION");
        // RESÍDUO DOCUMENTADO (§25.2 do entendimento): `TaskOutput` não carrega
        // tentativa/retry — outputs da tentativa 1 com mesmo (task_id, seq_num)
        // são indistinguíveis dos da tentativa 2 (sem fencing fim-a-fim).
    }

    /// EXP4 (injeção forçada): reatribuição limpa `target_agent` — a decisão
    /// de roteamento morre com o assignee; sem isso, um agente sobrevivente
    /// com `target_agent_prefix` restritivo jamais herdaria a task
    /// direcionada à vítima (starvation da recuperação).
    #[test]
    fn test_reassign_limpa_target_agent() {
        let mut t = make_task(1); // ASSIGNED
        t.assigned_agent = "agent-vitima".into();
        t.target_agent = "agent-vitima".into();
        assert!(reassign(&mut t, 3).unwrap());
        assert_eq!(t.status, 0); // PENDING
        assert!(t.assigned_agent.is_empty());
        assert!(
            t.target_agent.is_empty(),
            "target_agent deveria ter sido limpo na reatribuição, veio {:?}",
            t.target_agent
        );
    }
}
