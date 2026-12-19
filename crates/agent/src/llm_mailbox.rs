//! Caixa de entrega dos demuxers LLM (`engine_dds`, `engine_dds_cloud`).
//!
//! P1-2 (review de 2026-12-18): era um `mpsc::unbounded_channel()` por
//! request. O demuxer drena o histórico GLOBAL e keyless do tópico de
//! resultado (KeepLast 256) em laço e o `send` nunca bloqueava — o limite do
//! DDS era anulado: com o consumidor atrás (backpressure do `WriterPool`), o
//! backlog saía do RHC, que é limitado, para RAM sem limite.
//!
//! Agora a caixa é **bounded** e o demuxer entrega com `try_send`: ele nunca
//! bloqueia (um request lento não causa perda nos outros, que compartilham o
//! mesmo RHC) e o backlog de cada request tem teto. Caixa cheia ⇒ o request é
//! destacado do demuxer e o consumidor recebe um erro explícito, em vez do fim
//! silencioso de antes.
//!
//! Módulo SEM dependência de DDS de propósito: a política é testável sem
//! `--features dds` (ver `tests` abaixo).

use crate::engine::EngineError;
use dashmap::DashMap;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;

/// Teto de chunks retidos por request. Cobre a resposta inteira de um stream
/// de 4096 tokens (um chunk por token); acima disso o consumidor não está
/// acompanhando de forma alguma.
pub const LLM_DEMUX_BACKLOG: usize = 4096;

const TAKE_BACKOFF_INITIAL: Duration = Duration::from_millis(10);
const TAKE_BACKOFF_MAX: Duration = Duration::from_millis(500);

/// Cria a caixa de um request (par sender/receiver bounded).
pub(crate) fn channel<T>() -> (mpsc::Sender<T>, mpsc::Receiver<T>) {
    mpsc::channel(LLM_DEMUX_BACKLOG)
}

/// Item que carrega a chave da própria caixa de entrega (o `request_id`).
pub(crate) trait Keyed {
    fn key(&self) -> &str;
}

/// Entrega `item` na caixa do request dono dele. `false` = não entregue (caixa
/// cheia ou consumidor já foi embora) — e, nesses casos, o request é
/// destacado do mapa para o demuxer parar de tentar: o canal fecha e o
/// consumidor vê [`closed_error`].
pub(crate) fn deliver<K: Keyed>(pending: &DashMap<String, mpsc::Sender<K>>, item: K) -> bool {
    // O guard do `get` segura o shard do DashMap: precisa cair antes de
    // mover o item e antes de qualquer `remove` — por isso o `Sender` é
    // clonado (barato: é um `Arc` + semáforo) e o guard morre neste `let`.
    // A chave é emprestada do item aqui e o empréstimo acaba junto.
    let Some(tx) = pending.get(item.key()).map(|e| e.value().clone()) else {
        return false;
    };
    match tx.try_send(item) {
        Ok(()) => true,
        Err(TrySendError::Full(item) | TrySendError::Closed(item)) => {
            // O guard do `get` já caiu: seguro remover.
            pending.remove(item.key());
            false
        }
    }
}

/// Um `Result` de stream é entregue na caixa do resultado (o erro do barramento
/// não carrega a chave — vai pelo [`deliver_error`]).
#[cfg(feature = "dds")]
impl<R: Keyed, E> Keyed for Result<R, E> {
    fn key(&self) -> &str {
        match self {
            Ok(r) => r.key(),
            Err(_) => "",
        }
    }
}

#[cfg(feature = "dds")]
impl Keyed for dds_contract::generated::orchestrator::LLMInferenceResult {
    fn key(&self) -> &str {
        &self.request_id
    }
}

#[cfg(feature = "dds")]
impl Keyed for dds_contract::cloud_inference::dds_llm_cloud_v2::CloudInferenceResult {
    fn key(&self) -> &str {
        &self.request_id
    }
}

/// Entrega um erro na caixa do request indicado por `req_id` — no demuxer de
/// erros a chave não vem do item, e sim da amostra de erro lida do barramento.
pub(crate) fn deliver_error<T, E>(
    pending: &DashMap<String, mpsc::Sender<Result<T, E>>>,
    req_id: &str,
    err: E,
) -> bool {
    // Mesma regra do `get`: o guard cai antes do `remove`.
    let Some(tx) = pending.get(req_id).map(|e| e.value().clone()) else {
        return false;
    };
    match tx.try_send(Err(err)) {
        Ok(()) => true,
        Err(TrySendError::Full(_) | TrySendError::Closed(_)) => {
            pending.remove(req_id);
            false
        }
    }
}

/// Erro explícito para o consumidor quando o canal fecha sem chunk final —
/// antes o `None` do receiver encerrava o stream em silêncio.
pub(crate) fn closed_error() -> EngineError {
    EngineError::InferenceFailed(format!(
        "backlog interno do demuxer LLM cheio ({LLM_DEMUX_BACKLOG} chunks): o consumidor não acompanhou o stream"
    ))
}

/// Backoff do retry de `take_async` nos demuxers: 10 ms dobrando até 500 ms.
/// Antes era `warn!` + 10 ms fixos para sempre — ~100 Hz de log e CPU em
/// falha persistente (P2 do review de 2026-12-18).
pub(crate) struct TakeBackoff(Duration);

impl TakeBackoff {
    pub(crate) const fn new() -> Self {
        Self(TAKE_BACKOFF_INITIAL)
    }

    pub(crate) fn reset(&mut self) {
        self.0 = TAKE_BACKOFF_INITIAL;
    }

