//! Journal SQLite do engine (T-900-M5-01; REQ-900-008/010; ADR-004/D-JOURNAL).
//!
//! Autoridade LOCAL do engine ÚNICO (sem HA V1 — R-SINGLE): decisões aceitas,
//! orçamento/reservas, tentativas e outbox transacional. Invariantes:
//! - reserva é TRANSACIONAL (constraint no banco: reserved+consumed <= teto);
//! - replay da mesma reserva (chave idempotente) NÃO reserva duas vezes;
//! - consumo incerto (timeout/crash) cobra a reserva INTEGRAL;
//! - outbox na MESMA transação da mudança de estado (publicação fora do tx);
//! - reabrir após crash conserva a decisão aceita ou falha fechada (corrupção
//!   → erro tipado, nunca estado silenciosamente perdido).

use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum JournalError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("outra instância do engine mantém o lock: {0}")]
    AlreadyLocked(String),
    #[error("orçamento insuficiente: reservado+pedido {requested} > teto {budget} ({scope})")]
    InsufficientBudget {
        scope: String,
        requested: u64,
        budget: u64,
    },
    #[error("journal corrompido (migration/estado inválido): {0}")]
    Corrupted(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, JournalError>;

const SCHEMA_VERSION: i64 = 2;

const MIGRATION_V1: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS intents (
    workflow_id TEXT PRIMARY KEY,
    request_id TEXT NOT NULL,
    prompt TEXT NOT NULL,
    created_at_ns INTEGER NOT NULL,
    deadline_ns INTEGER NOT NULL,
    max_tokens INTEGER NOT NULL,
    max_cost_microunits INTEGER NOT NULL,
    intent_revision INTEGER NOT NULL,
    questions_revision INTEGER NOT NULL,
    policy_revision INTEGER NOT NULL,
    capability_catalog_revision INTEGER NOT NULL,
    checkpoint_revision TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS decisions (
    workflow_id TEXT PRIMARY KEY,
    request_id TEXT NOT NULL,
    decision_id TEXT NOT NULL,
    payload_hash TEXT NOT NULL,
    effective INTEGER NOT NULL,          -- 1 = decisão efetiva vigente
    verdict TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS workflows (
    workflow_id TEXT PRIMARY KEY,
    request_id TEXT NOT NULL,
    budget_microunits INTEGER NOT NULL,  -- teto agregado (contracts)
    budget_reserved INTEGER NOT NULL DEFAULT 0 CHECK (budget_reserved + budget_consumed <= budget_microunits),
    budget_consumed INTEGER NOT NULL DEFAULT 0,
    max_tokens INTEGER NOT NULL,
    status TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS reservations (
    idempotency_key TEXT PRIMARY KEY,    -- (chamada/tentativa): replay não reserva 2x
    workflow_id TEXT NOT NULL REFERENCES workflows(workflow_id),
    purpose TEXT NOT NULL,               -- 'planner' | 'attempt:<node>:<n>'
    tokens_reserved INTEGER NOT NULL,
    microunits_reserved INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('reserved','consumed_measured','consumed_full')),
    created_ns INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS attempts (
    workflow_id TEXT NOT NULL REFERENCES workflows(workflow_id),
    node_id TEXT NOT NULL,
    attempt INTEGER NOT NULL,
    task_id TEXT NOT NULL UNIQUE,        -- laya1-<sha> físico por tentativa
    state TEXT NOT NULL CHECK (state IN ('pending','published','in_flight','in_doubt','done','failed','cancelled')),
    PRIMARY KEY (workflow_id, node_id, attempt)
);
CREATE TABLE IF NOT EXISTS outbox (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    workflow_id TEXT NOT NULL,
    kind TEXT NOT NULL,                  -- 'publish_task' | 'publish_state' | ...
    payload TEXT NOT NULL,
    created_ns INTEGER NOT NULL,
    published_ns INTEGER                 -- NULL = pendente
);
CREATE INDEX IF NOT EXISTS idx_outbox_pending ON outbox(published_ns) WHERE published_ns IS NULL;
CREATE TABLE IF NOT EXISTS plans (
    workflow_id TEXT NOT NULL,
    plan_revision INTEGER NOT NULL,
    plan_hash TEXT NOT NULL,
    plan_json TEXT NOT NULL,
    created_ns INTEGER NOT NULL,
    PRIMARY KEY (workflow_id, plan_revision)
);
CREATE TABLE IF NOT EXISTS state_revisions (
    workflow_id TEXT PRIMARY KEY,
    last_revision INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS planner_calls (
    workflow_id TEXT NOT NULL,
    plan_revision INTEGER NOT NULL,
    planner_id TEXT NOT NULL,
    planner_revision TEXT NOT NULL,
    planner_tokens INTEGER NOT NULL,
    microunits_reserved INTEGER NOT NULL,
    latency_ms INTEGER NOT NULL DEFAULT 0,
    cost_microusd INTEGER,
    generation_id TEXT NOT NULL DEFAULT '',
    created_ns INTEGER NOT NULL,
    PRIMARY KEY (workflow_id, plan_revision)
);
CREATE TABLE IF NOT EXISTS approvals (
    workflow_id TEXT PRIMARY KEY,
    plan_revision INTEGER NOT NULL,
    gate TEXT NOT NULL CHECK (gate IN ('none','plan_only')),
    state TEXT NOT NULL CHECK (state IN ('not_required','pending','approved')),
    decided_ns INTEGER
);
CREATE TABLE IF NOT EXISTS artifacts (
    workflow_id TEXT NOT NULL,
    node_id TEXT NOT NULL,
    output_name TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    content TEXT NOT NULL,
    byte_count INTEGER NOT NULL,
    source_task_id TEXT NOT NULL,
    created_ns INTEGER NOT NULL,
    PRIMARY KEY (workflow_id, node_id, output_name)
);
-- FIX13: chunks de TaskOutput persistidos incrementalmente (idempotente
-- por (workflow, nó, tentativa, seq)). A montagem do artefato passa a usar
-- o que está PERSISTIDO, não o que o cache ainda retém.
CREATE TABLE IF NOT EXISTS artifact_chunks (
    workflow_id TEXT NOT NULL,
    node_id TEXT NOT NULL,
    attempt INTEGER NOT NULL,
    seq_num INTEGER NOT NULL,
    content TEXT NOT NULL,
    is_final INTEGER NOT NULL,
    agent_id TEXT NOT NULL DEFAULT '',
    token_count INTEGER NOT NULL DEFAULT 0,
    emitted_at_ns INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (workflow_id, node_id, attempt, seq_num)
);
"#;

/// Intent persistida (restart recovery do runtime).
#[derive(Debug, Clone, PartialEq)]
pub struct StoredIntent {
    pub workflow_id: String,
    pub request_id: String,
    pub prompt: String,
    pub created_at_ns: u64,
    pub deadline_ns: u64,
    pub max_tokens: u64,
    pub max_cost_microunits: u64,
    pub intent_revision: u32,
    pub questions_revision: u32,
    pub policy_revision: u32,
    pub capability_catalog_revision: u32,
    pub checkpoint_revision: String,
}

/// Chamada ao planejador registrada (B3.12): auditoria + reserva de
/// orçamento correspondente.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredPlannerCall {
    pub planner_id: String,
    pub planner_revision: String,
    pub planner_tokens: u64,
    pub microunits_reserved: u64,
    /// Tempo de planejamento (M8).
    pub latency_ms: u64,
    /// Custo real reportado; `None` = desconhecido (nunca zero).
    pub cost_microusd: Option<u64>,
    /// generation id do provedor.
    pub generation_id: String,
}

/// Artefato produzido por um nó (B3.4): fonte dos `input_refs` dos nós
/// consumidores e dos `outputs` na projeção de estado.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredArtifact {
    pub node_id: String,
    pub output_name: String,
    pub content_hash: String,
    pub content: String,
    pub byte_count: u64,
    pub source_task_id: String,
}

/// Plano compilado persistido (B3.11): hash + JSON canônico do candidato.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredPlan {
    pub plan_hash: String,
    pub plan_json: String,
}

/// Handle do journal com lock de instância (lock de arquivo do SO; soltar o
/// handle libera — inclusive quando o processo morre).
pub struct Journal {
    conn: rusqlite::Connection,
    _lock: InstanceLock,
}

/// Lock de instância por handle de arquivo (`File::try_lock`, Rust ≥1.89).
///
/// O SO libera o lock quando o handle fecha, então um crash não deixa lock
/// órfão e não é preciso heurística de PID (`/proc`) — que no Windows
/// reciclava o lock de um processo VIVO (uma segunda instância abria o
/// journal por cima da primeira). O conteúdo do arquivo (PID) é apenas
/// diagnóstico.
struct InstanceLock {
    _file: std::fs::File,
}

impl Journal {
    /// Abre (ou cria) o journal em `dir` com lock de instância e migrations.
    ///
    /// Corrupção (schema version desconhecida/arquivo inválido) → erro
    /// tipado (fail-closed), nunca recria silenciosamente.
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let lock_path = dir.join("engine.lock");
        let mut lock_file = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)?;
        match lock_file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(JournalError::AlreadyLocked(format!(
                    "{}: lock de arquivo ocupado",
                    lock_path.display()
                )));
            }
            Err(std::fs::TryLockError::Error(e)) => {
                return Err(JournalError::AlreadyLocked(format!(
                    "{}: {e}",
                    lock_path.display()
                )));
            }
        }
        use std::io::Write;
        // PID apenas para diagnóstico: quem segura o lock é o handle, não o
        // conteúdo do arquivo.
        let _ = lock_file
            .set_len(0)
            .and_then(|_| lock_file.write_all(std::process::id().to_string().as_bytes()))
            .and_then(|_| lock_file.sync_all());

        let conn = rusqlite::Connection::open(dir.join("engine.db"))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        Self::migrate(&conn)?;
        Ok(Self {
            conn,
            _lock: InstanceLock { _file: lock_file },
        })
    }

    fn migrate(conn: &rusqlite::Connection) -> Result<()> {
        conn.execute_batch(MIGRATION_V1)?;
        // Telemetria do planner (M8) em bancos criados antes destas colunas:
        // best-effort (coluna ja existente = erro ignorado).
        for stmt in [
            "ALTER TABLE planner_calls ADD COLUMN latency_ms INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE planner_calls ADD COLUMN cost_microusd INTEGER",
            "ALTER TABLE planner_calls ADD COLUMN generation_id TEXT NOT NULL DEFAULT ''",
        ] {
            let _ = conn.execute(stmt, []);
        }
        let version: i64 = conn.query_row(
            "SELECT COALESCE((SELECT CAST(value AS INTEGER) FROM meta WHERE key='schema_version'), 0)",
            [],
            |r| r.get(0),
        )?;
        match version {
            0 => {
                conn.execute(
                    "INSERT INTO meta(key, value) VALUES ('schema_version', ?1)",
                    [SCHEMA_VERSION.to_string()],
                )?;
                Ok(())
            }
            v if v == SCHEMA_VERSION => Ok(()),
            1 => {
                // v1 -> v2: intents é criada pelo CREATE IF NOT EXISTS acima
                conn.execute(
                    "INSERT INTO meta(key, value) VALUES ('schema_version', ?1)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    [SCHEMA_VERSION.to_string()],
                )?;
                Ok(())
            }
            v => Err(JournalError::Corrupted(format!(
                "schema_version {v} != suportada {SCHEMA_VERSION}"
            ))),
        }
    }

    /// Registra workflow + decisão EFETIVA (slot 1 por workflow: segunda
    /// decisão com payload diferente é CONFLITO, igual é replay idempotente).
    #[allow(clippy::too_many_arguments)] // campos distintos do registro de admissão
    pub fn admit_workflow(
        &self,
        workflow_id: &str,
        request_id: &str,
        decision_id: &str,
        payload_hash: &str,
        verdict: &str,
        budget_microunits: u64,
        max_tokens: u64,
        prompt: &str,
        created_at_ns: u64,
        deadline_ns: u64,
        intent_revision: u32,
        questions_revision: u32,
        policy_revision: u32,
        capability_catalog_revision: u32,
        checkpoint_revision: &str,
    ) -> Result<AdmitOutcome> {
        let exists: Option<(String, i64)> = self
            .conn
            .query_row(
                "SELECT payload_hash, effective FROM decisions WHERE workflow_id = ?1",
                [workflow_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(JournalError::from(other)),
            })?;
        if let Some((hash, _)) = exists {
            return Ok(if hash == payload_hash {
                AdmitOutcome::Replay
            } else {
                AdmitOutcome::Conflict
            });
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO decisions(workflow_id, request_id, decision_id, payload_hash, effective, verdict)
             VALUES (?1, ?2, ?3, ?4, 1, ?5)",
            rusqlite::params![workflow_id, request_id, decision_id, payload_hash, verdict],
        )?;
        tx.execute(
            "INSERT INTO workflows(workflow_id, request_id, budget_microunits, max_tokens, status)
             VALUES (?1, ?2, ?3, ?4, 'accepted')",
            rusqlite::params![
                workflow_id,
                request_id,
                budget_microunits as i64,
                max_tokens as i64
            ],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO intents(workflow_id, request_id, prompt, created_at_ns, deadline_ns,
                 max_tokens, max_cost_microunits, intent_revision, questions_revision,
                 policy_revision, capability_catalog_revision, checkpoint_revision)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            rusqlite::params![
                workflow_id,
                request_id,
                prompt,
                created_at_ns as i64,
                deadline_ns as i64,
                max_tokens as i64,
                budget_microunits as i64,
                intent_revision,
                questions_revision,
                policy_revision,
                capability_catalog_revision,
                checkpoint_revision
            ],
        )?;
        tx.commit()?;
        Ok(AdmitOutcome::Admitted)
    }

    /// Reserva TRANSACIONAL por chave idempotente: replay retorna a reserva
    /// original (não duplica). Falha de constraint = orçamento insuficiente.
    pub fn reserve(
        &self,
        workflow_id: &str,
        idempotency_key: &str,
        purpose: &str,
        tokens: u64,
        microunits: u64,
    ) -> Result<ReserveOutcome> {
        let existing: Option<(i64, String)> = self
            .conn
            .query_row(
                "SELECT tokens_reserved, state FROM reservations WHERE idempotency_key = ?1",
                [idempotency_key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(JournalError::from(other)),
            })?;
        if let Some((tok, state)) = existing {
            // Replay: reserva ativa NÃO é renovada; consumida é devolvida
            // como AlreadyConsumed (o chamador não re-executa).
            return Ok(match state.as_str() {
                "reserved" => ReserveOutcome::Replayed { tokens: tok as u64 },
                _ => ReserveOutcome::AlreadyConsumed,
            });
        }
        let tx = self.conn.unchecked_transaction()?;
        let budget: i64 = tx.query_row(
            "SELECT budget_microunits - budget_reserved - budget_consumed FROM workflows WHERE workflow_id = ?1",
            [workflow_id],
            |r| r.get(0),
        )?;
        if budget < microunits as i64 {
            return Err(JournalError::InsufficientBudget {
                scope: purpose.to_string(),
                requested: microunits,
                budget: budget.unsigned_abs(),
            });
        }
        tx.execute(
            "UPDATE workflows SET budget_reserved = budget_reserved + ?1 WHERE workflow_id = ?2",
            rusqlite::params![microunits as i64, workflow_id],
        )?;
        tx.execute(
            "INSERT INTO reservations(idempotency_key, workflow_id, purpose, tokens_reserved,
                                      microunits_reserved, state, created_ns)
             VALUES (?1, ?2, ?3, ?4, ?5, 'reserved', ?6)",
            rusqlite::params![
                idempotency_key,
                workflow_id,
                purpose,
                tokens as i64,
                microunits as i64,
                0i64
            ],
        )?;
        tx.commit()?;
        Ok(ReserveOutcome::Reserved { tokens, microunits })
    }

    /// Libera reserva: `measured = None` (incerto) cobra a reserva INTEGRAL
    /// (contracts); medido cobra o medido e devolve o resto.
    pub fn release_reservation(
        &self,
        idempotency_key: &str,
        measured_microunits: Option<u64>,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let reserved: i64 = tx.query_row(
            "SELECT microunits_reserved FROM reservations WHERE idempotency_key = ?1 AND state = 'reserved'",
            [idempotency_key],
            |r| r.get(0),
        )?;
        let charged = measured_microunits.map(|m| m as i64).unwrap_or(reserved);
        tx.execute(
            "UPDATE reservations SET state = ?1 WHERE idempotency_key = ?2",
            rusqlite::params![
                if measured_microunits.is_some() {
                    "consumed_measured"
                } else {
                    "consumed_full"
                },
                idempotency_key
            ],
        )?;
        tx.execute(
            "UPDATE workflows SET budget_reserved = budget_reserved - ?1,
                                  budget_consumed = budget_consumed + ?2
             WHERE workflow_id = (SELECT workflow_id FROM reservations WHERE idempotency_key = ?3)",
            rusqlite::params![reserved, charged, idempotency_key],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Registra tentativa com task_id físico (idempotente por PK composta).
    pub fn record_attempt(
        &self,
        workflow_id: &str,
        node_id: &str,
        attempt: u32,
        task_id: &str,
        state: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO attempts(workflow_id, node_id, attempt, task_id, state)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(workflow_id, node_id, attempt) DO UPDATE SET state = excluded.state
             WHERE attempts.task_id = excluded.task_id",
            rusqlite::params![workflow_id, node_id, attempt, task_id, state],
        )?;
        Ok(())
    }

    /// Persiste o plano COMPILADO (B3.11): o recovery reidrata daqui e
    /// NUNCA chama o planner de novo (modelo remoto = chamada paga e DAG
    /// possivelmente diferente).
    pub fn save_plan(
        &self,
        workflow_id: &str,
        plan_revision: u32,
        plan_hash: &str,
        plan_json: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO plans(workflow_id, plan_revision, plan_hash, plan_json, created_ns)
             VALUES (?1, ?2, ?3, ?4, 0)
             ON CONFLICT(workflow_id, plan_revision) DO NOTHING",
            rusqlite::params![workflow_id, plan_revision, plan_hash, plan_json],
        )?;
        Ok(())
    }

    /// Plano persistido (None = workflow admitido sem plano).
    pub fn load_plan(&self, workflow_id: &str, plan_revision: u32) -> Result<Option<String>> {
        Ok(self
            .load_plan_entry(workflow_id, plan_revision)?
            .map(|p| p.plan_json))
    }

    /// Plano persistido COM o hash gravado (B3.11): o recovery confere a
    /// integridade antes de reidratar — hash divergente = plano inválido.
    pub fn load_plan_entry(
        &self,
        workflow_id: &str,
        plan_revision: u32,
    ) -> Result<Option<StoredPlan>> {
        let row: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT plan_hash, plan_json FROM plans WHERE workflow_id = ?1 AND plan_revision = ?2",
                rusqlite::params![workflow_id, plan_revision],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(JournalError::from(other)),
            })?;
        Ok(row.map(|(plan_hash, plan_json)| StoredPlan {
            plan_hash,
            plan_json,
        }))
    }

    /// Próxima revisão de estado do workflow — monotônica e DURÁVEL: um
    /// restart NUNCA reutiliza uma revisão já publicada (o WorkflowSpace
    /// trata mesma revisão com conteúdo diferente como CONFLITO).
    pub fn next_state_revision(&self, workflow_id: &str) -> Result<u32> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO state_revisions(workflow_id, last_revision) VALUES (?1, 1)
             ON CONFLICT(workflow_id) DO UPDATE SET last_revision = last_revision + 1",
            [workflow_id],
        )?;
        let rev: i64 = tx.query_row(
            "SELECT last_revision FROM state_revisions WHERE workflow_id = ?1",
            [workflow_id],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(rev as u32)
    }

    /// Persiste o artefato produzido por um nó — IMUTÁVEL por
    /// (workflow, nó, saída): replay da mesma chave não sobrescreve.
    pub fn save_artifact(
        &self,
        workflow_id: &str,
        node_id: &str,
        output_name: &str,
        content_hash: &str,
        content: &str,
        source_task_id: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO artifacts(workflow_id, node_id, output_name, content_hash,
                                  content, byte_count, source_task_id, created_ns)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)
             ON CONFLICT(workflow_id, node_id, output_name) DO NOTHING",
            rusqlite::params![
                workflow_id,
                node_id,
                output_name,
                content_hash,
                content,
                content.len() as i64,
                source_task_id
            ],
        )?;
        Ok(())
    }

    /// Artefato de um nó (None = ainda não produzido).
    pub fn artifact(
        &self,
        workflow_id: &str,
        node_id: &str,
        output_name: &str,
    ) -> Result<Option<StoredArtifact>> {
        let row: Option<StoredArtifact> = self
            .conn
            .query_row(
                "SELECT node_id, output_name, content_hash, content, byte_count, source_task_id
                 FROM artifacts WHERE workflow_id = ?1 AND node_id = ?2 AND output_name = ?3",
                rusqlite::params![workflow_id, node_id, output_name],
                |r| {
                    Ok(StoredArtifact {
                        node_id: r.get(0)?,
                        output_name: r.get(1)?,
                        content_hash: r.get(2)?,
                        content: r.get(3)?,
                        byte_count: r.get::<_, i64>(4)? as u64,
                        source_task_id: r.get(5)?,
                    })
                },
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(JournalError::from(other)),
            })?;
        Ok(row)
    }

    /// Artefatos do workflow (projeção de `outputs` no estado).
    pub fn artifacts_for_workflow(&self, workflow_id: &str) -> Result<Vec<StoredArtifact>> {
        let mut stmt = self.conn.prepare(
            "SELECT node_id, output_name, content_hash, content, byte_count, source_task_id
             FROM artifacts WHERE workflow_id = ?1 ORDER BY node_id, output_name",
        )?;
        let rows = stmt.query_map([workflow_id], |r| {
            Ok(StoredArtifact {
                node_id: r.get(0)?,
                output_name: r.get(1)?,
                content_hash: r.get(2)?,
                content: r.get(3)?,
                byte_count: r.get::<_, i64>(4)? as u64,
                source_task_id: r.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Registra a chamada ao planejador (imutável por revisão de plano).
    #[allow(clippy::too_many_arguments)] // campos distintos de telemetria
    pub fn record_planner_call(
        &self,
        workflow_id: &str,
        plan_revision: u32,
        planner_id: &str,
        planner_revision: &str,
        planner_tokens: u64,
        microunits_reserved: u64,
        latency_ms: u64,
        cost_microusd: Option<u64>,
        generation_id: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO planner_calls(workflow_id, plan_revision, planner_id,
                                    planner_revision, planner_tokens, microunits_reserved,
                                    latency_ms, cost_microusd, generation_id, created_ns)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0)
             ON CONFLICT(workflow_id, plan_revision) DO NOTHING",
            rusqlite::params![
                workflow_id,
                plan_revision,
                planner_id,
                planner_revision,
                planner_tokens as i64,
                microunits_reserved as i64,
                latency_ms as i64,
                cost_microusd.map(|c| c as i64),
                generation_id
            ],
        )?;
        Ok(())
    }

    /// Chamada ao planejador registrada (None = não houve).
    pub fn planner_call(
        &self,
        workflow_id: &str,
        plan_revision: u32,
    ) -> Result<Option<StoredPlannerCall>> {
        let row: Option<StoredPlannerCall> = self
            .conn
            .query_row(
                "SELECT planner_id, planner_revision, planner_tokens, microunits_reserved,
                        latency_ms, cost_microusd, generation_id
                 FROM planner_calls WHERE workflow_id = ?1 AND plan_revision = ?2",
                rusqlite::params![workflow_id, plan_revision],
                |r| {
                    Ok(StoredPlannerCall {
                        planner_id: r.get(0)?,
                        planner_revision: r.get(1)?,
                        planner_tokens: r.get::<_, i64>(2)? as u64,
                        microunits_reserved: r.get::<_, i64>(3)? as u64,
                        latency_ms: r.get::<_, i64>(4)? as u64,
                        cost_microusd: r.get::<_, Option<i64>>(5)?.map(|c| c as u64),
                        generation_id: r.get(6)?,
                    })
                },
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(JournalError::from(other)),
            })?;
        Ok(row)
    }

    /// Fixa o gate de aprovação na admissão (imutável por workflow).
    pub fn set_approval_gate(
        &self,
        workflow_id: &str,
        plan_revision: u32,
        gate: &str,
        state: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO approvals(workflow_id, plan_revision, gate, state, decided_ns)
             VALUES (?1, ?2, ?3, ?4, NULL)
             ON CONFLICT(workflow_id) DO NOTHING",
            rusqlite::params![workflow_id, plan_revision, gate, state],
        )?;
        Ok(())
    }

    /// Estado do gate de aprovação (None = workflow sem gate registrado).
    pub fn approval_state(&self, workflow_id: &str) -> Result<Option<String>> {
        let row: Option<String> = self
            .conn
            .query_row(
                "SELECT state FROM approvals WHERE workflow_id = ?1",
                [workflow_id],
                |r| r.get(0),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(JournalError::from(other)),
            })?;
        Ok(row)
    }

    /// Aprova um workflow em `plan_only` (pending -> approved). Devolve
    /// `false` quando não havia gate pendente (nada muda).
    pub fn approve(&self, workflow_id: &str) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE approvals SET state = 'approved', decided_ns = 1
             WHERE workflow_id = ?1 AND state = 'pending'",
            [workflow_id],
        )?;
        Ok(n > 0)
    }

    /// decision_id da decisão EFETIVA do workflow (reidratada no recovery
    /// para preencher effective_decision_id no Plan/State — B3.6).
    pub fn decision_id_for(&self, workflow_id: &str) -> Result<Option<String>> {
        let row: Option<String> = self
            .conn
            .query_row(
                "SELECT decision_id FROM decisions WHERE workflow_id = ?1",
                [workflow_id],
                |r| r.get(0),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(JournalError::from(other)),
            })?;
        Ok(row)
    }

    /// Intents admitidas (rehidratação pós-restart).
    pub fn stored_intents(&self) -> Result<Vec<StoredIntent>> {
        let mut stmt = self.conn.prepare(
            "SELECT workflow_id, request_id, prompt, created_at_ns, deadline_ns, max_tokens,
                    max_cost_microunits, intent_revision, questions_revision, policy_revision,
                    capability_catalog_revision, checkpoint_revision FROM intents",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(StoredIntent {
                workflow_id: r.get(0)?,
                request_id: r.get(1)?,
                prompt: r.get(2)?,
                created_at_ns: r.get::<_, i64>(3)? as u64,
                deadline_ns: r.get::<_, i64>(4)? as u64,
                max_tokens: r.get::<_, i64>(5)? as u64,
                max_cost_microunits: r.get::<_, i64>(6)? as u64,
                intent_revision: r.get::<_, i64>(7)? as u32,
                questions_revision: r.get::<_, i64>(8)? as u32,
                policy_revision: r.get::<_, i64>(9)? as u32,
                capability_catalog_revision: r.get::<_, i64>(10)? as u32,
                checkpoint_revision: r.get(11)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Estado da tentativa (recovery).
    pub fn attempt_state(&self, workflow_id: &str, node_id: &str, attempt: u32) -> Result<String> {
        Ok(self.conn.query_row(
            "SELECT state FROM attempts WHERE workflow_id = ?1 AND node_id = ?2 AND attempt = ?3",
            rusqlite::params![workflow_id, node_id, attempt],
            |r| r.get(0),
        )?)
    }

    /// Marca tentativa IN_DOUBT (efeito externo incerto — não reexecutar
    /// automaticamente; M5-04).
    pub fn mark_in_doubt(&self, task_id: &str) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE attempts SET state = 'in_doubt' WHERE task_id = ?1",
            [task_id],
        )?;
        anyhow_ok(n)
    }

    /// Tentativas IN_DOUBT pendentes (reconciliação manual/humano no gate).
    pub fn in_doubt_attempts(&self) -> Result<Vec<(String, String, u32, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT workflow_id, node_id, attempt, task_id FROM attempts WHERE state = 'in_doubt'",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u32, r.get(3)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Append no outbox na MESMA transação de uma mudança de estado.
    pub fn outbox_append(
        &self,
        tx_step: &dyn Fn(&rusqlite::Transaction<'_>) -> Result<()>,
        workflow_id: &str,
        kind: &str,
        payload: &str,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx_step(&tx)?;
        tx.execute(
            "INSERT INTO outbox(workflow_id, kind, payload, created_ns) VALUES (?1, ?2, ?3, 0)",
            rusqlite::params![workflow_id, kind, payload],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Entradas do outbox ainda não publicadas (FIX10):
    /// `(seq, workflow_id, kind, payload)` em ordem de inserção.
    ///
    /// Existe para o drain ASSÍNCRONO do runtime: a publicação sai do
    /// journal (at-least-once) e só depois a entrada é marcada.
    pub fn outbox_pending(&self) -> Result<Vec<(i64, String, String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, workflow_id, kind, payload FROM outbox
             WHERE published_ns IS NULL ORDER BY seq",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Marca uma entrada do outbox como publicada (FIX10). A marcação só
    /// acontece DEPOIS do publish externo ter retornado Ok.
    pub fn outbox_mark_published(&self, seq: i64) -> Result<()> {
        self.conn
            .execute("UPDATE outbox SET published_ns = 1 WHERE seq = ?1", [seq])?;
        Ok(())
    }

    /// Marca como publicadas TODAS as entradas `kind` pendentes de um
    /// workflow (FIX10): uma projeção de estado mais recente SUPERSEDE as
    /// anteriores, então publicar de novo seria tráfego redundante.
    pub fn outbox_supersede(&self, workflow_id: &str, kind: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE outbox SET published_ns = 1
             WHERE workflow_id = ?1 AND kind = ?2 AND published_ns IS NULL",
            rusqlite::params![workflow_id, kind],
        )?)
    }

    /// Drena o outbox pendente (publicação for a tx; marca published).
    pub fn outbox_drain(&self, mut publish: impl FnMut(&str, &str) -> Result<()>) -> Result<usize> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, kind, payload FROM outbox WHERE published_ns IS NULL ORDER BY seq",
        )?;
        let entries: Vec<(i64, String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut published = 0;
        for (seq, kind, payload) in entries {
            publish(&kind, &payload)?;
            self.conn
                .execute("UPDATE outbox SET published_ns = 1 WHERE seq = ?1", [seq])?;
            published += 1;
        }
        Ok(published)
    }

    /// Estado do orçamento (observabilidade/limite).
    pub fn budget_status(&self, workflow_id: &str) -> Result<(u64, u64, u64)> {
        let r = self.conn.query_row(
            "SELECT budget_microunits, budget_reserved, budget_consumed FROM workflows WHERE workflow_id = ?1",
            [workflow_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)? as u64,
                    r.get::<_, i64>(1)? as u64,
                    r.get::<_, i64>(2)? as u64,
                ))
            },
        )?;
        Ok(r)
    }
}

