//! WaitSet compartilhado (Fase 5 / T-617 do `ACTION_PLAN_DDS_IMPLEMENTATION.md`).
//!
//! Antes: cada `stream_*()` chamava `reader.take_aiter()`, que cria seu PRÓPRIO
//! `WaitSet` e ocupa uma thread do blocking-pool do tokio (via `spawn_blocking`)
//! por toda a vida da stream, bloqueada em `dds_waitset_wait`. Com N streams
//! ativas (ex.: o `client` abre 2 por `submit()` — `stream_tasks` +
//! `stream_task_outputs` — e cada `submit()` concorrente é uma stream nova; o
//! cenário de 50 clientes concorrentes já validado em `specs/300-control-plane`
//! significa até 100 WaitSets simultâneos), isso são até N threads de
//! blocking-pool permanentemente ocupadas só esperando.
//!
//! Agora: UM `WaitSet` por `DataSpace`, compartilhado por todas as streams.
//! Cada `stream_*()` continua com seu PRÓPRIO `DataReader` (preserva a
//! semântica atual de N assinantes independentes por tópico — cada um vê
//! TODAS as amostras via seu próprio `dds_take`, sem fan-out/broadcast e sem
//! corrida de leitura entre assinantes), mas em vez de criar seu próprio
//! WaitSet, ANEXA uma condição de leitura desse reader ao WaitSet
//! compartilhado (cookie único por anexação — ver
//! [`SharedWaitSet::register`] para por que não o reader cru) e espera por
//! uma notificação local (`tokio::sync::Notify`) em vez
//! de bloquear uma thread própria. Um único driver (1 task, 1 thread de
//! blocking-pool por ciclo de `wait_async`) drena os cookies disparados e
//! notifica só os registros correspondentes.

use crate::shutdown::ShutdownFlag;
use cyclonedds::{
    DataReader, DdsEntity, DdsResult, DdsType, DomainParticipant, ReadCondition, WaitSet,
};
use dashmap::DashMap;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// Voltas consecutivas com retorno imediato a partir das quais o driver entra
/// em regime quente e passa a pausar antes de re-armar o wait.
///
/// P1-5 (review de 2026-12-18): a condição de leitura é *level-triggered* —
/// com amostra não lida no reader, `wait_async` volta na hora e o driver
/// giraria a ~55 mil voltas/s (1,4 núcleo medido) até o consumidor drenar.
/// Um consumidor saudável volta a pollar em microssegundos e nunca acumula
/// voltas suficientes; um consumidor atrás (backpressure da fila de claim,
/// processamento entre polls) deixa o driver em regime quente. A pausa só
/// existe nesse regime e custa ≤ 1 ms de atraso na notificação de um reader
/// que dispare *durante* a pausa — contra um núcleo inteiro queimado.
const HOT_AFTER_CYCLES: u32 = 8;
/// Espera que retorna antes disto é "imediata": a condição já estava disparada.
const IMMEDIATE_WAIT: Duration = Duration::from_millis(1);
const HOT_PAUSE_STEP: Duration = Duration::from_micros(250);
const HOT_PAUSE_MAX: Duration = Duration::from_millis(1);
/// Quantas vezes a pausa cresce antes de bater no teto (1 ms / 250 µs).
const HOT_PAUSE_MAX_STEPS: u32 = (HOT_PAUSE_MAX.as_micros() / HOT_PAUSE_STEP.as_micros()) as u32;

/// Cookie do próprio WaitSet, anexado a si mesmo (T-914-14). Fora da faixa dos
/// leitores, que começa em 1.
const SELF_COOKIE: i64 = 0;

