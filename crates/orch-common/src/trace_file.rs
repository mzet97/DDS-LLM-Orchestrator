//! Arquivo de traço/telemetria JSONL gravado por uma thread dedicada.
//!
//! P2 do review de 2026-12-18: os sítios de telemetria do `agent` e do
//! `det-responder` escreviam cada linha com `Mutex<File>` + `flush()` dentro
//! do contexto async. Medido em 2026-12-20 (release), uma linha por evento:
//! 20 µs de mediana em SSD local, mas 0,70 ms de mediana, 1,78 ms no p99 e
//! 214 ms de máximo num compartilhamento SMB — tempo de worker do tokio
//! bloqueado, com o mutex seguro, por tool call ou inferência concluída.
//!
//! [`TraceFile`] troca isso por uma fila: [`TraceFile::write_line`] só
//! enfileira (nunca bloqueia, nunca faz I/O) e uma thread própria grava. A
//! fila é limitada; com o disco parado, o que não cabe é **descartado e
//! contado** ([`TraceFile::dropped`]) — telemetria não pode segurar o
//! caminho quente.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Linhas que a fila aceita antes de começar a descartar.
pub const QUEUE_CAPACITY: usize = 65_536;

/// Quanto [`TraceFile::flush`] espera a fila drenar antes de desistir.
const FLUSH_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Default)]
struct Shared {
    /// Linhas aceitas pela fila.
    queued: AtomicU64,
    /// Linhas que a thread já tratou (gravadas ou não).
    done: AtomicU64,
    /// Linhas gravadas sem erro.
    written: AtomicU64,
    /// Linhas descartadas porque a fila estava cheia ou já encerrada.
    dropped: AtomicU64,
    /// Primeira falha de escrita (tipo + mensagem); as seguintes são
    /// silenciadas para o log não virar o gargalo.
    first_error: Mutex<Option<(io::ErrorKind, String)>>,
}

impl Shared {
    /// Guarda a PRIMEIRA falha e avisa uma vez.
    fn record(&self, error: &io::Error, path: &Path) {
        let mut slot = self
            .first_error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_some() {
            return;
        }
        tracing::warn!(
            error = %error,
            path = %path.display(),
            "falha ao gravar o arquivo de traço"
        );
        *slot = Some((error.kind(), error.to_string()));
    }

    fn first_error(&self) -> io::Result<()> {
        match self
            .first_error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            None => Ok(()),
            Some((kind, message)) => Err(io::Error::new(*kind, message.clone())),
        }
    }
}

/// Arquivo de traço com thread de escrita própria.
pub struct TraceFile {
    path: PathBuf,
    tx: Option<SyncSender<String>>,
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl TraceFile {
    /// Abre `path` em modo append (cria se não existir) e sobe a thread.
    pub fn append(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path.as_ref())?;
        Self::start(path.as_ref(), QUEUE_CAPACITY, Box::new(file))
    }

    /// Sobe a thread sobre um escritor qualquer (os testes injetam um que
    /// trava ou falha).
    fn start(path: &Path, capacity: usize, writer: Box<dyn Write + Send>) -> io::Result<Self> {
        let (tx, rx) = sync_channel::<String>(capacity.max(1));
        let shared = Arc::new(Shared::default());
        let worker_shared = Arc::clone(&shared);
        let worker_path = path.to_path_buf();
        let worker = std::thread::Builder::new()
            .name("trace-file".into())
            .spawn(move || writer_loop(writer, rx, worker_shared, &worker_path))?;
        Ok(Self {
            path: path.to_path_buf(),
            tx: Some(tx),
            shared,
            worker: Some(worker),
        })
    }

    /// Caminho do arquivo.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Enfileira uma linha (o `\n` final é posto na gravação). Nunca
    /// bloqueia e nunca faz I/O: seguro em qualquer contexto async.
    pub fn write_line(&self, line: impl Into<String>) {
        let Some(tx) = &self.tx else {
            return; // já encerrado (dentro do `Drop`): ignora
        };
        match tx.try_send(line.into()) {
            Ok(()) => {
                self.shared.queued.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                let dropped = self.shared.dropped.fetch_add(1, Ordering::Relaxed) + 1;
                // Um aviso por potência de dois: com o disco parado, o log
                // não pode virar o segundo gargalo.
                if dropped.is_power_of_two() {
                    tracing::warn!(
                        dropped,
                        capacity = QUEUE_CAPACITY,
                        path = %self.path.display(),
                        "fila do arquivo de traço cheia ou encerrada: linha descartada"
                    );
                }
            }
        }
    }

