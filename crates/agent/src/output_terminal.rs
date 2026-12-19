//! Decisão do terminal de uma task a partir do que os writes de `TaskOutput`
//! realmente fizeram (P1-10 do review de 2026-12-18).
//!
//! DONE exige três coisas, nesta ordem: (1) o stream de inferência terminou
//! sem erro, (2) o `dds_write` do chunk final foi confirmado pelo worker do
//! pool (RUST-PROTO-005) e (3) nenhum chunk não final se perdeu. Antes só (1)
//! e (2) existiam: um `dds_write` que falhava num chunk do meio era log do
//! pool e a task ia DONE com buraco no stream.
//!
//! A regra é uma função pura ([`decide_terminal`]) — a matriz de casos fica
//! coberta por teste unitário, sem DDS.

#[cfg(feature = "dds")]
use dds_dataspace::api::DataSpaceError;
#[cfg(feature = "dds")]
use dds_dataspace::writer_pool::{OutputWrite, WriterPool};
#[cfg(feature = "dds")]
use std::time::Duration;
#[cfg(feature = "dds")]
use tokio::sync::oneshot;

/// O que os writes de uma tentativa fizeram, já resolvido.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct WriteOutcome {
    /// Erro do stream de inferência ou do enqueue (chunk final ou não).
    pub stream_error: Option<String>,
    /// Resultado do ack do chunk final; `None` = nenhum final foi enfileirado.
    pub final_ack: Option<Result<(), String>>,
    /// Falha definitiva de um chunk não final, vista no estado da task.
    pub chunk_error: Option<String>,
}

/// Terminal decidido para a task.
#[derive(Debug, PartialEq, Eq)]
pub enum TerminalDecision {
    Done,
    /// FAILED com a causa (vai em `Task::finish_reason`).
    Failed(String),
}

/// DONE só com stream íntegro e final confirmado; qualquer perda é FAILED com
/// a causa mais específica disponível.
pub fn decide_terminal(outcome: &WriteOutcome) -> TerminalDecision {
    if let Some(e) = &outcome.stream_error {
        return TerminalDecision::Failed(e.clone());
    }
    match &outcome.final_ack {
        None => TerminalDecision::Failed("inferência terminou sem output final publicado".into()),
        Some(Err(e)) => TerminalDecision::Failed(e.clone()),
        Some(Ok(())) => match &outcome.chunk_error {
            Some(e) => {
                TerminalDecision::Failed(format!("chunk não final perdido no dds_write: {e}"))
            }
            None => TerminalDecision::Done,
        },
    }
}

/// Espera o ack do chunk final no prazo dado e converte o resultado em
/// `Ok(())`/causa. O prazo esgotado é contado no pool
/// (`output_ack_timeouts`) — é o caso em que o worker ainda pode estar para
/// escrever o final, e por isso ele o pula ([`OutputWrite`] segue válido).
#[cfg(feature = "dds")]
pub async fn await_final_ack(
    pool: &WriterPool,
    ack: oneshot::Receiver<Result<(), DataSpaceError>>,
    timeout: Duration,
) -> Result<(), String> {
    match tokio::time::timeout(timeout, ack).await {
        Ok(Ok(Ok(()))) => Ok(()),
        Ok(Ok(Err(e))) => Err(format!("write final DDS falhou: {e}")),
        Ok(Err(_closed)) => Err("writer pool encerrou sem confirmar o write final".into()),
        Err(_elapsed) => {
            pool.note_ack_timeout();
            Err(format!(
                "timeout ({timeout:?}) aguardando ack do write final"
            ))
        }
    }
}

/// Depois do ack do final, espera os chunks não finais saírem do pool e
/// devolve a primeira falha definitiva, se houver.
///
/// Prazo esgotado SEM erro registrado não é perda: são chunks ainda na fila
/// sob backpressure pesado (serão escritos depois do final). Nesse caso a
/// task não pode ser FAILED por algo que não aconteceu — só fica o log.
#[cfg(feature = "dds")]
pub async fn non_final_error(state: &OutputWrite, timeout: Duration) -> Option<String> {
    if let Err(pending) = state.wait_drained(timeout).await {
        tracing::warn!(
            pending,
            "chunks não finais ainda no pool ao decidir o terminal; serão escritos depois do final"
        );
    }
    state.first_error().map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(
        stream_error: Option<&str>,
        final_ack: Option<Result<(), &str>>,
        chunk_error: Option<&str>,
    ) -> WriteOutcome {
        WriteOutcome {
            stream_error: stream_error.map(str::to_string),
            final_ack: final_ack.map(|r| r.map_err(str::to_string)),
            chunk_error: chunk_error.map(str::to_string),
        }
    }

    #[test]
    fn done_exige_stream_limpo_final_confirmado_e_sem_perda() {
        assert_eq!(
            decide_terminal(&outcome(None, Some(Ok(())), None)),
            TerminalDecision::Done
        );
    }

    /// O caso do P1-10: final confirmado, mas um chunk do meio se perdeu.
    #[test]
    fn chunk_nao_final_perdido_vira_failed_com_a_causa() {
        let d = decide_terminal(&outcome(None, Some(Ok(())), Some("write failed: x")));
        assert_eq!(
            d,
            TerminalDecision::Failed(
                "chunk não final perdido no dds_write: write failed: x".into()
            )
        );
    }

    #[test]
    fn erro_do_stream_prevalece_sobre_o_resto() {
        let d = decide_terminal(&outcome(Some("engine caiu"), Some(Ok(())), Some("x")));
        assert_eq!(d, TerminalDecision::Failed("engine caiu".into()));
    }

    #[test]
    fn final_nao_confirmado_vira_failed() {
        let sem_final = decide_terminal(&outcome(None, None, None));
        assert_eq!(
            sem_final,
            TerminalDecision::Failed("inferência terminou sem output final publicado".into())
        );
        let ack_erro = decide_terminal(&outcome(None, Some(Err("timeout ack")), None));
        assert_eq!(ack_erro, TerminalDecision::Failed("timeout ack".into()));
    }

    /// O ack do final manda antes do erro do chunk do meio: a causa do final
    /// é a mais específica quando os dois falharam.
    #[test]
    fn falha_do_final_tem_precedencia_sobre_a_do_chunk_do_meio() {
        let d = decide_terminal(&outcome(None, Some(Err("write final falhou")), Some("x")));
        assert_eq!(d, TerminalDecision::Failed("write final falhou".into()));
    }
}