/// WaitSet único por `DataSpace`, compartilhado por todos os `stream_*()`.
///
/// A notificação é *level-triggered* em amostra não lida: a condição de
/// leitura anexada permanece disparada enquanto o reader tiver amostras —
/// por isso um `notify_one()` "perdido" (o `Notify` só retém 1 permit) nunca
/// trava um consumidor: o driver volta a disparar aquele cookie no próximo
/// ciclo de `wait_async` enquanto a condição continuar verdadeira.
pub struct SharedWaitSet {
    waitset: Arc<WaitSet>,
    next_cookie: AtomicI64,
    notifiers: Arc<DashMap<i64, Arc<Notify>>>,
    driver: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Nº de vezes que o driver se recuperou de um erro transitório em
    /// `wait_async` (ex.: `PRECONDITION_NOT_MET` quando o waitset fica
    /// momentaneamente sem entidades anexadas, sob corrida de attach/detach
    /// concorrente) — observabilidade/testes. Ver [`SharedWaitSet::driver_restarts`].
    driver_restarts: Arc<AtomicU64>,
    /// Nº de wakeups bem-sucedidos do driver (`wait_async` devolveu cookies).
    /// Com o processo ocioso fica em zero; cresce com as amostras publicadas.
    /// Crescer na casa das dezenas de milhas por segundo é busy-spin — ou um
    /// reader anexado cru (status não consumido, corrigido em `register`) ou
    /// amostra não lida com consumidor atrás (P1-5 do review de 2026-12-18,
    /// regime medido em [`SharedWaitSet::driver_hot_pauses`]). Ver
    /// [`SharedWaitSet::driver_wakeups`].
    driver_wakeups: Arc<AtomicU64>,
    /// Nº de pausas que o driver fez em regime quente (voltas imediatas
    /// consecutivas com amostra não lida em algum reader) — P1-5 do review de
    /// 2026-12-18. Crescer durante uma campanha indica consumidor atrás do
    /// reader. Ver [`SharedWaitSet::driver_hot_pauses`].
    driver_hot_pauses: Arc<AtomicU64>,
    /// Marcada no `Drop` para que streams penduradas num `Notified` que nunca
    /// mais dispararia terminem graciosamente (T-820-05/P1-7). Cada
    /// [`Registration`] carrega um clone e expõe [`Registration::is_shutdown`].
    shutdown: ShutdownFlag,
}

impl SharedWaitSet {
    /// Cria o WaitSet compartilhado; o driver (1 task; 1 thread de
    /// blocking-pool por ciclo de `wait_async`) nasce sob demanda no primeiro
    /// [`Self::register`].
    ///
    /// T-914-14: duas garantias combinadas:
    /// 1. **Início sob demanda:** processos que nunca abrem `stream_*()` (ex.:
    ///    `studio-node` só de presença, ou participantes simulando queda com
    ///    `std::mem::forget(ds)` como `tests/monitor.rs` e
    ///    `orchestrator/tests/qos_monitor.rs`) não criam task nem thread de
    ///    blocking-pool presa em `dds_waitset_wait(i64::MAX)` — CPU 0% e
    ///    shutdown do runtime Tokio sem travamento.
    /// 2. **Auto-anexação (`SELF_COOKIE = 0`):** uma vez iniciado, o próprio
    ///    WaitSet permanece anexado a si mesmo, então remover o último leitor
    ///    nunca deixa `nentities == 0` (`dds_waitset.c` devolveria na hora,
    ///    entrando em regime quente parado e gerando `PRECONDITION_NOT_MET`).
    ///    O gatilho só é armado no `Drop` (`set_trigger(true)`).
    pub fn new(participant: &DomainParticipant) -> DdsResult<Arc<Self>> {
        let waitset = Arc::new(WaitSet::new(participant)?);
        waitset.attach(waitset.entity(), SELF_COOKIE)?;
        Ok(Arc::new(Self {
            waitset,
            next_cookie: AtomicI64::new(1),
            notifiers: Arc::new(DashMap::new()),
            driver: Mutex::new(None),
            driver_restarts: Arc::new(AtomicU64::new(0)),
            driver_wakeups: Arc::new(AtomicU64::new(0)),
            driver_hot_pauses: Arc::new(AtomicU64::new(0)),
            shutdown: ShutdownFlag::new(),
        }))
    }