    /// Serializa `value` numa linha.
    pub fn write_json(&self, value: &serde_json::Value) {
        match serde_json::to_string(value) {
            Ok(line) => self.write_line(line),
            Err(e) => tracing::warn!(
                error = %e,
                path = %self.path.display(),
                "evento de traço que não serializa: descartado"
            ),
        }
    }

    /// Linhas gravadas sem erro até agora.
    pub fn written(&self) -> u64 {
        self.shared.written.load(Ordering::Relaxed)
    }

    /// Linhas descartadas até agora (fila cheia ou escritor encerrado).
    pub fn dropped(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }

    /// Espera a thread tratar tudo o que foi enfileirado até aqui e devolve
    /// a primeira falha de escrita, se houver. O [`Drop`] já garante a
    /// cauda; isto é para quem precisa do arquivo consistente antes de
    /// continuar (testes, coleta no fim de um run).
    pub fn flush(&self) -> io::Result<()> {
        let target = self.shared.queued.load(Ordering::Relaxed);
        let deadline = Instant::now() + FLUSH_TIMEOUT;
        while self.shared.done.load(Ordering::Relaxed) < target {
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "a fila do arquivo de traço não drenou",
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        self.first_error()
    }

    fn first_error(&self) -> io::Result<()> {
        self.shared.first_error()
    }
}

impl Drop for TraceFile {
    /// Fecha a fila e espera a thread: a cauda sai (a menos que a gravação
    /// falhe). Erro aqui só é logado — não há para quem devolver.
    fn drop(&mut self) {
        self.tx.take();
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                tracing::warn!(
                    path = %self.path.display(),
                    "thread do arquivo de traço terminou em pânico; a cauda pode ter sido perdida"
                );
            }
        }
    }
}

/// Laço da thread: pega a primeira linha (bloqueia), drena o que chegou
/// junto e descarrega; repete até a fila fechar.
fn writer_loop(
    mut writer: Box<dyn Write + Send>,
    rx: Receiver<String>,
    shared: Arc<Shared>,
    path: &Path,
) {
    while let Ok(mut line) = rx.recv() {
        loop {
            match writer
                .write_all(line.as_bytes())
                .and_then(|()| writer.write_all(b"\n"))
            {
                Ok(()) => {
                    shared.written.fetch_add(1, Ordering::Relaxed);
                }
                Err(e) => shared.record(&e, path),
            }
            shared.done.fetch_add(1, Ordering::Relaxed);
            match rx.try_recv() {
                Ok(next) => line = next,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if let Err(e) = writer.flush() {
                        shared.record(&e, path);
                    }
                    return;
                }
            }
        }
        if let Err(e) = writer.flush() {
            shared.record(&e, path);
        }
    }
    if let Err(e) = writer.flush() {
        shared.record(&e, path);
    }
}

