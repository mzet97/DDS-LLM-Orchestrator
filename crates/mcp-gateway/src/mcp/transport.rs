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
    /// Pedaço de uma linha ainda incompleta (ver [`read_json_line`]).
    partial_line: Vec<u8>,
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
            partial_line: Vec::new(),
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
                partial_line: self.partial_line,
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
    partial_line: Vec<u8>,
}

/// Lê a próxima linha JSON não vazia de `reader`, guardando em `partial` o
/// pedaço já lido de uma linha ainda sem `\\n`.
///
/// P2 (review de 2026-12-18): a leitura é cancelável de verdade. O cliente
/// legado chama `recv_line` dentro do timeout da chamada; se o timeout estoura
/// no MEIO de uma linha (o servidor escreveu a primeira metade e ainda não a
/// segunda), a future é descartada — com um buffer local, os bytes já lidos
/// iam junto, e a próxima leitura devolvia só a segunda metade: JSON truncado
/// e stream dessincronizado. Com o buffer no transporte, a próxima chamada
/// continua de onde parou.
async fn read_json_line(
    reader: &mut BufReader<ChildStdout>,
    partial: &mut Vec<u8>,
) -> Result<String, McpError> {
    loop {
        let read = reader.read_until(b'\n', partial).await?;
        if read == 0 {
            // EOF: um resto sem `\n` não é linha.
            partial.clear();
            return Err(McpError::Eof);
        }
        if partial.last() != Some(&b'\n') {
            // Leu um pedaço, mas a linha não acabou: continua esperando.
            continue;
        }
        let mut line = std::mem::take(partial);
        while line.last() == Some(&b'\n') || line.last() == Some(&b'\r') {
            line.pop();
        }
        if line.is_empty() {
            // Linha vazia: ignora e lê a próxima.
            continue;
        }
        return String::from_utf8(line).map_err(|error| McpError::Protocol(error.to_string()));
    }
}

impl StdioReader {
    /// Lê a próxima linha JSON não vazia (cancel-safe: ver [`read_json_line`]).
    pub async fn recv_line(&mut self) -> Result<String, McpError> {
        read_json_line(&mut self.stdout, &mut self.partial_line).await
    }
}

impl McpTransport for StdioTransport {
    /// Corpo e `\\n` numa ÚNICA escrita (P2 do review de 2026-12-18): eram
    /// dois `write_all`, e uma escrita cancelada entre eles (o timeout de
    /// escrita do cliente) deixaria JSON sem `\\n` no pipe — o próximo
    /// `send_line` concatenaria nele. Mesma regra de [`StdioWriter::send_line`].
    fn send_line<'a>(&'a mut self, line: &'a str) -> TransportSendFuture<'a> {
        Box::pin(async move {
            let stdin = self.stdin.as_mut().ok_or(McpError::Eof)?;
            let mut frame = Vec::with_capacity(line.len() + 1);
            frame.extend_from_slice(line.as_bytes());
            frame.push(b'\n');
            stdin.write_all(&frame).await?;
            stdin.flush().await?;
            Ok(())
        })
    }

    /// Lê UMA linha JSON (cancel-safe: ver [`read_json_line`]).
    fn recv_line<'a>(&'a mut self) -> TransportRecvFuture<'a> {
        Box::pin(read_json_line(&mut self.stdout, &mut self.partial_line))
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