    /// Inicia o driver na primeira chamada a [`Self::register`] (idempotente).
    fn ensure_driver_started(&self) {
        let mut slot = self.driver.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() || self.shutdown.is_set() {
            return;
        }
        let driver_waitset = Arc::clone(&self.waitset);
        let driver_notifiers = Arc::clone(&self.notifiers);
        let driver_restarts_task = Arc::clone(&self.driver_restarts);
        let driver_wakeups_task = Arc::clone(&self.driver_wakeups);
        let driver_hot_pauses_task = Arc::clone(&self.driver_hot_pauses);
        let driver = tokio::spawn(async move {
            // Um `Err` de `wait_async` NÃO implica shutdown intencional: se o
            // WaitSet foi realmente deletado (`Drop for SharedWaitSet`), o
            // `abort()` já teria cancelado esta future no próximo ponto de
            // suspensão, sem chance de cair neste `match`. Antes da T-914-14
            // o `Err` mais provável era `PRECONDITION_NOT_MET` do CycloneDDS
            // quando o waitset ficava momentaneamente com ZERO entidades
            // anexadas — uma corrida real sob carga: todos os
            // `Registration`s ativos podiam ser dropados no mesmo instante em
            // que um novo `register()` ainda não anexava o seu. Antes, esse
            // `Err` matava o driver silenciosamente para sempre (só
            // `debug!`), o que parava TODO o fan-out de notificação do
            // processo — o sintoma observado era caches
            // (`stream_tasks`/`stream_task_outputs`) que "às vezes param de
            // atualizar" e o endpoint `/sync` "travando"
            // intermitentemente sob carga concorrente. Com o próprio WaitSet
            // anexado a si mesmo (T-914-14) essa corrida não tem mais onde
            // acontecer; a recuperação fica como rede de segurança: nunca
            // desiste sozinho, só espera um pouco (backoff) e tenta de novo
            // — a única forma de parar esta task é `abort()` externo, em
            // `Drop`. `driver_restarts()` deve ficar em 0.
            let base_backoff = Duration::from_millis(5);
            let max_backoff = Duration::from_millis(500);
            let mut backoff = base_backoff;
            let mut hot: u32 = 0;
            loop {
                let waited_at = Instant::now();
                match driver_waitset.wait_async(i64::MAX).await {
                    Ok(cookies) => {
                        backoff = base_backoff; // reseta após qualquer sucesso
                        driver_wakeups_task.fetch_add(1, Ordering::Relaxed);
                        for cookie in cookies {
                            // O cookie do próprio WaitSet (T-914-14) não tem
                            // registro: só aparece com o gatilho armado, no
                            // encerramento.
                            if cookie == SELF_COOKIE {
                                continue;
                            }
                            if let Some(n) = driver_notifiers.get(&cookie) {
                                n.notify_one();
                            }
                        }
                        // Regime quente (ver `HOT_AFTER_CYCLES`): a condição
                        // continuou disparada em voltas consecutivas — algum
                        // consumidor está atrás do reader. Pausa antes de
                        // re-armar, crescendo 250 µs por volta até 1 ms.
                        if waited_at.elapsed() < IMMEDIATE_WAIT {
                            hot = hot.saturating_add(1);
                            if hot >= HOT_AFTER_CYCLES {
                                let steps = hot
                                    .saturating_sub(HOT_AFTER_CYCLES - 1)
                                    .clamp(1, HOT_PAUSE_MAX_STEPS);
                                driver_hot_pauses_task.fetch_add(1, Ordering::Relaxed);
                                tokio::time::sleep(HOT_PAUSE_STEP * steps).await;
                            }
                        } else {
                            hot = 0;
                        }
                    }
                    Err(e) => {
                        hot = 0;
                        let restarts = driver_restarts_task.fetch_add(1, Ordering::Relaxed) + 1;
                        // P2 (review de 2026-12-18): um `warn!` por erro
                        // amplificava o log em falha persistente (a cada 5 ms
                        // no início do backoff). Registra a primeira e depois a
                        // cada 64; o contador `driver_restarts()` segue exato.
                        if restarts == 1 || restarts.is_multiple_of(64) {
                            tracing::warn!(
                                error = %e,
                                backoff_ms = backoff.as_millis(),
                                restarts_total = restarts,
                                "SharedWaitSet: wait_async falhou (provável corrida de \
                                 attach/detach com o waitset momentaneamente vazio); \
                                 retomando após backoff, driver NÃO encerra"
                            );
                        } else {
                            tracing::debug!(
                                error = %e,
                                backoff_ms = backoff.as_millis(),
                                restarts_total = restarts,
                                "SharedWaitSet: wait_async falhou; retomando após backoff"
                            );
                        }
                        tokio::time::sleep(backoff).await;
                        backoff = (backoff * 2).min(max_backoff);
                    }
                }
            }
        });
        *slot = Some(driver);
    }

