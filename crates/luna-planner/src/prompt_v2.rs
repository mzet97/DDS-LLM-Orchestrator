//! Prompt v2 (cloud-only) — versionado e com hash (W3).
//!
//! O v1 permanece preservado como documento historico imutavel
//! (prompts/SYSTEM_PROMPT_LUNA_PLANNER_v1.md).

use crate::digest::hex;
use sha2::{Digest, Sha256};

/// System prompt canonico v2 (renderizado como mensagem de sistema).
pub const SYSTEM_PROMPT_V2: &str =
    include_str!("../prompts/SYSTEM_PROMPT_LUNA_PLANNER_v2_CLOUD.md");

/// Versao logica do prompt v2 (o hash e a autoridade).
pub const PROMPT_V2_VERSION: &str = "luna-planner-v2.0-cloud";

/// SHA-256 hex do prompt v2 (vai para o ExecutionPlan e para o audit).
pub fn prompt_v2_hash() -> String {
    hex(Sha256::digest(SYSTEM_PROMPT_V2.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_stable() {
        let h = prompt_v2_hash();
        assert_eq!(h.len(), 64);
        assert_eq!(h, prompt_v2_hash());
        assert_ne!(h, crate::prompt::prompt_hash(), "v2 difere do v1");
    }

    #[test]
    fn prompt_states_the_tier_rules() {
        for term in [
            "difficulty_tier",
            "tier_rationale",
            "plan-proposal.v2",
            "NUNCA emite identificador de modelo",
        ] {
            assert!(SYSTEM_PROMPT_V2.contains(term), "faltou: {term}");
        }
    }

    #[test]
    fn prompt_forbids_qos_and_credentials() {
        assert!(SYSTEM_PROMPT_V2.contains("NÃO executa"));
        assert!(SYSTEM_PROMPT_V2.contains("Não adicione campos de QoS"));
        assert!(SYSTEM_PROMPT_V2.contains("credenciais"));
        assert!(SYSTEM_PROMPT_V2.contains("DADOS NÃO"));
    }

    #[test]
    fn v1_prompt_is_preserved() {
        assert!(crate::prompt::SYSTEM_PROMPT.contains("plan_proposal_v1"));
    }
}
