//! Transporte MCP em memória, para teste do cliente sem rede e sem
//! processo externo.
//!
//! A `FakeTransport` devolve respostas **roteirizadas** (fila de linhas JSON)
//! e registra o que o cliente enviou. Cobre o handshake (`initialize` +
//! `notifications/initialized`), `tools/list` e `tools/call`, incluindo o
//! caso "servidor não responde" (`FakeTransport::hanging`) e o caso "servidor
//! encerrou" (fila vazia → EOF).
//!
//! O estado é compartilhado (`Arc`): o teste clona o transporte antes de
//! movê-lo para o cliente e assim inspeciona o que foi enviado.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::error::McpError;
use super::transport::{McpTransport, TransportRecvFuture, TransportSendFuture};

#[derive(Debug, Default)]
struct FakeState {
    inbox: VecDeque<String>,
    sent: Vec<String>,
    /// Nunca responde (nem no handshake).
    hang: bool,
    /// Responde o que está na fila e depois trava (sem EOF).
    hang_after: bool,
    /// Número de escritas aceitas antes de o stdin "encher" (as seguintes
    /// travam para sempre, como um pipe que o servidor parou de ler).
    writes_before_hang: Option<usize>,
}

/// Transporte falso: respostas roteirizadas em memória.
#[derive(Debug, Clone)]
pub struct FakeTransport {
    state: Arc<Mutex<FakeState>>,
}

impl FakeTransport {
    /// Transporte que devolve as respostas na ordem em que forem pedidas.
    pub fn new(responses: Vec<String>) -> Self {
        Self {
            state: Arc::new(Mutex::new(FakeState {
                inbox: responses.into(),
                sent: Vec::new(),
                hang: false,
                hang_after: false,
                writes_before_hang: None,
            })),
        }
    }

    /// Transporte que **nunca** responde (a chamada estoura o timeout).
    pub fn hanging() -> Self {
        Self::with_state(FakeState {
            inbox: VecDeque::new(),
            sent: Vec::new(),
            hang: true,
            hang_after: false,
            writes_before_hang: None,
        })
    }

    /// Transporte que devolve as respostas da fila e **depois trava** (sem
    /// EOF): usado para testar o timeout de uma chamada específica.
    pub fn hanging_after(responses: Vec<String>) -> Self {
        Self::with_state(FakeState {
            inbox: responses.into(),
            sent: Vec::new(),
            hang: false,
            hang_after: true,
            writes_before_hang: None,
        })
    }

    /// Transporte cujo stdin **encheu**: `send_line` trava para sempre ja na
    /// primeira escrita (servidor que parou de ler o pipe).
    pub fn write_hanging() -> Self {
        Self::write_hanging_after(0, Vec::new())
    }

    /// Transporte que aceita `writes` escritas e depois trava na seguinte
    /// (o pipe enche depois do handshake, por exemplo).
    pub fn write_hanging_after(writes: usize, responses: Vec<String>) -> Self {
        Self::with_state(FakeState {
            inbox: responses.into(),
            sent: Vec::new(),
            hang: false,
            hang_after: false,
            writes_before_hang: Some(writes),
        })
    }

    fn with_state(state: FakeState) -> Self {
        Self {
            state: Arc::new(Mutex::new(state)),
        }
    }

    /// Respostas que o cliente ainda não consumiu.
    pub fn pending(&self) -> Vec<String> {
        self.lock().inbox.iter().cloned().collect()
    }

    /// Todas as linhas enviadas pelo cliente, na ordem.
    pub fn sent(&self) -> Vec<String> {
        self.lock().sent.clone()
    }

    /// Linhas enviadas pelo cliente, decodificadas em JSON.
    pub fn sent_json(&self) -> Vec<Value> {
        self.sent()
            .iter()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// Último envelope enviado pelo cliente (decodificado).
    pub fn last_sent_json(&self) -> Option<Value> {
        self.sent_json().into_iter().next_back()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl McpTransport for FakeTransport {
    fn send_line<'a>(&'a mut self, line: &'a str) -> TransportSendFuture<'a> {
        let full = {
            let mut state = self.lock();
            match state.writes_before_hang {
                Some(limit) if state.sent.len() >= limit => true,
                _ => {
                    state.sent.push(line.to_string());
                    false
                }
            }
        };
        if full {
            // Pipe cheio: a escrita nunca conclui.
            return Box::pin(async move { std::future::pending::<Result<(), McpError>>().await });
        }
        Box::pin(async move { Ok(()) })
    }

    fn recv_line<'a>(&'a mut self) -> TransportRecvFuture<'a> {
        let (next, hang) = {
            let mut state = self.lock();
            if state.inbox.is_empty() {
                (None, state.hang || state.hang_after)
            } else {
                (state.inbox.pop_front(), false)
            }
        };
        if hang {
            // Nunca resolve: o timeout do cliente é que encerra a chamada.
            return Box::pin(
                async move { std::future::pending::<Result<String, McpError>>().await },
            );
        }
        Box::pin(async move { next.ok_or(McpError::Eof) })
    }
}