    /// Nº de wakeups bem-sucedidos do driver desde a criação deste
    /// [`SharedWaitSet`] — observabilidade/testes. Deve ficar parado sem
    /// dados, crescer com as amostras publicadas e crescer devagar sob
    /// carga; ver [`Self::driver_hot_pauses`] para o regime de consumidor
    /// atrás.
    pub fn driver_wakeups(&self) -> u64 {
        self.driver_wakeups.load(Ordering::Relaxed)
    }

    /// Nº de pausas em regime quente desde a criação deste [`SharedWaitSet`]
    /// — observabilidade/testes. Cada pausa é uma volta em que o driver
    /// encontrou a condição de leitura já disparada (amostra não lida) e
    /// esperou em vez de girar; crescer durante uma campanha aponta para um
    /// consumidor atrás do reader.
    pub fn driver_hot_pauses(&self) -> u64 {
        self.driver_hot_pauses.load(Ordering::Relaxed)
    }

    /// Nº de vezes que o driver se recuperou de um erro transitório em
    /// `wait_async` desde a criação deste `SharedWaitSet`. Deveria ser 0 em
    /// operação normal; um valor crescente durante uma campanha experimental
    /// indica a corrida de attach/detach descrita em `new()` — útil para
    /// confirmar (ou descartar) essa causa em produção sem precisar
    /// reproduzir localmente.
    pub fn driver_restarts(&self) -> u64 {
        self.driver_restarts.load(Ordering::Relaxed)
    }

    /// Nº de registros (readers anexados) ativos agora — só para
    /// observabilidade/testes: prova que N streams compartilham 1 WaitSet em
    /// vez de N WaitSets independentes (ver `tests/shared_waitset.rs`).
    pub fn registration_count(&self) -> usize {
        self.notifiers.len()
    }

    /// Anexa `reader` ao WaitSet compartilhado. O [`Registration`] devolvido
    /// permite esperar (`notified().await`) por dados nesse reader
    /// especificamente; ao ser dropado, desanexa do WaitSet e libera o cookie
    /// (RAII — nenhuma limpeza manual necessária no chamador). O registro
    /// também carrega a flag de shutdown do [`SharedWaitSet`]
    /// ([`Registration::is_shutdown`]) para loops de consumo terminarem
    /// graciosamente no teardown.
    ///
    /// P1-5 (review de 2026-12-18): anexa uma **condição de leitura**, não o
    /// reader. Um reader anexado diretamente é "disparado" enquanto qualquer
    /// status habilitado estiver seteado (`is_triggered` em `dds_waitset.c`;
    /// readers nascem com todos os status habilitados), e `SUBSCRIPTION_MATCHED`
    /// fica seteado desde o primeiro match com um writer sem ninguém para
    /// consumi-lo. Medido antes desta correção: ~55 mil wakeups/s e 1,3 núcleo
    /// de CPU queimado em qualquer processo com uma `stream_*` aberta e um
    /// writer na malha — com **zero** dados publicados. A condição de leitura
    /// só dispara com amostra não lida no reader, que é exatamente o que o
    /// consumidor vai drenar (`take_async` remove as amostras). A condição
    /// segura o reader vivo, então não há janela de handle reciclado.
    pub fn register<T: DdsType>(&self, reader: &DataReader<T>) -> DdsResult<Registration> {
        let cookie = self.next_cookie.fetch_add(1, Ordering::Relaxed);
        let condition = ReadCondition::not_read(reader)?;
        let notify = Arc::new(Notify::new());
        self.notifiers.insert(cookie, Arc::clone(&notify));
        if let Err(e) = self.waitset.attach(condition.entity(), cookie) {
            self.notifiers.remove(&cookie);
            return Err(e);
        }
        self.ensure_driver_started();
        Ok(Registration {
            waitset: Arc::clone(&self.waitset),
            notifiers: Arc::clone(&self.notifiers),
            cookie,
            condition,
            notify,
            shutdown: self.shutdown.clone(),
        })
    }
}

