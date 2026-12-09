//! Catálogo de capacidades semânticas versionado (M2-02/M3-01).
//!
//! Distinto de `ModelSpecialization` (eixo modelo): capacidades são CLASSES
//! de trabalho (Prompt Master §3). O catálogo é a autoridade de rótulos
//! válidos para `Routing.Decision.capability_probabilities`,
//! `Agent.Capabilities.capabilities` e `PlanNode.required_capabilities`.
//! Versão 1 = mesma lista do worker Python (`questions.py::CAPABILITY_CATALOG`)
//! — paridade travada por teste no `tests/catalog_parity.rs`.

/// Catálogo imutável por revisão.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Catalog {
    pub revision: u32,
    pub labels: &'static [&'static str],
}

/// Revisão 1 (fase 900). NÃO reordenar/renomear sem nova revisão: os rótulos
/// entram em TypeObjects? Não — entram no wire como strings dos tópicos
/// novos; a revisão é fixada por intenção (`capability_catalog_revision`).
pub const V1: Catalog = Catalog {
    revision: 1,
    labels: &[
        "rust_refactor",
        "python_refactor",
        "unit_testing",
        "security_audit",
        "code_review",
        "research",
        "summarization",
        "translation",
    ],
};

/// Catálogo ativo (hoje: V1).
pub const fn catalog_v1() -> Catalog {
    V1
}

/// Revisão 2 (Frontier DAG, ADR-03): os 8 rótulos de V1 **mais** `analysis` e
/// `general`, na ordem do `plan_proposal_v1` do pacote. V1 permanece intacto
/// (caminho Q12/A1); a revisão é pinada por intenção/anúncio.
pub const V2: Catalog = Catalog {
    revision: 2,
    labels: &[
        "analysis",
        "research",
        "rust_refactor",
        "python_refactor",
        "unit_testing",
        "security_audit",
        "code_review",
        "summarization",
        "translation",
        "general",
    ],
};

/// Catálogo por revisão pinada (`None` = revisão desconhecida — o chamador
/// rejeita com causa tipada, nunca cai para "a mais recente").
pub const fn catalog_for(revision: u32) -> Option<Catalog> {
    match revision {
        1 => Some(V1),
        2 => Some(V2),
        _ => None,
    }
}

impl Catalog {
    pub fn contains(&self, label: &str) -> bool {
        self.labels.contains(&label)
    }

    /// Rótulos desconhecidos de um conjunto (para rejeição tipada).
    pub fn unknown<'a, I: IntoIterator<Item = &'a str>>(&self, labels: I) -> Vec<&'a str> {
        labels.into_iter().filter(|l| !self.contains(l)).collect()
    }

    /// Rótulos duplicados (para rejeição de distribuição com duplicatas).
    pub fn duplicates<'a, I: IntoIterator<Item = &'a str>>(labels: I) -> Vec<&'a str> {
        let mut seen = std::collections::HashSet::new();
        let mut dups = Vec::new();
        for l in labels {
            if !seen.insert(l) {
                dups.push(l);
            }
        }
        dups
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v2_has_ten_labels_and_extends_v1() {
        assert_eq!(V2.revision, 2);
        assert_eq!(V2.labels.len(), 10);
        assert!(Catalog::duplicates(V2.labels.iter().copied()).is_empty());
        for label in V1.labels {
            assert!(V2.contains(label), "V2 precisa conter {label} de V1");
        }
        assert!(V2.contains("analysis"));
        assert!(V2.contains("general"));
        assert!(!V1.contains("analysis"));
        assert!(!V1.contains("general"));
    }

    #[test]
    fn catalog_for_is_pinned_by_revision() {
        assert_eq!(catalog_for(1).map(|c| c.revision), Some(1));
        assert_eq!(catalog_for(2).map(|c| c.revision), Some(2));
        assert!(catalog_for(3).is_none());
        assert!(catalog_for(0).is_none());
    }

    #[test]
    fn v1_has_eight_labels_no_duplicates() {
        assert_eq!(V1.revision, 1);
        assert_eq!(V1.labels.len(), 8);
        assert!(Catalog::duplicates(V1.labels.iter().copied()).is_empty());
    }

    #[test]
    fn membership_and_unknown() {
        assert!(V1.contains("rust_refactor"));
        assert!(!V1.contains("Rust_refactor")); // case-sensitive: rótulo é id
        assert_eq!(V1.unknown(["rust_refactor", "magic"]), vec!["magic"]);
    }
}
