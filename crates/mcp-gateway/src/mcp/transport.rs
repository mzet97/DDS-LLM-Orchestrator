//! Transporte do cliente MCP: trait `McpTransport` + implementação stdio.
//!
//! O protocolo MCP sobre stdio é JSON-RPC 2.0 **delimitado por linha**: um
//! objeto JSON por linha (`\\n`), sem framing `Content-Length` (esse é o
//! framing do LSP). O transporte abstrai só o que o cliente precisa:
//!
//! - `send_line`: escreve UMA linha JSON (o `\\n` é acrescentado aqui);
//! - `recv_line`: lê UMA linha JSON (sem o `\\n`).
//!
//! Isso permite testar o cliente inteiro sem processo externo: os testes usam
//! `testing::FakeTransport` (em memória) e um servidor MCP real de exemplo
//! (`src/bin/mock-mcp-server.rs`) cobre o caminho stdio de verdade.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use super::client::DEFAULT_MCP_CALL_TIMEOUT;
use super::error::McpError;

/// Futuro de escrita de uma linha.
pub type TransportSendFuture<'a> = Pin<Box<dyn Future<Output = Result<(), McpError>> + Send + 'a>>;

/// Futuro de leitura de uma linha.
pub type TransportRecvFuture<'a> =
    Pin<Box<dyn Future<Output = Result<String, McpError>> + Send + 'a>>;

/// Transporte linha-a-linha usado pelo cliente MCP.
///
/// Object-safe (sem `async_trait`): cada método devolve o futuro pinado
/// explicitamente — mesma ergonomia de `crate::handler::ToolHandler`.
pub trait McpTransport: Send {
    /// Envia UMA linha JSON (sem `\\n`; o transporte acrescenta o separador).
    fn send_line<'a>(&'a mut self, line: &'a str) -> TransportSendFuture<'a>;

    /// Recebe UMA linha JSON (sem `\\n`).
    fn recv_line<'a>(&'a mut self) -> TransportRecvFuture<'a>;

    /// Encerra o transporte (fecha o stdin e mata o processo filho).
    fn shutdown<'a>(&'a mut self) -> TransportSendFuture<'a> {
        Box::pin(async move { Ok(()) })
    }
}

/// Configuração do servidor MCP acessado por stdio.
///
/// A URL/credencial do backend (ex.: `DATABASE_URL`) NÃO aparece aqui: o
/// processo filho herda o ambiente do gateway, e o segredo fica na
/// variável de ambiente — nunca em flag de linha de comando (que vaza em
/// `ps`/log).
#[derive(Debug, Clone)]
pub struct McpServerConfig {
    /// Programa a executar (ex.: `npx`, `uvx`, `python`, um binário).
    pub program: String,
    /// Argumentos fixos do programa.
    pub args: Vec<String>,
    /// Timeout por chamada `tools/call`.
    pub call_timeout: Duration,
}

impl McpServerConfig {
    /// Configuração mínima: programa + timeout padrão (60 s).
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            call_timeout: DEFAULT_MCP_CALL_TIMEOUT,
        }
    }

    /// Acrescenta um argumento do programa.
    #[must_use]
    pub fn with_arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    /// Acrescenta vários argumentos do programa.
    #[must_use]
    pub fn with_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Define o timeout por chamada.
    #[must_use]
    pub fn with_call_timeout(mut self, timeout: Duration) -> Self {
        self.call_timeout = timeout;
        self
    }
}

/// Transporte stdio: fala com um processo filho (o servidor MCP).
///
/// O processo herda o ambiente do gateway (a credencial do backend vem de
/// variável de ambiente). O stderr do filho é herdado (vai para o stderr do
/// gateway): não é log estruturado do gateway e não passa por nenhum filtro
/// de conteúdo.
pub struct StdioTransport {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

impl StdioTransport {
    /// Inicia o servidor MCP e conecta os pipes.
    pub async fn spawn(program: &str, args: &[String]) -> Result<Self, McpError> {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true);
        let mut child = command
            .spawn()
            .map_err(|error| McpError::Spawn(error.to_string()))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| McpError::Spawn("stdin do processo MCP indisponivel".to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| McpError::Spawn("stdout do processo MCP indisponivel".to_string()))?;
        Ok(Self {
            child,
            stdin: Some(stdin),
            stdout: BufReader::new(stdout),
        })
    }