impl Drop for SharedWaitSet {
    fn drop(&mut self) {
        // T-820-05/P1-7: marca o shutdown ANTES de acordar os registros —
        // um consumidor despertado pela notificação abaixo enxerga
        // `is_shutdown() == true` e encerra o stream em vez de re-armar o
        // `Notified` para um waitset que não existe mais.
        self.shutdown.set();
        // Acorda todos os registros pendentes (`notify_waiters` desperta os
        // futuros já `enable()`-ados pelos loops de consumo — ver o padrão
        // documentado em `Registration::notified`). Sem isto, o consumidor
        // ficava pendurado para sempre num `Notified` que nunca mais dispara.
        for entry in self.notifiers.iter() {
            entry.value().notify_waiters();
        }
        // FFI-LIFE-011: acorda o wait nativo ANTES do abort. O driver pode
        // estar bloqueado em `dds_waitset_wait` dentro de um spawn_blocking
        // segurando um Arc<WaitSet> — sem o trigger, o wait só retorna no
        // próximo ciclo (≤1 s após a Fase 4) e o abort não cancela a chamada
        // C. O set_trigger faz o wait pendente retornar imediatamente, a
        // closure termina, o Arc cai e o `dds_delete` (Drop de WaitSet)
        // acontece sem vazar thread do blocking-pool.
        let _ = self.waitset.set_trigger(true);
        // `abort()`, não só dropar o handle: um `JoinHandle` dropado sem abort
        // apenas desanexa (`detach`) a task — ela continuaria rodando para
        // sempre em background, seu clone de `Arc<WaitSet>` mantendo o
        // WaitSet nativo vivo mesmo depois do `DataSpace` cair. `abort()`
        // cancela a task no próximo ponto de suspensão (`.await` dentro do
        // loop), que solta seu `Arc<WaitSet>` ao ser dropada.
        // Sem `unwrap`: se o mutex envenenou (panic anterior com o lock
        // preso), ainda precisamos abortar o driver — `Drop` durante unwind
        // com `unwrap` aqui seria double-panic = abort do processo.
        if let Some(handle) = self.driver.lock().unwrap_or_else(|e| e.into_inner()).take() {
            handle.abort();
        }
    }
}

/// Anexação de um reader ao [`SharedWaitSet`]. Enquanto viva, `notified()`
/// resolve toda vez que o WaitSet compartilhado detecta dados nesse reader
/// especificamente. Ao ser dropada, desanexa do WaitSet e libera o cookie.
pub struct Registration {
    waitset: Arc<WaitSet>,
    notifiers: Arc<DashMap<i64, Arc<Notify>>>,
    cookie: i64,
    /// Condição de leitura anexada ao WaitSet (segura o reader vivo).
    condition: ReadCondition,
    notify: Arc<Notify>,
    shutdown: ShutdownFlag,
}

impl Registration {
    /// Future de notificação deste reader. Para loops de consumo, o padrão
    /// correto (sem janela de wakeup perdido) é registrar interesse ANTES de
    /// drenar e drenar até esvaziar, checando [`Self::is_shutdown`] antes de
    /// re-armar a espera (T-820-05/P1-7):
    ///
    /// ```ignore
    /// loop {
    ///     if registration.is_shutdown() { return; }  // teardown → fim gracioso
    ///     let n = registration.notified();
    ///     tokio::pin!(n);
    ///     n.as_mut().enable();           // registra antes de drenar
    ///     while take()?.not_empty { yield } // drena tudo (level-triggered)
    ///     if registration.is_shutdown() { return; }
    ///     n.await;                       // notificações durante o dreno são capturadas
    /// }
    /// ```
    pub fn notified(&self) -> tokio::sync::futures::Notified<'_> {
        self.notify.notified()
    }

    /// `true` quando o [`SharedWaitSet`] dono foi derrubado (`Drop`): não há
    /// mais waitset/native driver — loops de consumo devem encerrar o stream
    /// (`None`) em vez de re-armar uma espera que nunca mais dispara.
    #[must_use]
    pub fn is_shutdown(&self) -> bool {
        self.shutdown.is_set()
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // Ignora erro: se o WaitSet/reader já foi deletado (shutdown em
        // andamento), não há o que desanexar. A condição é deletada logo
        // depois, pelo `Drop` do campo — depois de desanexada.
        let _ = self.waitset.detach(self.condition.entity());
        self.notifiers.remove(&self.cookie);
    }
}