    /// `true` quando o próximo `wait` é o primeiro da série — o chamador
    /// registra o `warn!` só aí (e `debug!` nos demais).
    pub(crate) fn is_initial(&self) -> bool {
        self.0 == TAKE_BACKOFF_INITIAL
    }

    /// Dorme o backoff corrente e dobra a próxima espera (até o teto).
    pub(crate) async fn wait(&mut self) {
        tokio::time::sleep(self.next()).await;
    }

    /// Devolve a espera corrente e dobra a próxima (até o teto) — puro, para
    /// o teste não depender de relógio.
    fn next(&mut self) -> Duration {
        let cur = self.0;
        self.0 = (cur * 2).min(TAKE_BACKOFF_MAX);
        cur
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::error::TryRecvError;

    /// Chunk de teste: carrega a chave e o payload.
    struct Chunk(&'static str, u32);

    impl Keyed for Chunk {
        fn key(&self) -> &str {
            self.0
        }
    }

    /// P1-2: a caixa tem teto; estourado, o request é destacado e o canal
    /// fecha — o consumidor converte isso em erro explícito, não num fim
    /// silencioso.
    #[tokio::test]
    async fn caixa_cheia_destaca_o_request_e_fecha_o_canal() {
        let pending: DashMap<String, mpsc::Sender<Chunk>> = DashMap::new();
        let (tx, mut rx) = channel();
        pending.insert("r1".to_string(), tx);

        for i in 0..LLM_DEMUX_BACKLOG {
            assert!(
                deliver(&pending, Chunk("r1", i as u32)),
                "chunk {i} deveria caber"
            );
        }
        assert!(
            !deliver(&pending, Chunk("r1", 0)),
            "acima do teto a entrega falha"
        );
        assert!(!pending.contains_key("r1"), "request destacado do demuxer");

        let mut received = 0usize;
        while rx.try_recv().is_ok() {
            received += 1;
        }
        assert_eq!(received, LLM_DEMUX_BACKLOG, "nada do que coube se perde");
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Disconnected)));
        assert!(matches!(
            closed_error(),
            EngineError::InferenceFailed(msg) if msg.contains("4096")
        ));
    }

    /// Request sem caixa (consumidor cancelou e o guard já removeu): o
    /// demuxer descarta sem tocar no mapa.
    #[tokio::test]
    async fn request_sem_caixa_descarta_sem_erro() {
        let pending: DashMap<String, mpsc::Sender<Chunk>> = DashMap::new();
        assert!(!deliver(&pending, Chunk("fantasma", 1)));
        assert!(pending.is_empty());
    }

    /// Consumidor que já abandonou o receiver: a entrega fecha e o resto do
    /// mapa não é afetado.
    #[tokio::test]
    async fn receiver_abandonado_nao_contamina_outros_requests() {
        let pending: DashMap<String, mpsc::Sender<Chunk>> = DashMap::new();
        let (tx_dead, rx_dead) = channel();
        drop(rx_dead);
        pending.insert("dead".to_string(), tx_dead);
        let (tx_alive, mut rx_alive) = channel();
        pending.insert("alive".to_string(), tx_alive);

        assert!(!deliver(&pending, Chunk("dead", 1)));
        assert!(!pending.contains_key("dead"));
        assert!(deliver(&pending, Chunk("alive", 2)));
        assert!(matches!(rx_alive.try_recv(), Ok(Chunk("alive", 2))));
    }

    /// Demuxer de erros: a chave vem da amostra de erro, não do item.
    #[tokio::test]
    async fn erro_e_entregue_na_caixa_do_request_da_amostra() {
        let pending: DashMap<String, mpsc::Sender<Result<u32, EngineError>>> = DashMap::new();
        let (tx, mut rx) = channel();
        pending.insert("r-err".to_string(), tx);

        assert!(deliver_error(&pending, "r-err", EngineError::Timeout(7)));
        assert!(deliver_error(&pending, "r-err", EngineError::Timeout(8)));
        assert!(
            pending.contains_key("r-err"),
            "entregue: caixa segue no mapa"
        );
        assert!(!deliver_error(
            &pending,
            "fantasma",
            EngineError::Timeout(9)
        ));
        assert!(matches!(rx.try_recv(), Ok(Err(EngineError::Timeout(7)))));
        assert!(matches!(rx.try_recv(), Ok(Err(EngineError::Timeout(8)))));
    }

    /// Caixa de erros cheia ou fechada também destaca o request.
    #[tokio::test]
    async fn erro_sem_caixa_destaca_o_request() {
        let pending: DashMap<String, mpsc::Sender<Result<u32, EngineError>>> = DashMap::new();
        let (tx, rx) = channel();
        pending.insert("r1".to_string(), tx);
        drop(rx);
        assert!(!deliver_error(&pending, "r1", EngineError::Timeout(1)));
        assert!(!pending.contains_key("r1"));
    }

    #[tokio::test]
    async fn backoff_dobra_ate_o_teto_e_reseta() {
        let mut b = TakeBackoff::new();
        assert!(b.is_initial());
        // Exercita o caminho real do demuxer (dorme os 10 ms iniciais).
        b.wait().await;
        let waits: Vec<Duration> = (0..7).map(|_| b.next()).collect();
        assert_eq!(
            waits,
            vec![
                Duration::from_millis(20),
                Duration::from_millis(40),
                Duration::from_millis(80),
                Duration::from_millis(160),
                Duration::from_millis(320),
                Duration::from_millis(500),
                Duration::from_millis(500),
            ]
        );
        assert!(!b.is_initial());
        b.reset();
        assert!(b.is_initial());
    }
}
