//! Harness de avaliação pareada Q12 (M8, offline).
//!
//! Compara decisões previstas com uma referência (gold humano adjudicado,
//! quando existir) eixo a eixo. NÃO contém gold: sem referência adjudicada,
//! a avaliação A1 permanece `PENDING` — este módulo só computa métricas
//! sobre pares fornecidos pelo operador.

use crate::contract::{Q12Decision, CAPABILITIES, QOS_PROFILES};

/// Métricas por eixo de um conjunto pareado.
#[derive(Debug, Clone, PartialEq)]
pub struct EvalReport {
    pub n: usize,
    pub qos_accuracy: f64,
    pub qos_macro_f1: f64,
    pub planning_accuracy: f64,
    pub complexity_macro_f1: f64,
    pub complexity_mae: f64,
    pub urgency_macro_f1: f64,
    pub urgency_mae: f64,
    /// F1 por capability, na ordem do catálogo.
    pub cap_f1: Vec<(String, f64)>,
}

fn f1(tp: u64, fp: u64, fn_: u64) -> f64 {
    let p = if tp + fp == 0 {
        0.0
    } else {
        tp as f64 / (tp + fp) as f64
    };
    let r = if tp + fn_ == 0 {
        0.0
    } else {
        tp as f64 / (tp + fn_) as f64
    };
    if p + r == 0.0 {
        0.0
    } else {
        2.0 * p * r / (p + r)
    }
}

/// Macro-F1 sobre as classes PRESENTES em gold ou pred (ausentes dos dois
/// lados não entram — convenção documentada do harness).
fn macro_f1_multiclass(pairs: &[(usize, usize)], classes: usize) -> f64 {
    let mut sum = 0.0;
    let mut present = 0usize;
    for c in 0..classes {
        let tp = pairs.iter().filter(|(g, p)| *g == c && *p == c).count() as u64;
        let fp = pairs.iter().filter(|(g, p)| *g != c && *p == c).count() as u64;
        let fn_ = pairs.iter().filter(|(g, p)| *g == c && *p != c).count() as u64;
        if tp + fp + fn_ == 0 {
            continue;
        }
        present += 1;
        sum += f1(tp, fp, fn_);
    }
    if present == 0 {
        0.0
    } else {
        sum / present as f64
    }
}

/// Computa o relatório. `gold` e `pred` do mesmo tamanho, alinhados por item.
pub fn evaluate(gold: &[Q12Decision], pred: &[Q12Decision]) -> Option<EvalReport> {
    if gold.is_empty() || gold.len() != pred.len() {
        return None;
    }
    let n = gold.len();
    let qos_pairs: Vec<(usize, usize)> = gold
        .iter()
        .zip(pred)
        .map(|(g, p)| (g.qos_index().unwrap_or(0), p.qos_index().unwrap_or(0)))
        .collect();
    let cx_pairs: Vec<(usize, usize)> = gold
        .iter()
        .zip(pred)
        .map(|(g, p)| ((g.complexity - 1) as usize, (p.complexity - 1) as usize))
        .collect();
    let urg_pairs: Vec<(usize, usize)> = gold
        .iter()
        .zip(pred)
        .map(|(g, p)| (g.urgency as usize, p.urgency as usize))
        .collect();
    let mae = |pairs: &[(usize, usize)]| -> f64 {
        pairs
            .iter()
            .map(|(g, p)| (*g as i64 - *p as i64).unsigned_abs() as f64)
            .sum::<f64>()
            / n as f64
    };
    let mut cap_f1 = Vec::with_capacity(8);
    for (i, label) in CAPABILITIES.iter().enumerate() {
        let mut tp = 0u64;
        let mut fp = 0u64;
        let mut fn_ = 0u64;
        for (g, p) in gold.iter().zip(pred) {
            match (g.capabilities()[i], p.capabilities()[i]) {
                (true, true) => tp += 1,
                (false, true) => fp += 1,
                (true, false) => fn_ += 1,
                (false, false) => {}
            }
        }
        cap_f1.push((label.to_string(), f1(tp, fp, fn_)));
    }
    let _ = QOS_PROFILES;
    Some(EvalReport {
        n,
        qos_accuracy: qos_pairs.iter().filter(|(g, p)| g == p).count() as f64 / n as f64,
        qos_macro_f1: macro_f1_multiclass(&qos_pairs, 5),
        planning_accuracy: gold
            .iter()
            .zip(pred)
            .filter(|(g, p)| g.needs_planning == p.needs_planning)
            .count() as f64
            / n as f64,
        complexity_macro_f1: macro_f1_multiclass(&cx_pairs, 3),
        complexity_mae: mae(&cx_pairs),
        urgency_macro_f1: macro_f1_multiclass(&urg_pairs, 3),
        urgency_mae: mae(&urg_pairs),
        cap_f1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(qos: &str, cx: i64, urg: i64, cap0: bool) -> Q12Decision {
        Q12Decision {
            qos_profile: qos.into(),
            needs_planning: false,
            complexity: cx,
            urgency: urg,
            cap__rust_refactor: cap0,
            cap__python_refactor: false,
            cap__unit_testing: false,
            cap__security_audit: false,
            cap__code_review: false,
            cap__research: false,
            cap__summarization: false,
            cap__translation: false,
        }
    }

    #[test]
    fn perfect_prediction_scores_one() {
        let g = vec![d("QI_CRITICAL", 2, 2, true), d("QI_BALANCED", 1, 0, false)];
        let r = evaluate(&g, &g.clone()).unwrap();
        assert_eq!(r.qos_accuracy, 1.0);
        assert_eq!(r.qos_macro_f1, 1.0);
        assert_eq!(r.complexity_mae, 0.0);
        assert_eq!(r.cap_f1[0].1, 1.0);
    }

    #[test]
    fn empty_or_mismatched_returns_none() {
        assert!(evaluate(&[], &[]).is_none());
        assert!(evaluate(&[d("QI_BALANCED", 1, 0, false)], &[]).is_none());
    }
}