// Miri (CI, `security.yml`) não executa I/O de arquivo: este módulo depende
// de arquivo e thread reais, então fica de fora lá.
#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;
    use std::sync::Condvar;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orch-trace-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("trace.jsonl")
    }

    fn cleanup(path: &Path) {
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn linhas_gravadas_em_ordem_e_flush_espera_a_fila() {
        let path = tmp("ordem");
        let trace = TraceFile::append(&path).unwrap();
        assert_eq!(trace.path(), path.as_path());
        for i in 0..2_000u32 {
            trace.write_line(format!("linha-{i}"));
        }
        trace.flush().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2_000, "uma linha por evento");
        assert_eq!(lines[0], "linha-0");
        assert_eq!(lines[1_999], "linha-1999");
        assert_eq!((trace.written(), trace.dropped()), (2_000, 0));
        drop(trace);
        cleanup(&path);
    }

    #[test]
    fn json_vira_uma_linha_por_evento() {
        let path = tmp("json");
        let trace = TraceFile::append(&path).unwrap();
        for i in 0..3u32 {
            trace.write_json(&serde_json::json!({ "event": "tool_call", "n": i, "ok": true }));
        }
        trace.flush().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        let last: serde_json::Value = serde_json::from_str(lines[2]).unwrap();
        assert_eq!(last["event"], "tool_call");
        assert_eq!(last["n"], 2);
        drop(trace);
        cleanup(&path);
    }

    /// Sem `flush` explícito, o `Drop` espera a thread: nada fica na fila.
    #[test]
    fn drop_grava_a_cauda() {
        let path = tmp("drop");
        {
            let trace = TraceFile::append(&path).unwrap();
            for i in 0..500u32 {
                trace.write_line(i.to_string());
            }
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 500);
        assert_eq!(lines[499], "499");
        cleanup(&path);
    }

    /// Append: reabrir o mesmo arquivo continua do fim (o modo dos sítios).
    #[test]
    fn reabrir_anexa_sem_apagar() {
        let path = tmp("append");
        TraceFile::append(&path).unwrap().write_line("primeira");
        TraceFile::append(&path).unwrap().write_line("segunda");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "primeira\nsegunda\n"
        );
        cleanup(&path);
    }

    /// Espera (ate 10 s) o sinal ficar `true`.
    fn wait_for(signal: &(Mutex<bool>, Condvar)) {
        let (lock, cvar) = signal;
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut set = lock.lock().unwrap();
        while !*set {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(!remaining.is_zero(), "o sinal nao chegou em 10 s");
            set = cvar.wait_timeout(set, remaining).unwrap().0;
        }
    }

    fn open(gate: &(Mutex<bool>, Condvar)) {
        let (lock, cvar) = gate;
        *lock.lock().unwrap() = true;
        cvar.notify_all();
    }

    /// Escritor que avisa quando entra na escrita e só grava depois de
    /// liberado — um disco parado.
    struct GatedWriter {
        entered: Arc<(Mutex<bool>, Condvar)>,
        gate: Arc<(Mutex<bool>, Condvar)>,
    }

    impl Write for GatedWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            open(&self.entered);
            let (lock, cvar) = &*self.gate;
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut released = lock.lock().unwrap();
            while !*released {
                let remaining = deadline.saturating_duration_since(Instant::now());
                assert!(
                    !remaining.is_zero(),
                    "o teste nao liberou o escritor em 10 s"
                );
                released = cvar.wait_timeout(released, remaining).unwrap().0;
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Disco parado: a fila enche e as linhas além dela são descartadas e
    /// contadas — `write_line` segue sem bloquear.
    #[test]
    fn disco_parado_descarta_e_conta_em_vez_de_bloquear() {
        let entered = Arc::new((Mutex::new(false), Condvar::new()));
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let trace = TraceFile::start(
            Path::new("<memória>"),
            4,
            Box::new(GatedWriter {
                entered: Arc::clone(&entered),
                gate: Arc::clone(&gate),
            }),
        )
        .unwrap();

        // A thread retira a 1ª linha da fila e trava na escrita dela.
        trace.write_line("0");
        wait_for(&entered);

        // Fila de 4: das 9 linhas seguintes cabem 4. Nenhuma bloqueia.
        let started = Instant::now();
        for i in 1..10 {
            trace.write_line(i.to_string());
        }
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "write_line bloqueou com o disco parado: {:?}",
            started.elapsed()
        );

        // Libera o "disco": a fila drena e o resto consta como descartado.
        open(&gate);
        trace.flush().unwrap();
        assert_eq!(
            (trace.written(), trace.dropped()),
            (5, 5),
            "1 em curso + 4 na fila gravadas; as outras 5 descartadas"
        );
    }

    struct FailWriter;

    impl Write for FailWriter {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "só leitura",
            ))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Antes, `let _ = writeln!(..)` engolia o erro de escrita.
    #[test]
    fn erro_de_escrita_aparece_no_flush() {
        let trace = TraceFile::start(Path::new("<memória>"), 8, Box::new(FailWriter)).unwrap();
        for i in 0..3 {
            trace.write_line(i.to_string());
        }
        let err = trace
            .flush()
            .expect_err("a falha de escrita tem de aparecer");
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!((trace.written(), trace.dropped()), (0, 0));
    }
}