    /// Divide o transporte stdio em metades independentes de escrita e leitura
    /// (+ handle do processo filho), permitindo multiplexação JSON-RPC 2.0
    /// concorrente sem segurar um mutex global durante toda a espera da resposta.
    pub fn into_split(self) -> Result<(StdioWriter, StdioReader, Child), McpError> {
        let stdin = self.stdin.ok_or(McpError::Eof)?;
        Ok((
            StdioWriter { stdin },
            StdioReader {
                stdout: self.stdout,
            },
            self.child,
        ))
    }
}

/// Metade de escrita (`stdin`) de um [`StdioTransport`] dividido.
pub struct StdioWriter {
    stdin: ChildStdin,
}

impl StdioWriter {
    /// Escreve UMA linha JSON delimitada por `\n` e faz flush.
    ///
    /// A linha vai inteira (corpo + `\n`) numa única escrita: se a future for
    /// cancelada no meio, o pipe ficaria com JSON truncado e o próximo
    /// `send_line` concatenaria nele.
    pub async fn send_line(&mut self, line: &str) -> Result<(), McpError> {
        let mut frame = Vec::with_capacity(line.len() + 1);
        frame.extend_from_slice(line.as_bytes());
        frame.push(b'\n');
        self.stdin.write_all(&frame).await?;
        self.stdin.flush().await?;
        Ok(())
    }
}

/// Metade de leitura (`stdout`) de um [`StdioTransport`] dividido.
pub struct StdioReader {
    stdout: BufReader<ChildStdout>,
}

impl StdioReader {
    /// Lê a próxima linha JSON não vazia (cancel-safe via `read_until`).
    pub async fn recv_line(&mut self) -> Result<String, McpError> {
        loop {
            let mut buffer = Vec::new();
            let read = self.stdout.read_until(b'\n', &mut buffer).await?;
            if read == 0 {
                return Err(McpError::Eof);
            }
            while buffer.last() == Some(&b'\n') || buffer.last() == Some(&b'\r') {
                buffer.pop();
            }
            if buffer.is_empty() {
                continue;
            }
            return String::from_utf8(buffer)
                .map_err(|error| McpError::Protocol(error.to_string()));
        }
    }
}

impl McpTransport for StdioTransport {
    fn send_line<'a>(&'a mut self, line: &'a str) -> TransportSendFuture<'a> {
        Box::pin(async move {
            let stdin = self.stdin.as_mut().ok_or(McpError::Eof)?;
            stdin.write_all(line.as_bytes()).await?;
            stdin.write_all(b"\n").await?;
            stdin.flush().await?;
            Ok(())
        })
    }

    fn recv_line<'a>(&'a mut self) -> TransportRecvFuture<'a> {
        Box::pin(async move {
            loop {
                let mut buffer = Vec::new();
                // read_until (e nao read_line) porque e cancel-safe: um timeout
                // no meio da leitura nao perde bytes do stream.
                let read = self.stdout.read_until(b'\n', &mut buffer).await?;
                if read == 0 {
                    return Err(McpError::Eof);
                }
                while buffer.last() == Some(&b'\n') || buffer.last() == Some(&b'\r') {
                    buffer.pop();
                }
                if buffer.is_empty() {
                    // Linha vazia: ignora e le a proxima.
                    continue;
                }
                return String::from_utf8(buffer)
                    .map_err(|error| McpError::Protocol(error.to_string()));
            }
        })
    }

    fn shutdown<'a>(&'a mut self) -> TransportSendFuture<'a> {
        Box::pin(async move {
            // Fecha o stdin: sinal de "pode encerrar" para o servidor MCP.
            self.stdin = None;
            let _ = self.child.start_kill();
            let _ = self.child.wait().await;
            Ok(())
        })
    }
}