impl Journal {
    /// FIX13: persiste um chunk de `TaskOutput` (idempotente por
    /// `(workflow, nó, tentativa, seq)`): reentrega do DDS não duplica.
    pub fn append_chunk(
        &self,
        workflow_id: &str,
        node_id: &str,
        attempt: u32,
        chunk: &dds_contract::generated::dds_llm_orchestrator::TaskOutput,
    ) -> Result<()> {
        self.append_chunks(std::iter::once((workflow_id, node_id, attempt, chunk)))
    }

    /// FIX13 + P2 (review de 2026-12-18): persiste vários chunks numa
    /// transação só — o commit é o que custa. Medido em 2026-12-20 (release,
    /// SSD local, `synchronous=NORMAL`): 1 INSERT em autocommit fica em p50
    /// 257 µs / p99 894 µs; dentro de uma transação, 7 µs por linha mais um
    /// commit por lote. Idempotente pelo mesmo conflito de [`Self::append_chunk`].
    ///
    /// Com uma transação já aberta nesta conexão, as linhas entram nela.
    pub fn append_chunks<'a, I>(&self, rows: I) -> Result<()>
    where
        I: IntoIterator<
            Item = (
                &'a str,
                &'a str,
                u32,
                &'a dds_contract::generated::dds_llm_orchestrator::TaskOutput,
            ),
        >,
    {
        use std::ops::Deref;
        let tx = if self.conn.is_autocommit() {
            Some(self.conn.unchecked_transaction()?)
        } else {
            None
        };
        let conn = tx.as_ref().map_or(&self.conn, Deref::deref);
        {
            let mut stmt = conn.prepare_cached(
                "INSERT INTO artifact_chunks(workflow_id, node_id, attempt, seq_num, content,
                                    is_final, agent_id, token_count, emitted_at_ns)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(workflow_id, node_id, attempt, seq_num) DO NOTHING",
            )?;
            for (workflow_id, node_id, attempt, chunk) in rows {
                stmt.execute(rusqlite::params![
                    workflow_id,
                    node_id,
                    attempt,
                    chunk.seq_num,
                    chunk.content,
                    i64::from(chunk.is_final),
                    chunk.agent_id,
                    chunk.token_count as i64,
                    chunk.emitted_at_ns as i64,
                ])?;
            }
        }
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(())
    }

    /// Chunks persistidos de uma tentativa, em ordem de `seq_num`.
    pub fn chunks_for(
        &self,
        workflow_id: &str,
        node_id: &str,
        attempt: u32,
    ) -> Result<Vec<dds_contract::generated::dds_llm_orchestrator::TaskOutput>> {
        let mut stmt = self.conn.prepare(
            "SELECT seq_num, content, is_final, agent_id, token_count, emitted_at_ns
             FROM artifact_chunks
             WHERE workflow_id = ?1 AND node_id = ?2 AND attempt = ?3
             ORDER BY seq_num",
        )?;
        let rows = stmt.query_map(rusqlite::params![workflow_id, node_id, attempt], |r| {
            Ok(dds_contract::generated::dds_llm_orchestrator::TaskOutput {
                task_id: String::new(),
                seq_num: r.get::<_, i64>(0)? as u32,
                content: r.get(1)?,
                is_final: r.get::<_, i64>(2)? != 0,
                finish_reason: 0,
                agent_id: r.get(3)?,
                token_count: r.get::<_, i64>(4)? as u32,
                emitted_at_ns: r.get::<_, i64>(5)? as u64,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

fn anyhow_ok(_n: usize) -> Result<()> {
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmitOutcome {
    Admitted,
    Replay,
    Conflict,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ReserveOutcome {
    Reserved {
        tokens: u64,
        microunits: u64,
    },
    /// Replay da MESMA chave antes da liberação: usa a reserva existente.
    Replayed {
        tokens: u64,
    },
    /// Já consumida: o chamador NÃO re-executa o trabalho cobrado.
    AlreadyConsumed,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("wf-journal-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn admit_is_idempotent_and_conflict_typed() {
        let dir = tmp("admit");
        let j = Journal::open(&dir).unwrap();
        let out = j
            .admit_workflow(
                "wf", "req", "dec", "hash-a", "accept", 1000, 100, "prompt", 1, 9, 1, 1, 1, 1, "",
            )
            .unwrap();
        assert_eq!(out, AdmitOutcome::Admitted);
        // replay igual
        assert_eq!(
            j.admit_workflow(
                "wf", "req", "dec", "hash-a", "accept", 1000, 100, "prompt", 1, 9, 1, 1, 1, 1, ""
            )
            .unwrap(),
            AdmitOutcome::Replay
        );
        // payload diferente = conflito
        assert_eq!(
            j.admit_workflow(
                "wf", "req", "dec2", "hash-b", "accept", 1000, 100, "prompt", 1, 9, 1, 1, 1, 1, ""
            )
            .unwrap(),
            AdmitOutcome::Conflict
        );
        drop(j);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reopen_after_drop_keeps_decisions_and_lock_is_reusable() {
        let dir = tmp("reopen");
        {
            let j = Journal::open(&dir).unwrap();
            j.admit_workflow(
                "wf", "r", "d", "h", "accept", 500, 50, "prompt", 1, 9, 1, 1, 1, 1, "",
            )
            .unwrap();
            // segunda instância WHILE lock ativo → AlreadyLocked
            assert!(matches!(
                Journal::open(&dir),
                Err(JournalError::AlreadyLocked(_))
            ));
        } // drop libera o lock
        let j2 = Journal::open(&dir).unwrap();
        assert_eq!(
            j2.admit_workflow(
                "wf", "r", "d", "h", "accept", 500, 50, "prompt", 1, 9, 1, 1, 1, 1, ""
            )
            .unwrap(),
            AdmitOutcome::Replay,
            "crash/restart conserva a decisão aceita"
        );
        drop(j2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn orphan_lock_of_dead_process_is_reclaimed() {
        let dir = tmp("orphan");
        std::fs::create_dir_all(&dir).unwrap();
        // PID certamente morto (init não é nosso processo; usa pid enorme)
        std::fs::write(dir.join("engine.lock"), "99999999").unwrap();
        let j =
            Journal::open(&dir).unwrap_or_else(|e| panic!("lock órfão deveria ser reciclado: {e}"));
        drop(j);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reserve_is_transactional_and_replay_safe() {
        let dir = tmp("reserve");
        let j = Journal::open(&dir).unwrap();
        j.admit_workflow(
            "wf", "r", "d", "h", "accept", 1000, 100, "prompt", 1, 9, 1, 1, 1, 1, "",
        )
        .unwrap();

        let r1 = j.reserve("wf", "call-1", "planner", 50, 400).unwrap();
        assert!(matches!(
            r1,
            ReserveOutcome::Reserved {
                microunits: 400,
                ..
            }
        ));
        // REPLAY da mesma chave: não duplica (mesma reserva)
        assert!(matches!(
            j.reserve("wf", "call-1", "planner", 50, 400).unwrap(),
            ReserveOutcome::Replayed { tokens: 50 }
        ));
        assert_eq!(j.budget_status("wf").unwrap(), (1000, 400, 0));

        // acima do teto → InsufficientBudget (600 disponível, pede 700)
        assert!(matches!(
            j.reserve("wf", "call-2", "attempt:a:1", 10, 700),
            Err(JournalError::InsufficientBudget { .. })
        ));
        // nada foi reservado a mais na falha
        assert_eq!(j.budget_status("wf").unwrap(), (1000, 400, 0));
        drop(j);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn uncertain_consumption_charges_full_reservation() {
        let dir = tmp("uncertain");
        let j = Journal::open(&dir).unwrap();
        j.admit_workflow(
            "wf", "r", "d", "h", "accept", 1000, 100, "prompt", 1, 9, 1, 1, 1, 1, "",
        )
        .unwrap();
        j.reserve("wf", "call-9", "attempt:x:1", 80, 300).unwrap();
        // timeout/crash: consumo incerto → reserva INTEGRAL cobrada
        j.release_reservation("call-9", None).unwrap();
        let (total, reserved, consumed) = j.budget_status("wf").unwrap();
        assert_eq!((total, reserved, consumed), (1000, 0, 300));
        // medido: só o medido é cobrado, o resto volta
        j.reserve("wf", "call-10", "attempt:y:1", 80, 300).unwrap();
        j.release_reservation("call-10", Some(120)).unwrap();
        assert_eq!(j.budget_status("wf").unwrap(), (1000, 0, 420));
        drop(j);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn outbox_is_atomic_with_state_and_replay_publishes_pending_only() {
        let dir = tmp("outbox");
        let j = Journal::open(&dir).unwrap();
        j.admit_workflow(
            "wf", "r", "d", "h", "accept", 1000, 100, "prompt", 1, 9, 1, 1, 1, 1, "",
        )
        .unwrap();
        j.outbox_append(
            &|tx| {
                tx.execute(
                    "UPDATE workflows SET status = 'running' WHERE workflow_id = 'wf'",
                    [],
                )?;
                Ok(())
            },
            "wf",
            "publish_state",
            "{\"s\":\"running\"}",
        )
        .unwrap();
        let status: String = j
            .conn
            .query_row(
                "SELECT status FROM workflows WHERE workflow_id = 'wf'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(status, "running", "estado e outbox na MESMA transação");

        let mut seen = Vec::new();
        let n = j
            .outbox_drain(|kind, payload| {
                seen.push((kind.to_string(), payload.to_string()));
                Ok(())
            })
            .unwrap();
        assert_eq!(n, 1);
        // replay do drain: nada pendente
        let n2 = j
            .outbox_drain(|_, _| panic!("nada deveria estar pendente"))
            .unwrap();
        assert_eq!(n2, 0);
        drop(j);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn in_doubt_attempts_survive_restart_and_are_listed() {
        let dir = tmp("indoubt");
        {
            let j = Journal::open(&dir).unwrap();
            j.admit_workflow(
                "wf", "r", "d", "h", "accept", 1000, 100, "prompt", 1, 9, 1, 1, 1, 1, "",
            )
            .unwrap();
            j.record_attempt("wf", "n1", 1, "laya1-abc", "in_flight")
                .unwrap();
            j.mark_in_doubt("laya1-abc").unwrap();
        }
        let j2 = Journal::open(&dir).unwrap();
        let pend = j2.in_doubt_attempts().unwrap();
        assert_eq!(pend.len(), 1);
        assert_eq!(pend[0].3, "laya1-abc");
        drop(j2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plan_round_trip_keeps_hash_and_is_write_once() {
        let dir = tmp("plans");
        let j = Journal::open(&dir).unwrap();
        assert!(
            j.load_plan_entry("wf", 1).unwrap().is_none(),
            "sem plano persistido = None (recovery falha fechado)"
        );
        j.save_plan("wf", 1, "hash-1", r#"{"nodes":[]}"#).unwrap();
        let p = j.load_plan_entry("wf", 1).unwrap().expect("plano");
        assert_eq!(p.plan_hash, "hash-1");
        assert_eq!(p.plan_json, r#"{"nodes":[]}"#);
        // segunda escrita da MESMA revisão não sobrescreve (plano é imutável)
        j.save_plan("wf", 1, "hash-2", r#"{"nodes":["x"]}"#)
            .unwrap();
        let p2 = j.load_plan_entry("wf", 1).unwrap().expect("plano");
        assert_eq!(p2.plan_hash, "hash-1", "revisão de plano é imutável");
        drop(j);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decision_id_is_rehydratable_after_restart() {
        let dir = tmp("decid");
        {
            let j = Journal::open(&dir).unwrap();
            j.admit_workflow(
                "wf", "r", "dec-42", "h", "accept", 500, 50, "prompt", 1, 9, 1, 1, 1, 1, "",
            )
            .unwrap();
        }
        let j2 = Journal::open(&dir).unwrap();
        assert_eq!(j2.decision_id_for("wf").unwrap().as_deref(), Some("dec-42"));
        assert!(j2.decision_id_for("inexistente").unwrap().is_none());
        drop(j2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn state_revisions_are_monotonic_across_restart() {
        let dir = tmp("staterev");
        {
            let j = Journal::open(&dir).unwrap();
            assert_eq!(j.next_state_revision("wf").unwrap(), 1);
            assert_eq!(j.next_state_revision("wf").unwrap(), 2);
        }
        let j2 = Journal::open(&dir).unwrap();
        assert_eq!(
            j2.next_state_revision("wf").unwrap(),
            3,
            "restart não reutiliza revisão já publicada"
        );
        assert_eq!(j2.next_state_revision("outro").unwrap(), 1);
        drop(j2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn artifacts_are_immutable_and_queryable() {
        let dir = tmp("artifacts");
        let j = Journal::open(&dir).unwrap();
        assert!(j.artifact("wf", "audit", "findings").unwrap().is_none());
        j.save_artifact("wf", "audit", "findings", "h1", "conteudo", "laya1-a")
            .unwrap();
        // replay da mesma chave não sobrescreve
        j.save_artifact("wf", "audit", "findings", "h2", "outro", "laya1-b")
            .unwrap();
        let a = j
            .artifact("wf", "audit", "findings")
            .unwrap()
            .expect("artefato");
        assert_eq!(a.content_hash, "h1");
        assert_eq!(a.content, "conteudo");
        assert_eq!(a.byte_count, 8);
        assert_eq!(a.source_task_id, "laya1-a");
        j.save_artifact("wf", "report", "report", "h3", "x", "laya1-c")
            .unwrap();
        assert_eq!(j.artifacts_for_workflow("wf").unwrap().len(), 2);
        assert!(j.artifacts_for_workflow("outro").unwrap().is_empty());
        drop(j);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn approval_gate_is_fixed_at_admission_and_approvable_once() {
        let dir = tmp("approvals");
        let j = Journal::open(&dir).unwrap();
        assert!(j.approval_state("wf").unwrap().is_none());
        j.set_approval_gate("wf", 1, "plan_only", "pending")
            .unwrap();
        // replay na admissão não rebaixa um gate já aprovado
        j.set_approval_gate("wf", 1, "plan_only", "pending")
            .unwrap();
        assert_eq!(j.approval_state("wf").unwrap().as_deref(), Some("pending"));
        assert!(j.approve("wf").unwrap(), "pending -> approved");
        assert_eq!(j.approval_state("wf").unwrap().as_deref(), Some("approved"));
        assert!(!j.approve("wf").unwrap(), "segunda aprovação não muda nada");
        j.set_approval_gate("wf", 1, "plan_only", "pending")
            .unwrap();
        assert_eq!(
            j.approval_state("wf").unwrap().as_deref(),
            Some("approved"),
            "gate é imutável após a admissão"
        );
        drop(j);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn planner_call_is_recorded_once_per_plan_revision() {
        let dir = tmp("plannercall");
        let j = Journal::open(&dir).unwrap();
        assert!(j.planner_call("wf", 1).unwrap().is_none());
        j.record_planner_call("wf", 1, "luna", "v2", 120, 500, 42, Some(300), "gen-1")
            .unwrap();
        // replay da mesma revisão não duplica
        j.record_planner_call("wf", 1, "luna", "v2", 999, 999, 999, None, "gen-2")
            .unwrap();
        let c = j.planner_call("wf", 1).unwrap().expect("chamada");
        assert_eq!(c.planner_tokens, 120);
        assert_eq!(c.microunits_reserved, 500);
        assert_eq!(c.latency_ms, 42);
        assert_eq!(c.cost_microusd, Some(300));
        assert_eq!(c.generation_id, "gen-1");
        drop(j);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupted_db_fails_closed() {
        let dir = tmp("corrupt");
        std::fs::create_dir_all(&dir).unwrap();
        // arquivo DB que não é sqlite
        std::fs::write(dir.join("engine.db"), b"isto nao e sqlite").unwrap();
        assert!(matches!(
            Journal::open(&dir),
            Err(JournalError::Sqlite(_)) | Err(JournalError::Corrupted(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P2 (review de 2026-12-18): um lote entra numa transação só e é
    /// idempotente como `append_chunk` — a reentrega não duplica.
    #[test]
    fn artifact_chunk_batch_is_idempotent() {
        use dds_contract::generated::dds_llm_orchestrator::TaskOutput;
        let dir = tmp("chunks-batch");
        let j = Journal::open(&dir).unwrap();
        let chunk = |seq: u32, content: &str| TaskOutput {
            task_id: "laya1-x".into(),
            seq_num: seq,
            content: content.into(),
            is_final: seq == 2,
            finish_reason: 0,
            agent_id: "agent-01".into(),
            token_count: 3,
            emitted_at_ns: u64::from(seq),
        };
        let (a, c, y) = (chunk(0, "A"), chunk(2, "C"), chunk(0, "Y"));
        let rows = [("wf", "a", 1, &c), ("wf", "a", 1, &a), ("wf", "b", 1, &y)];
        j.append_chunks(rows).unwrap();
        // Reentrega do lote inteiro e de um chunk isolado, pelo outro caminho.
        j.append_chunks(rows).unwrap();
        j.append_chunk("wf", "a", 1, &a).unwrap();
        let got = j.chunks_for("wf", "a", 1).unwrap();
        assert_eq!(
            got.iter().map(|c| c.seq_num).collect::<Vec<_>>(),
            vec![0, 2],
            "reentrega não duplica; ordem por seq_num"
        );
        assert_eq!(j.chunks_for("wf", "b", 1).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// FIX13: os chunks persistidos são idempotentes por
    /// `(workflow, nó, tentativa, seq)` e voltam em ordem de `seq_num`;
    /// tentativas diferentes não se misturam.
    #[test]
    fn artifact_chunks_are_idempotent_ordered_and_per_attempt() {
        use dds_contract::generated::dds_llm_orchestrator::TaskOutput;
        let dir = tmp("chunks");
        let j = Journal::open(&dir).unwrap();
        let chunk = |seq: u32, content: &str, is_final: bool| TaskOutput {
            task_id: "laya1-x".into(),
            seq_num: seq,
            content: content.into(),
            is_final,
            finish_reason: if is_final { 1 } else { 0 },
            agent_id: "agent-01".into(),
            token_count: 3,
            emitted_at_ns: u64::from(seq),
        };
        // inseridos fora de ordem e com reentrega
        j.append_chunk("wf", "a", 1, &chunk(2, "C", true)).unwrap();
        j.append_chunk("wf", "a", 1, &chunk(0, "A", false)).unwrap();
        j.append_chunk("wf", "a", 1, &chunk(1, "B", false)).unwrap();
        j.append_chunk("wf", "a", 1, &chunk(1, "B", false)).unwrap();
        // outra tentativa e outro nó ficam separados
        j.append_chunk("wf", "a", 2, &chunk(0, "X", true)).unwrap();
        j.append_chunk("wf", "b", 1, &chunk(0, "Y", true)).unwrap();

        let got = j.chunks_for("wf", "a", 1).unwrap();
        assert_eq!(got.len(), 3, "reentrega não duplica");
        assert_eq!(
            got.iter().map(|c| c.seq_num).collect::<Vec<_>>(),
            vec![0, 1, 2],
            "ordem por seq_num"
        );
        assert_eq!(
            got.iter().map(|c| c.content.as_str()).collect::<String>(),
            "ABC"
        );
        assert!(got[2].is_final);
        assert_eq!(got[0].agent_id, "agent-01");
        assert_eq!(j.chunks_for("wf", "a", 2).unwrap().len(), 1);
        assert_eq!(j.chunks_for("wf", "b", 1).unwrap().len(), 1);
        assert!(j.chunks_for("wf", "a", 3).unwrap().is_empty());
        drop(j);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// FIX10: publicar a projeção de estado SUPERSEDE as entradas
    /// `publish_state` pendentes do workflow — e não as de outro kind.
    #[test]
    fn supersede_marks_only_the_given_kind_of_the_workflow() {
        let dir = tmp("supersede");
        let j = Journal::open(&dir).unwrap();
        j.admit_workflow(
            "wf", "r", "d", "h", "accept", 1000, 100, "prompt", 1, 9, 1, 1, 1, 1, "",
        )
        .unwrap();
        j.outbox_append(&|_| Ok(()), "wf", "publish_state", "{\"a\":1}")
            .unwrap();
        j.outbox_append(&|_| Ok(()), "wf", "publish_state", "{\"b\":2}")
            .unwrap();
        j.outbox_append(&|_| Ok(()), "wf", "publish_task", "{\"task_id\":\"t\"}")
            .unwrap();
        j.outbox_append(&|_| Ok(()), "outro", "publish_state", "{}")
            .unwrap();

        let n = j.outbox_supersede("wf", "publish_state").unwrap();
        assert_eq!(n, 2, "as duas entradas de estado do workflow");
        let pending = j.outbox_pending().unwrap();
        assert_eq!(pending.len(), 2, "task e outro workflow seguem pendentes");
        assert!(pending.iter().all(|(seq, _, _, _)| *seq > 2));
        // idempotente: nada mais a marcar
        assert_eq!(j.outbox_supersede("wf", "publish_state").unwrap(), 0);
        drop(j);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// FIX10: o drain assíncrono lê as entradas pendentes em ordem de
    /// inserção e só marca depois do publish externo; `outbox_drain`
    /// (síncrono) continua publicando apenas o que segue pendente.
    #[test]
    fn outbox_pending_is_ordered_and_mark_published_is_idempotent() {
        let dir = tmp("outboxpending");
        let j = Journal::open(&dir).unwrap();
        j.admit_workflow(
            "wf", "r", "d", "h", "accept", 1000, 100, "prompt", 1, 9, 1, 1, 1, 1, "",
        )
        .unwrap();
        for payload in [
            r#"{"node":"a","status":"done"}"#,
            r#"{"node":"b","retry":2}""#,
        ] {
            j.outbox_append(&|_| Ok(()), "wf", "publish_state", payload)
                .unwrap();
        }
        j.outbox_append(
            &|_| Ok(()),
            "wf",
            "publish_task",
            r#"{"task_id":"laya1-x","node":"a","attempt":1}"#,
        )
        .unwrap();

        let pending = j.outbox_pending().unwrap();
        assert_eq!(pending.len(), 3);
        assert_eq!(pending[0].2, "publish_state");
        assert_eq!(pending[2].2, "publish_task");
        assert_eq!(pending[0].1, "wf", "workflow_id acompanha a entrada");
        assert!(
            pending[0].0 < pending[1].0 && pending[1].0 < pending[2].0,
            "ordem de inserção preservada"
        );

        // marcar a primeira: sai da lista; as demais seguem pendentes
        j.outbox_mark_published(pending[0].0).unwrap();
        let after = j.outbox_pending().unwrap();
        assert_eq!(after.len(), 2);
        assert_eq!(after[0].0, pending[1].0);
        // idempotente: marcar de novo não altera nada
        j.outbox_mark_published(pending[0].0).unwrap();
        assert_eq!(j.outbox_pending().unwrap().len(), 2);

        // kind desconhecido continua pendente (nada é marcado em silêncio)
        j.outbox_append(&|_| Ok(()), "wf", "publish_unknown", "{}")
            .unwrap();
        assert_eq!(j.outbox_pending().unwrap().len(), 3);

        // o drain síncrono só publica o que ainda está pendente
        let mut seen = Vec::new();
        let n = j
            .outbox_drain(|kind, payload| {
                seen.push((kind.to_string(), payload.to_string()));
                Ok(())
            })
            .unwrap();
        assert_eq!(n, 3);
        assert_eq!(seen[0].1, pending[1].3, "payload preservado no round-trip");
        assert!(j.outbox_pending().unwrap().is_empty());
        drop(j);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M6 — lado FILHO do teste entre processos: só age quando a variável
    /// `TESE_JOURNAL_CHILD_DIR` está presente (o pai a define ao lançar o
    /// subprocesso); na execução normal é um no-op.
    #[test]
    fn lock_is_held_across_processes() {
        let Some(dir) = std::env::var_os("TESE_JOURNAL_CHILD_DIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let journal = Journal::open(&dir).expect("filho abre o journal");
        std::fs::write(dir.join("holder.ready"), "ok").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1_500));
        drop(journal);
    }

    /// M6 — o lock de instância vale entre PROCESSOS (não só entre handles
    /// do mesmo processo), inclusive no Windows: enquanto o filho segura o
    /// journal, o pai recebe `AlreadyLocked`; depois que o filho sai, o pai
    /// abre normalmente (o SO libera o lock com o handle).
    #[test]
    fn second_process_cannot_open_a_locked_journal() {
        let dir = tmp("crossproc");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = std::env::current_exe().unwrap();
        let mut child = std::process::Command::new(exe)
            .args([
                "--exact",
                "journal::tests::lock_is_held_across_processes",
                "--test-threads=1",
            ])
            .env("TESE_JOURNAL_CHILD_DIR", &dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("lancar o processo filho");

        let ready = dir.join("holder.ready");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !ready.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "o filho nao sinalizou que segura o lock"
            );
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(
            matches!(Journal::open(&dir), Err(JournalError::AlreadyLocked(_))),
            "segundo processo NAO pode abrir com o lock ocupado"
        );

        let status = child.wait().expect("filho terminou");
        assert!(status.success(), "o filho terminou com erro: {status:?}");

        let journal = Journal::open(&dir).expect("lock liberado apos o filho sair");
        drop(journal);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
