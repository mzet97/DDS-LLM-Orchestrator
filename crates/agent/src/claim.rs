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

/// Fases monotônicas separadas do caminho de claim e execução (T-914-17).
///
/// Todas as durações são em nanossegundos medidos com `std::time::Instant` no
/// mesmo processo (nunca subtração de relógios entre máquinas nem subtração de
/// medianas). Separa explicitamente:
/// 1. `slot_wait_ns`: fila interna até obter o permit de slot;
/// 2. `write_assigned_ns`: `dds_write` de `ASSIGNED`;
/// 3. `confirm_delay_ns`: espera deliberada (`AGENT_CONFIRM_DELAY_MS`);
/// 4. `readback_ns`: releitura de ownership no RHC (`read_task_mesh`);
/// 5. `exec_start_ns`: confirmação de ownership até `RUNNING` publicado;
/// 6. `inference_ns`: duração da inferência no engine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClaimPhaseTimings {
    pub slot_wait_ns: u64,
    pub write_assigned_ns: u64,
    pub confirm_delay_ns: u64,
    pub readback_ns: u64,
    pub readback_polls: u32,
    pub exec_start_ns: u64,
    pub inference_ns: u64,
    pub output_publish_ns: u64,
}

impl ClaimPhaseTimings {
    /// Soma das fases que compõem `t_agent_queue_ns` (do write de `ASSIGNED` ao
    /// início efetivo da execução em `RUNNING`), destacando o peso de
    /// `confirm_delay_ns` frente ao custo DDS/local real.
    pub const fn claim_to_running_ns(&self) -> u64 {
        self.write_assigned_ns
            .saturating_add(self.confirm_delay_ns)
            .saturating_add(self.readback_ns)
            .saturating_add(self.exec_start_ns)
    }

    /// Parte de `claim_to_running_ns` que NÃO é a espera deliberada configurada.
    pub const fn non_delay_overhead_ns(&self) -> u64 {
        self.write_assigned_ns
            .saturating_add(self.readback_ns)
            .saturating_add(self.exec_start_ns)
    }
}

/// Atraso controlado determinístico (ms) para o ensaio T07 com atraso variável
/// na aplicação (`AGENT_CLAIM_JITTER_MS`). `0` quando `max_ms == 0`.
pub fn controlled_claim_jitter_ms(
    agent_id: &str,
    task_id: &str,
    retry_count: u32,
    max_ms: u64,
) -> u64 {
    if max_ms == 0 {
        return 0;
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in agent_id
        .as_bytes()
        .iter()
        .chain(b":")
        .chain(task_id.as_bytes())
        .chain(&retry_count.to_le_bytes())
    {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h % (max_ms + 1)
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
