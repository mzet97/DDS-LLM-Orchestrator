//! Decisão do terminal de uma task a partir do que os writes de `TaskOutput`
//! realmente fizeram (P1-10 do review de 2026-12-18; T-914-09 e T-914-10 da
//! fase 914).
//!
//! DONE exige três coisas, nesta ordem: (1) o stream de inferência terminou
//! sem erro, (2) o `dds_write` do chunk final foi confirmado pelo worker do
//! pool (RUST-PROTO-005) e (3) os chunks não finais foram drenados sem falha.
//! Antes só (1) e (2) existiam: um `dds_write` que falhava num chunk do meio
//! era log do pool e a task ia DONE com buraco no stream. E um prazo de ack
//! estourado era lido como "não foi escrito" mesmo com o worker no meio do
//! write — a task ia a FAILED com o final na malha.
//!
//! A regra é uma função pura ([`decide_terminal`]) — a matriz de casos fica
//! coberta por teste unitário, sem DDS.

#[cfg(feature = "dds")]
use dds_dataspace::writer_pool::{
    AckWait, FinalAck, FinalResolution, OutputWrite, WriteOutcome as PoolOutcome, WriterPool,
};
#[cfg(feature = "dds")]
use std::time::Duration;

/// O que os writes de uma tentativa fizeram, já resolvido.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct WriteOutcome {
    /// Erro do stream de inferência ou do enqueue (chunk final ou não).
    pub stream_error: Option<String>,
    /// Resultado do ack do chunk final; `None` = nenhum final foi enfileirado.
    pub final_ack: Option<Result<(), String>>,
    /// Causa da perda de um chunk não final: falha definitiva de escrita ou
    /// dreno não concluído no prazo.
    pub chunk_error: Option<String>,
}

/// Terminal decidido para a task.
#[derive(Debug, PartialEq, Eq)]
pub enum TerminalDecision {
    Done,
    /// FAILED com a causa (vai em `Task::finish_reason`).
    Failed(String),
}

/// DONE só com stream íntegro, final confirmado e dreno limpo; qualquer perda
/// é FAILED com a causa mais específica disponível.
pub fn decide_terminal(outcome: &WriteOutcome) -> TerminalDecision {
    if let Some(e) = &outcome.stream_error {
        return TerminalDecision::Failed(e.clone());
    }
    match &outcome.final_ack {
        None => TerminalDecision::Failed("inferência terminou sem output final publicado".into()),
        Some(Err(e)) => TerminalDecision::Failed(e.clone()),
        Some(Ok(())) => match &outcome.chunk_error {
            Some(e) => TerminalDecision::Failed(e.clone()),
            None => TerminalDecision::Done,
        },
    }
}

