//! Claim loop e seleção de tasks (REQ-201, REQ-207, T-202, T-203).
//!
//! - Assina Tasks via DDS (stream async)
//! - Filtra por especialização e target_agent
//! - Claim: escreve ASSIGNED com assigned_agent
//! - Confirma ownership via readback

use dds_contract::generated::dds_llm_orchestrator::Task;
use std::collections::HashSet;

/// Canonical model specialization shared by runtime consumers (REQ-708).
pub use orch_common::ModelSpecialization as Specialization;

fn specialization_matches(specialization: Specialization, required: i32) -> bool {
    let Ok(required) = Specialization::try_from(required) else {
        return false;
    };
    specialization.can_serve(required)
}

/// Configuração do agente para claim.
#[derive(Debug, Clone)]
pub struct ClaimConfig {
    pub agent_id: String,
    pub specialization: Specialization,
    pub target_agent_prefix: String, // vazio = aceita qualquer target
}

/// Verifica se uma task é elegível para claim (variante com snapshot de
/// `HashSet` — testes/compat).
pub fn is_eligible(task: &Task, config: &ClaimConfig, claimed: &HashSet<String>) -> bool {
    is_eligible_with(task, config, |id| claimed.contains(id))
}

/// Verifica se uma task é elegível para claim com checagem pontual de
/// "já claimed por este agente?".
///
/// T-820-09: o caminho quente de ingestão DDS chamava `claimed_set().await`,
/// que CLONAVA o `HashSet` inteiro por amostra recebida; com o predicado, o
/// chamador faz um point-check (`read` + `contains`) sem cópia por amostra.
pub fn is_eligible_with<P>(task: &Task, config: &ClaimConfig, is_claimed: P) -> bool
where
    P: Fn(&str) -> bool,
{
    // Já claimed por outro (por este agente)?
    if is_claimed(&task.task_id) {
        return false;
    }

    // Só PENDING
    if task.status != 0 {
        return false;
    }

    // Elegibilidade por deadline (P0-3 do review de 2026-12-18).
    //
    // Antes havia uma regra de IDADE FIXA (10 s): uma task que envelhecia na
    // fila sem ser clamada ficava permanentemente in-claimável, e nada a
    // republicava (`check_task_deadlines` do orquestrador é só observabilidade)
    // — sob backlog as tasks eram perdidas em silêncio, nunca clamadas e nunca
    // terminais. Agora vale o `deadline_ns` do produtor, que é o mesmo critério
    // que o dispatcher já usa para descartar o claim ("task venceu aguardando
    // capacidade"). `deadline_ns == 0` significa "ausente" (tarefas legadas e
    // de teste) e não restringe.
    let now_ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    if task.deadline_ns > 0 && now_ns >= task.deadline_ns {
        return false;
    }

    // Especialização compatível?
    if !specialization_matches(config.specialization, task.model_required) {
        return false;
    }

    // target_agent compatível?
    if !config.target_agent_prefix.is_empty()
        && !task.target_agent.is_empty()
        && !task.target_agent.starts_with(&config.target_agent_prefix)
    {
        return false;
    }

    true
}

/// Cria uma task ASSIGNED a partir de uma PENDING.
pub fn claim_task(task: &Task, agent_id: &str) -> Task {
    let mut claimed = task.clone();
    claimed.assigned_agent = agent_id.to_string();
    claimed.status = 1; // ASSIGNED
    claimed.assigned_at_ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    claimed
}

/// Confirma ownership via readback (REQ-203).
/// Retorna true se este agente ainda detém a task.
pub fn confirm_ownership(task: &Task, agent_id: &str) -> bool {
    task.assigned_agent == agent_id && task.status == 1 // ASSIGNED
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> ClaimConfig {
        ClaimConfig {
            agent_id: "a1".to_string(),
            specialization: Specialization::Text,
            target_agent_prefix: String::new(),
        }
    }

    fn task(status: i32, created_at_ns: u64, deadline_ns: u64) -> Task {
        Task {
            task_id: "t1".to_string(),
            status,
            created_at_ns,
            deadline_ns,
            model_required: Specialization::Text as i32,
            ..Default::default()
        }
    }

    fn now_ns() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
    }

    /// P0-3 (review 2026-12-18): a regra de idade fixa (10 s) tornava a task
    /// permanentemente in-claimável quando ela envelhecia na fila. Com
    /// deadline no futuro, a idade não pode mais barrar o claim.
    #[test]
    fn task_antiga_com_deadline_no_futuro_continua_elegivel() {
        let t = task(
            0,
            now_ns().saturating_sub(600_000_000_000), // criada há 10 min
            now_ns() + 60_000_000_000,                // deadline em 1 min
        );
        assert!(is_eligible_with(&t, &config(), |_| false));
    }

    #[test]
    fn task_com_deadline_vencido_nao_e_elegivel() {
        let t = task(0, now_ns(), now_ns().saturating_sub(1));
        assert!(!is_eligible_with(&t, &config(), |_| false));
    }

    /// `deadline_ns == 0` significa "ausente" (tarefas legadas/testes): não
    /// restringe — antes a idade fixa as descartava depois de 10 s.
    #[test]
    fn task_sem_deadline_nao_e_restringida_por_idade() {
        let t = task(0, now_ns().saturating_sub(600_000_000_000), 0);
        assert!(is_eligible_with(&t, &config(), |_| false));
    }

    #[test]
    fn task_nao_pendente_ou_ja_claimed_continua_inelegivel() {
        let futuro = now_ns() + 60_000_000_000;
        assert!(!is_eligible_with(
            &task(1, now_ns(), futuro),
            &config(),
            |_| false
        ));
        assert!(!is_eligible_with(
            &task(0, now_ns(), futuro),
            &config(),
            |_| true
        ));
    }
}