/// Segundo prazo do write final (T-914-09): depois que o primeiro prazo
/// estoura com o worker já dentro do `dds_write`, quanto esperar pelo desfecho
/// real. Cobre as tentativas de erro transiente (1+2+4+8 ms) e o bloqueio do
/// write com histórico cheio. `AGENT_FINAL_WRITE_RESOLVE_TIMEOUT_MS` sobrepõe.
#[cfg(feature = "dds")]
fn final_write_resolve_timeout() -> Duration {
    const DEFAULT: Duration = Duration::from_secs(2);
    std::env::var("AGENT_FINAL_WRITE_RESOLVE_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|ms| *ms > 0)
        .map(Duration::from_millis)
        .unwrap_or(DEFAULT)
}

/// Espera o ack do chunk final no prazo dado e converte o resultado em
/// `Ok(())`/causa.
///
/// O prazo esgotado é contado no pool (`output_ack_timeouts`) e não decide
/// sozinho: o produtor tenta cancelar o write e, se o worker já tinha
/// iniciado, espera o desfecho real num segundo prazo. Timeout local nunca é
/// lido como ausência de escrita — quem decide é o worker.
#[cfg(feature = "dds")]
pub async fn await_final_ack(
    pool: &WriterPool,
    mut ack: FinalAck,
    timeout: Duration,
) -> Result<(), String> {
    let reply = match ack.wait(timeout).await {
        Ok(reply) => reply,
        Err(AckWait::Closed) => {
            return Err("writer pool encerrou sem confirmar o write final".into())
        }
        Err(AckWait::Timeout) => {
            pool.note_ack_timeout();
            let grace = final_write_resolve_timeout();
            return match ack.resolve(grace).await {
                FinalResolution::Written => Ok(()),
                FinalResolution::Cancelled => Err(format!(
                    "timeout ({timeout:?}) aguardando ack do write final; cancelado antes de o worker iniciar"
                )),
                FinalResolution::Failed(e) => Err(format!("write final DDS falhou: {e}")),
                FinalResolution::Closed => {
                    Err("writer pool encerrou sem confirmar o write final".into())
                }
                FinalResolution::Unresolved => {
                    pool.note_final_unresolved();
                    Err(format!(
                        "timeout ({timeout:?}) aguardando ack do write final; o worker já tinha iniciado e não respondeu em {grace:?}"
                    ))
                }
                FinalResolution::Abandoned => Err(format!(
                    "timeout ({timeout:?}) aguardando ack do write final"
                )),
            };
        }
    };
    match reply {
        Ok(PoolOutcome::Written) => Ok(()),
        Ok(PoolOutcome::Skipped) => Err("write final cancelado antes de o worker iniciar".into()),
        Err(e) => Err(format!("write final DDS falhou: {e}")),
    }
}

/// Depois do ack do final, espera os chunks não finais saírem do pool
/// (T-914-10) e devolve a causa da perda, se houver.
///
/// O estouro do prazo é uma perda: a task não pode ir a DONE sem saber que os
/// chunks anteriores saíram. Antes ele era só um aviso e a task ia a DONE com
/// chunks ainda na fila. O contador `output_drain_timeouts` registra o caso.
#[cfg(feature = "dds")]
pub async fn non_final_error(
    pool: &WriterPool,
    state: &OutputWrite,
    timeout: Duration,
) -> Option<String> {
    let drained = state.wait_drained(timeout).await;
    if let Some(e) = state.first_error() {
        return Some(format!("chunk não final perdido no dds_write: {e}"));
    }
    if let Err(pending) = drained {
        pool.note_drain_timeout();
        tracing::warn!(
            pending,
            "chunks não finais não drenados no prazo; a task vai a FAILED"
        );
        return Some(format!(
            "chunks não finais não drenados em {timeout:?} ({pending} pendentes)"
        ));
    }
    None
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

    /// O caso do P1-10: final confirmado, mas um chunk do meio se perdeu. A
    /// causa já vem pronta de `non_final_error`; a regra pura não a reescreve.
    #[test]
    fn chunk_nao_final_perdido_vira_failed_com_a_causa() {
        let d = decide_terminal(&outcome(
            None,
            Some(Ok(())),
            Some("chunk não final perdido no dds_write: write failed: x"),
        ));
        assert_eq!(
            d,
            TerminalDecision::Failed(
                "chunk não final perdido no dds_write: write failed: x".into()
            )
        );
    }

    /// T-914-10: final confirmado, mas os chunks não finais não drenaram no
    /// prazo — FAILED com essa causa, nunca DONE.
    #[test]
    fn dreno_nao_concluido_vira_failed_com_a_causa() {
        let causa = "chunks não finais não drenados em 10s (3 pendentes)";
        let d = decide_terminal(&outcome(None, Some(Ok(())), Some(causa)));
        assert_eq!(d, TerminalDecision::Failed(causa.into()));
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

/// Testes do caminho com o pool de writers, com `write_fn` injetado e sem
/// participante DDS: o prazo do ack do final e o dreno dos chunks não finais.
/// As barreiras seguram o worker dentro do `dds_write` — nada depende de
/// sleeps para o resultado, só para o prazo do produtor já ter estourado.
#[cfg(all(test, feature = "dds"))]
mod pool_tests {
    use super::*;
    use dds_contract::generated::dds_llm_orchestrator::TaskOutput;
    use dds_dataspace::api::DataSpaceError;
    use dds_dataspace::writer_pool::{OutputWriteState, WriteRequest, WriterPool};
    use std::sync::{Arc, Barrier};

    fn output(seq: u32, is_final: bool) -> TaskOutput {
        TaskOutput {
            task_id: "t04".into(),
            seq_num: seq,
            content: format!("c{seq}"),
            is_final,
            finish_reason: i32::from(is_final),
            agent_id: "agent-test".into(),
            token_count: seq,
            emitted_at_ns: 123,
        }
    }

    /// Segura o worker dentro do `write_fn` até o teste liberar.
    struct Hold {
        entrou: Arc<Barrier>,
        libera: Arc<Barrier>,
    }

    impl Hold {
        fn new() -> Self {
            Self {
                entrou: Arc::new(Barrier::new(2)),
                libera: Arc::new(Barrier::new(2)),
            }
        }

        /// O worker chegou ao `write_fn` e está preso.
        async fn wait_entered(&self) {
            let b = Arc::clone(&self.entrou);
            tokio::task::spawn_blocking(move || b.wait())
                .await
                .expect("worker entrou no write");
        }

        /// O `write_fn` conclui (o worker já está esperando).
        fn release(&self) {
            self.libera.wait();
        }
    }

    /// O worker já entrou no `dds_write` do final quando o prazo do produtor
    /// estoura, e o write confirma depois. O timeout local não pode ser lido
    /// como "não foi escrito": o terminal é o que o write realmente fez.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn prazo_esgotado_com_escrita_em_andamento_nao_vira_falha() {
        let hold = Hold::new();
        let write_fn = {
            let (entrou, libera) = (Arc::clone(&hold.entrou), Arc::clone(&hold.libera));
            Arc::new(move |_req: &WriteRequest| {
                entrou.wait();
                libera.wait();
                Ok(())
            })
        };
        let pool = Arc::new(WriterPool::new(1, 8, write_fn).expect("spawn do pool"));
        let state = OutputWriteState::new();
        let rx = pool
            .submit_final_with_ack(&state, output(0, true))
            .expect("enqueue");

        let p = Arc::clone(&pool);
        let wait =
            tokio::spawn(async move { await_final_ack(&p, rx, Duration::from_millis(50)).await });
        hold.wait_entered().await;
        // O prazo de 50 ms já estourou com o worker parado dentro do write.
        tokio::time::sleep(Duration::from_millis(200)).await;
        hold.release();
        let result = wait.await.expect("task do produtor");
        assert!(
            result.is_ok(),
            "o write final confirmou depois do prazo: o terminal não pode ser FAILED ({result:?})"
        );
        let stats = pool.stats();
        assert_eq!(
            (
                stats.output_ack_timeouts,
                stats.output_final_unresolved,
                stats.output_ghost_final
            ),
            (1, 0, 0)
        );
        let pool = match Arc::try_unwrap(pool) {
            Ok(p) => p,
            Err(_) => panic!("a task do produtor ainda segura o pool"),
        };
        pool.drain_and_shutdown();
    }

    /// O worker ainda não chegou ao final quando o prazo estoura: o produtor
    /// cancela, nada é escrito e o terminal é FAILED com essa causa.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn prazo_esgotado_antes_de_iniciar_cancela_e_nao_escreve() {
        let hold = Hold::new();
        let write_fn = {
            let (entrou, libera) = (Arc::clone(&hold.entrou), Arc::clone(&hold.libera));
            Arc::new(move |req: &WriteRequest| {
                if let WriteRequest::Output(..) = req {
                    entrou.wait();
                    libera.wait();
                }
                Ok(())
            })
        };
        let pool = Arc::new(WriterPool::new(1, 8, write_fn).expect("spawn do pool"));
        let state = OutputWriteState::new();
        pool.submit_output(&state, output(0, false))
            .expect("enqueue");
        hold.wait_entered().await;
        let rx = pool
            .submit_final_with_ack(&state, output(1, true))
            .expect("enqueue");

        let p = Arc::clone(&pool);
        let wait =
            tokio::spawn(async move { await_final_ack(&p, rx, Duration::from_millis(50)).await });
        let err = wait
            .await
            .expect("task do produtor")
            .expect_err("cancelado antes de iniciar é FAILED");
        assert!(err.contains("cancelado antes de o worker iniciar"), "{err}");

        hold.release();
        state
            .wait_drained(Duration::from_secs(5))
            .await
            .expect("fila drenada");
        let stats = pool.stats();
        assert_eq!(
            (
                stats.output_ack_timeouts,
                stats.output_ghost_final,
                stats.output_final_unresolved,
                stats.completed
            ),
            (1, 1, 0, 1),
            "só o chunk não final foi escrito: {stats:?}"
        );
        let pool = match Arc::try_unwrap(pool) {
            Ok(p) => p,
            Err(_) => panic!("a task do produtor ainda segura o pool"),
        };
        pool.drain_and_shutdown();
    }

    /// O worker já tinha iniciado e o write falha de verdade: a causa é o erro
    /// real do `dds_write`, não o timeout.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn prazo_esgotado_com_falha_real_devolve_a_causa_real() {
        let hold = Hold::new();
        let write_fn = {
            let (entrou, libera) = (Arc::clone(&hold.entrou), Arc::clone(&hold.libera));
            Arc::new(move |_req: &WriteRequest| {
                entrou.wait();
                libera.wait();
                Err(DataSpaceError::WriteFailed("histórico sem espaço".into()))
            })
        };
        let pool = Arc::new(WriterPool::new(1, 8, write_fn).expect("spawn do pool"));
        let state = OutputWriteState::new();
        let rx = pool
            .submit_final_with_ack(&state, output(0, true))
            .expect("enqueue");

        let p = Arc::clone(&pool);
        let wait =
            tokio::spawn(async move { await_final_ack(&p, rx, Duration::from_millis(50)).await });
        hold.wait_entered().await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        hold.release();
        let err = wait
            .await
            .expect("task do produtor")
            .expect_err("write final falhou");
        assert!(err.contains("histórico sem espaço"), "{err}");
        assert!(!err.contains("timeout"), "a causa é o erro real: {err}");
        let stats = pool.stats();
        assert_eq!(
            (stats.output_ack_timeouts, stats.output_final_unresolved),
            (1, 0)
        );
        let pool = match Arc::try_unwrap(pool) {
            Ok(p) => p,
            Err(_) => panic!("a task do produtor ainda segura o pool"),
        };
        pool.drain_and_shutdown();
    }

    /// O worker já tinha iniciado e não responde no segundo prazo: FAILED com
    /// causa explícita e contador. O final ainda pode sair depois (fantasma
    /// contabilizado), mas o terminal não afirma DONE.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn segundo_prazo_esgotado_conta_unresolved() {
        let hold = Hold::new();
        let write_fn = {
            let (entrou, libera) = (Arc::clone(&hold.entrou), Arc::clone(&hold.libera));
            Arc::new(move |_req: &WriteRequest| {
                entrou.wait();
                libera.wait();
                Ok(())
            })
        };
        let pool = Arc::new(WriterPool::new(1, 8, write_fn).expect("spawn do pool"));
        let state = OutputWriteState::new();
        let rx = pool
            .submit_final_with_ack(&state, output(0, true))
            .expect("enqueue");

        let p = Arc::clone(&pool);
        let wait =
            tokio::spawn(async move { await_final_ack(&p, rx, Duration::from_millis(20)).await });
        hold.wait_entered().await;
        let err = wait
            .await
            .expect("task do produtor")
            .expect_err("sem resposta no segundo prazo é FAILED");
        assert!(err.contains("não respondeu"), "{err}");
        let stats = pool.stats();
        assert_eq!(
            (
                stats.output_ack_timeouts,
                stats.output_final_unresolved,
                stats.output_ghost_final
            ),
            (1, 1, 0)
        );
        hold.release();
        let pool = match Arc::try_unwrap(pool) {
            Ok(p) => p,
            Err(_) => panic!("a task do produtor ainda segura o pool"),
        };
        pool.drain_and_shutdown();
    }

    /// O final já foi escrito por outro worker e um chunk não final continua
    /// preso no `dds_write`: sem dreno não há `DONE`, e o estouro do prazo do
    /// dreno é uma causa de FAILED, não um aviso.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dreno_estourado_vira_causa_de_falha() {
        let hold = Hold::new();
        let write_fn = {
            let (entrou, libera) = (Arc::clone(&hold.entrou), Arc::clone(&hold.libera));
            Arc::new(move |req: &WriteRequest| {
                if let WriteRequest::Output(..) = req {
                    entrou.wait();
                    libera.wait();
                }
                Ok(())
            })
        };
        let pool = WriterPool::new(2, 8, write_fn).expect("spawn do pool");
        let state = OutputWriteState::new();
        pool.submit_output(&state, output(0, false))
            .expect("enqueue");
        let rx = pool
            .submit_final_with_ack(&state, output(1, true))
            .expect("enqueue");
        hold.wait_entered().await;
        await_final_ack(&pool, rx, Duration::from_secs(5))
            .await
            .expect("o final foi escrito pelo outro worker");
        let cause = non_final_error(&pool, &state, Duration::from_millis(100)).await;
        assert!(
            cause.as_deref().is_some_and(|c| c.contains("não drenados")),
            "dreno estourado tem que virar causa de FAILED; veio {cause:?}"
        );
        assert_eq!(pool.stats().output_drain_timeouts, 1);
        hold.release();
        pool.drain_and_shutdown();
    }
}
