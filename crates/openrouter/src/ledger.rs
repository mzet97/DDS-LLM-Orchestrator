//! Ledger financeiro da campanha (REQ-FINOPS-001..004).
//!
//! SQLite transacional, um arquivo por campanha, no MESMO host dos processos.
//! **Proibido** SQLite compartilhado em rede. Valores monetários em inteiros de
//! micro-USD (nunca ponto flutuante).
//!
//! Invariante (REQ-FINOPS-002):
//!
//! ```text
//! confirmed_spend + outstanding_reservations <= authorized_campaign_budget
//! ```
//!
//! Fail-closed (REQ-FINOPS-004): qualquer erro bloqueia a chamada. Custo
//! desconhecido (REQ-FINOPS-003) **não** vira zero: a reserva permanece em
//! estado `unknown` e não é liberada sem evidência.

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Erros do ledger — todos fail-closed.
#[derive(Debug, thiserror::Error)]
pub enum LedgerError {
    #[error("ledger indisponivel: {0}")]
    Unavailable(String),
    #[error("campanha ausente: {0}")]
    UnknownCampaign(String),
    #[error("autorizacao ausente para o perfil {0}")]
    MissingAuthorization(String),
    #[error("reserva ausente: {0}")]
    UnknownReservation(String),
    #[error(
        "orcamento insuficiente: confirmado {confirmed} + reservado {outstanding} + pedido \
         {requested} > autorizado {authorized}"
    )]
    BudgetExceeded {
        authorized: u64,
        confirmed: u64,
        outstanding: u64,
        requested: u64,
    },
    #[error("reserva em estado {0}: liberacao exige evidencia")]
    InvalidState(String),
    #[error("campanha {0} com incidente financeiro aberto: novas admissoes bloqueadas")]
    IncidentOpen(String),
    #[error("erro de persistencia: {0}")]
    Sql(String),
}

fn sql<E: std::fmt::Display>(e: E) -> LedgerError {
    LedgerError::Sql(e.to_string())
}

/// Registro de uma chamada reconciliada.
#[derive(Debug, Clone, Default)]
pub struct CallRecord {
    pub framework: String,
    pub requested_model: Option<String>,
    pub resolved_model: Option<String>,
    pub provider: Option<String>,
    pub endpoint: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    pub cost_micro_usd: Option<u64>,
    /// `known` | `unknown` | `estimated`
    pub cost_status: String,
    pub retry_index: Option<u32>,
    pub started_at_ns: Option<u64>,
    pub ended_at_ns: Option<u64>,
    pub status: Option<String>,
    pub error_class: Option<String>,
}

/// Fotografia do estado financeiro de uma campanha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerStatus {
    pub authorized_micro_usd: u64,
    pub confirmed_micro_usd: u64,
    pub outstanding_micro_usd: u64,
    pub unknown_reservations: u64,
}

impl LedgerStatus {
    pub fn remaining_micro_usd(&self) -> u64 {
        self.authorized_micro_usd
            .saturating_sub(self.confirmed_micro_usd)
            .saturating_sub(self.outstanding_micro_usd)
    }
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn new_reservation_id() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("res-{now}-{}-{n}", std::process::id())
}

/// Ledger SQLite da campanha.
pub struct Ledger {
    conn: Connection,
}

impl std::fmt::Debug for Ledger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ledger { .. }")
    }
}

impl Ledger {
    /// Abre (ou cria) o ledger. `busy_timeout` cobre contenção entre processos
    /// do mesmo host; a reserva usa `BEGIN IMMEDIATE` para serializar.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, LedgerError> {
        let conn =
            Connection::open(path.as_ref()).map_err(|e| LedgerError::Unavailable(e.to_string()))?;
        conn.busy_timeout(std::time::Duration::from_secs(10))
            .map_err(sql)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA foreign_keys=ON;
             CREATE TABLE IF NOT EXISTS campaigns (
               campaign_id TEXT PRIMARY KEY,
               authorized_micro_usd INTEGER NOT NULL,
               created_at_ns INTEGER NOT NULL,
               revision INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS authorizations (
               authorization_id TEXT PRIMARY KEY,
               campaign_id TEXT NOT NULL REFERENCES campaigns(campaign_id),
               profile TEXT NOT NULL,
               granted_micro_usd INTEGER NOT NULL,
               granted_by TEXT NOT NULL,
               granted_at_ns INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS reservations (
               reservation_id TEXT PRIMARY KEY,
               campaign_id TEXT NOT NULL REFERENCES campaigns(campaign_id),
               profile TEXT NOT NULL,
               process_id TEXT NOT NULL,
               holder TEXT NOT NULL,
               reserved_micro_usd INTEGER NOT NULL,
               state TEXT NOT NULL,
               created_at_ns INTEGER NOT NULL,
               settled_at_ns INTEGER,
               evidence TEXT
             );
             CREATE TABLE IF NOT EXISTS incidents (
               incident_id TEXT PRIMARY KEY,
               campaign_id TEXT NOT NULL REFERENCES campaigns(campaign_id),
               reservation_id TEXT,
               kind TEXT NOT NULL,
               detail TEXT,
               created_at_ns INTEGER NOT NULL,
               resolved_at_ns INTEGER,
               evidence TEXT
             );
             CREATE TABLE IF NOT EXISTS calls (
               call_id TEXT PRIMARY KEY,
               reservation_id TEXT REFERENCES reservations(reservation_id),
               framework TEXT NOT NULL,
               requested_model TEXT,
               resolved_model TEXT,
               provider TEXT,
               endpoint TEXT,
               input_tokens INTEGER,
               output_tokens INTEGER,
               reasoning_tokens INTEGER,
               cached_tokens INTEGER,
               cost_micro_usd INTEGER,
               cost_status TEXT NOT NULL,
               retry_index INTEGER,
               started_at_ns INTEGER,
               ended_at_ns INTEGER,
               status TEXT,
               error_class TEXT
             );",
        )
        .map_err(sql)?;
        Ok(Self { conn })
    }

    fn now_ns() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
    }

    /// Cria a campanha com o teto autorizado (micro-USD).
    pub fn create_campaign(
        &mut self,
        campaign_id: &str,
        authorized_micro_usd: u64,
    ) -> Result<(), LedgerError> {
        self.conn
            .execute(
                "INSERT INTO campaigns(campaign_id, authorized_micro_usd, created_at_ns, revision)
                 VALUES (?1, ?2, ?3, 1)
                 ON CONFLICT(campaign_id) DO NOTHING",
                params![
                    campaign_id,
                    i64::try_from(authorized_micro_usd).map_err(sql)?,
                    i64::try_from(Self::now_ns()).map_err(sql)?
                ],
            )
            .map_err(sql)?;
        Ok(())
    }

    /// Autoriza um perfil com um teto próprio (sub-orçamento).
    pub fn authorize(
        &mut self,
        campaign_id: &str,
        profile: &str,
        granted_micro_usd: u64,
        granted_by: &str,
    ) -> Result<(), LedgerError> {
        let exists: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM campaigns WHERE campaign_id = ?1",
                params![campaign_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql)?;
        if exists.is_none() {
            return Err(LedgerError::UnknownCampaign(campaign_id.to_string()));
        }
        self.conn
            .execute(
                "INSERT INTO authorizations(authorization_id, campaign_id, profile,
                     granted_micro_usd, granted_by, granted_at_ns)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(authorization_id) DO UPDATE SET
                     granted_micro_usd = excluded.granted_micro_usd,
                     granted_by = excluded.granted_by,
                     granted_at_ns = excluded.granted_at_ns",
                params![
                    format!("auth-{campaign_id}-{profile}"),
                    campaign_id,
                    profile,
                    i64::try_from(granted_micro_usd).map_err(sql)?,
                    granted_by,
                    i64::try_from(Self::now_ns()).map_err(sql)?
                ],
            )
            .map_err(sql)?;
        Ok(())
    }

    /// Reserva atômica (REQ-FINOPS-002). Serializa com `BEGIN IMMEDIATE` e
    /// verifica o invariante dentro da transação.
    pub fn reserve(
        &mut self,
        campaign_id: &str,
        profile: &str,
        process_id: &str,
        holder: &str,
        reserved_micro_usd: u64,
    ) -> Result<String, LedgerError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sql)?;

        let authorized: Option<i64> = tx
            .query_row(
                "SELECT authorized_micro_usd FROM campaigns WHERE campaign_id = ?1",
                params![campaign_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql)?;
        let authorized =
            authorized.ok_or_else(|| LedgerError::UnknownCampaign(campaign_id.to_string()))?;

        // Incidente financeiro aberto bloqueia novas admissões até reconciliação.
        let open_incident: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM incidents
                 WHERE campaign_id = ?1 AND resolved_at_ns IS NULL LIMIT 1",
                params![campaign_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql)?;
        if open_incident.is_some() {
            return Err(LedgerError::IncidentOpen(campaign_id.to_string()));
        }

        // Autorização do perfil é obrigatória: sem ela, nada reserva.
        let granted: Option<i64> = tx
            .query_row(
                "SELECT granted_micro_usd FROM authorizations
                 WHERE campaign_id = ?1 AND profile = ?2",
                params![campaign_id, profile],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql)?;
        if granted.is_none() {
            return Err(LedgerError::MissingAuthorization(profile.to_string()));
        }

        let confirmed: i64 = tx
            .query_row(
                "SELECT COALESCE(SUM(cost_micro_usd), 0) FROM calls
                 WHERE reservation_id IN (SELECT reservation_id FROM reservations
                                          WHERE campaign_id = ?1)",
                params![campaign_id],
                |r| r.get(0),
            )
            .map_err(sql)?;
        let outstanding: i64 = tx
            .query_row(
                "SELECT COALESCE(SUM(reserved_micro_usd), 0) FROM reservations
                 WHERE campaign_id = ?1 AND state IN ('open', 'unknown')",
                params![campaign_id],
                |r| r.get(0),
            )
            .map_err(sql)?;

        let requested = i64::try_from(reserved_micro_usd).map_err(sql)?;
        if confirmed
            .saturating_add(outstanding)
            .saturating_add(requested)
            > authorized
        {
            return Err(LedgerError::BudgetExceeded {
                authorized: authorized.max(0) as u64,
                confirmed: confirmed.max(0) as u64,
                outstanding: outstanding.max(0) as u64,
                requested: reserved_micro_usd,
            });
        }

        let id = new_reservation_id();
        tx.execute(
            "INSERT INTO reservations(reservation_id, campaign_id, profile, process_id,
                 holder, reserved_micro_usd, state, created_at_ns)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'open', ?7)",
            params![
                id,
                campaign_id,
                profile,
                process_id,
                holder,
                requested,
                i64::try_from(Self::now_ns()).map_err(sql)?
            ],
        )
        .map_err(sql)?;
        tx.commit().map_err(sql)?;
        Ok(id)
    }

    /// Reconcilia a reserva com o custo real.
    ///
    /// `None` em `cost_micro_usd` = custo desconhecido: a reserva vai para o
    /// estado `unknown` e **continua contando** como outstanding.
    pub fn reconcile(
        &mut self,
        reservation_id: &str,
        cost_micro_usd: Option<u64>,
        call: &CallRecord,
    ) -> Result<(), LedgerError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sql)?;
        let row: Option<(String, i64, String)> = tx
            .query_row(
                "SELECT campaign_id, reserved_micro_usd, state FROM reservations
                 WHERE reservation_id = ?1",
                params![reservation_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(sql)?;
        let (campaign_id, reserved_i64, state) =
            row.ok_or_else(|| LedgerError::UnknownReservation(reservation_id.to_string()))?;
        let reserved_micro_usd = reserved_i64.max(0) as u64;
        if state != "open" && state != "unknown" {
            return Err(LedgerError::InvalidState(state));
        }

        let (new_state, cost_status) = match cost_micro_usd {
            Some(_) => ("reconciled", call.cost_status.clone()),
            None => ("unknown", "unknown".to_string()),
        };
        // Custo final acima da reserva é INCIDENTE: registra e bloqueia novas
        // admissões da campanha até reconciliação (não esconde o excedente).
        if let Some(cost) = cost_micro_usd {
            let reserved = reserved_micro_usd;
            if cost > reserved {
                tx.execute(
                    "INSERT INTO incidents(incident_id, campaign_id, reservation_id, kind,
                         detail, created_at_ns)
                     VALUES (?1, ?2, ?3, 'cost_exceeds_reservation', ?4, ?5)",
                    params![
                        format!("inc-{reservation_id}"),
                        campaign_id,
                        reservation_id,
                        format!("custo {cost} > reserva {reserved}"),
                        i64::try_from(Self::now_ns()).map_err(sql)?
                    ],
                )
                .map_err(sql)?;
            }
        }

        tx.execute(
            "UPDATE reservations SET state = ?2, settled_at_ns = ?3
             WHERE reservation_id = ?1",
            params![
                reservation_id,
                new_state,
                i64::try_from(Self::now_ns()).map_err(sql)?
            ],
        )
        .map_err(sql)?;

        tx.execute(
            "INSERT INTO calls(call_id, reservation_id, framework, requested_model,
                 resolved_model, provider, endpoint, input_tokens, output_tokens,
                 reasoning_tokens, cached_tokens, cost_micro_usd, cost_status,
                 retry_index, started_at_ns, ended_at_ns, status, error_class)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                format!("call-{reservation_id}-{}", COUNTER.fetch_add(1, Ordering::SeqCst)),
                reservation_id,
                call.framework,
                call.requested_model,
                call.resolved_model,
                call.provider,
                call.endpoint,
                call.input_tokens.map(|v| v as i64),
                call.output_tokens.map(|v| v as i64),
                call.reasoning_tokens.map(|v| v as i64),
                call.cached_tokens.map(|v| v as i64),
                cost_micro_usd.map(|v| v as i64),
                cost_status,
                call.retry_index.map(|v| v as i64),
                call.started_at_ns.map(|v| v as i64),
                call.ended_at_ns.map(|v| v as i64),
                call.status,
                call.error_class
            ],
        )
        .map_err(sql)?;
        tx.commit().map_err(sql)?;
        Ok(())
    }

    /// Resolve um incidente financeiro aberto, com evidência. Sem isso, a
    /// campanha continua bloqueada para novas admissões (fail-closed).
    pub fn resolve_incident(
        &mut self,
        campaign_id: &str,
        evidence: &str,
    ) -> Result<usize, LedgerError> {
        if evidence.trim().is_empty() {
            return Err(LedgerError::InvalidState("sem evidencia".to_string()));
        }
        let rows = self
            .conn
            .execute(
                "UPDATE incidents SET resolved_at_ns = ?2, evidence = ?3
                 WHERE campaign_id = ?1 AND resolved_at_ns IS NULL",
                params![
                    campaign_id,
                    i64::try_from(Self::now_ns()).map_err(sql)?,
                    evidence
                ],
            )
            .map_err(sql)?;
        Ok(rows)
    }

    /// Incidentes abertos da campanha (diagnóstico).
    pub fn open_incidents(&self, campaign_id: &str) -> Result<Vec<String>, LedgerError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT kind || ': ' || COALESCE(detail, '') FROM incidents
                 WHERE campaign_id = ?1 AND resolved_at_ns IS NULL",
            )
            .map_err(sql)?;
        let rows = stmt
            .query_map(params![campaign_id], |r| r.get::<_, String>(0))
            .map_err(sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql)?;
        Ok(rows)
    }

    /// Libera uma reserva **com evidência** (só a partir de `open`).
    pub fn release(&mut self, reservation_id: &str, evidence: &str) -> Result<(), LedgerError> {
        if evidence.trim().is_empty() {
            return Err(LedgerError::InvalidState("sem evidencia".to_string()));
        }
        let state: Option<String> = self
            .conn
            .query_row(
                "SELECT state FROM reservations WHERE reservation_id = ?1",
                params![reservation_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql)?;
        let state =
            state.ok_or_else(|| LedgerError::UnknownReservation(reservation_id.to_string()))?;
        if state != "open" {
            return Err(LedgerError::InvalidState(state));
        }
        self.conn
            .execute(
                "UPDATE reservations SET state = 'released', settled_at_ns = ?2, evidence = ?3
                 WHERE reservation_id = ?1",
                params![
                    reservation_id,
                    i64::try_from(Self::now_ns()).map_err(sql)?,
                    evidence
                ],
            )
            .map_err(sql)?;
        Ok(())
    }

    /// Estado financeiro atual da campanha.
    pub fn status(&self, campaign_id: &str) -> Result<LedgerStatus, LedgerError> {
        let authorized: Option<i64> = self
            .conn
            .query_row(
                "SELECT authorized_micro_usd FROM campaigns WHERE campaign_id = ?1",
                params![campaign_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql)?;
        let authorized =
            authorized.ok_or_else(|| LedgerError::UnknownCampaign(campaign_id.to_string()))?;

        let confirmed: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(SUM(cost_micro_usd), 0) FROM calls
                 WHERE reservation_id IN (SELECT reservation_id FROM reservations
                                          WHERE campaign_id = ?1)",
                params![campaign_id],
                |r| r.get(0),
            )
            .map_err(sql)?;
        let outstanding: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(SUM(reserved_micro_usd), 0) FROM reservations
                 WHERE campaign_id = ?1 AND state IN ('open', 'unknown')",
                params![campaign_id],
                |r| r.get(0),
            )
            .map_err(sql)?;
        let unknown: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM reservations WHERE campaign_id = ?1 AND state = 'unknown'",
                params![campaign_id],
                |r| r.get(0),
            )
            .map_err(sql)?;

        Ok(LedgerStatus {
            authorized_micro_usd: authorized.max(0) as u64,
            confirmed_micro_usd: confirmed.max(0) as u64,
            outstanding_micro_usd: outstanding.max(0) as u64,
            unknown_reservations: unknown.max(0) as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ledger() -> (Ledger, std::path::PathBuf) {
        // Um arquivo por teste: os testes rodam em paralelo e o ledger e
        // compartilhado por design apenas DENTRO de uma campanha.
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("ledger-test-{}-{n}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("campaign.db");
        let _ = std::fs::remove_file(&path);
        let ledger = Ledger::open(&path).expect("abre");
        (ledger, path)
    }

    fn call(framework: &str) -> CallRecord {
        CallRecord {
            framework: framework.to_string(),
            cost_status: "known".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn reserve_within_budget_and_reconcile_known_cost() {
        let (mut l, _) = ledger();
        l.create_campaign("c1", 1_000).unwrap();
        l.authorize("c1", "development", 1_000, "autor").unwrap();

        let r = l.reserve("c1", "development", "p1", "agente", 400).unwrap();
        let st = l.status("c1").unwrap();
        assert_eq!(st.outstanding_micro_usd, 400);
        assert_eq!(st.confirmed_micro_usd, 0);

        l.reconcile(&r, Some(250), &call("dds")).unwrap();
        let st = l.status("c1").unwrap();
        assert_eq!(st.outstanding_micro_usd, 0);
        assert_eq!(st.confirmed_micro_usd, 250);
        assert_eq!(st.remaining_micro_usd(), 750);
    }

    #[test]
    fn reserve_above_authorized_budget_is_rejected() {
        let (mut l, _) = ledger();
        l.create_campaign("c1", 1_000).unwrap();
        l.authorize("c1", "development", 1_000, "autor").unwrap();
        let _a = l.reserve("c1", "development", "p1", "agente", 700).unwrap();
        let err = l
            .reserve("c1", "development", "p1", "agente", 400)
            .unwrap_err();
        assert!(matches!(err, LedgerError::BudgetExceeded { .. }));
    }

    #[test]
    fn unknown_cost_keeps_the_reservation_outstanding() {
        let (mut l, _) = ledger();
        l.create_campaign("c1", 1_000).unwrap();
        l.authorize("c1", "development", 1_000, "autor").unwrap();
        let r = l.reserve("c1", "development", "p1", "agente", 300).unwrap();
        l.reconcile(&r, None, &call("maf")).unwrap();
        let st = l.status("c1").unwrap();
        // nada vira zero; a reserva continua contando
        assert_eq!(st.confirmed_micro_usd, 0);
        assert_eq!(st.outstanding_micro_usd, 300);
        assert_eq!(st.unknown_reservations, 1);
        // e ela nao pode ser liberada sem passar por 'open'
        assert!(matches!(
            l.release(&r, "evidencia"),
            Err(LedgerError::InvalidState(_))
        ));
    }

    #[test]
    fn release_requires_evidence_and_open_state() {
        let (mut l, _) = ledger();
        l.create_campaign("c1", 1_000).unwrap();
        l.authorize("c1", "development", 1_000, "autor").unwrap();
        let r = l.reserve("c1", "development", "p1", "agente", 300).unwrap();
        assert!(matches!(
            l.release(&r, "  "),
            Err(LedgerError::InvalidState(_))
        ));
        l.release(&r, "chamada cancelada antes do envio").unwrap();
        assert_eq!(l.status("c1").unwrap().outstanding_micro_usd, 0);
    }

    #[test]
    fn missing_campaign_or_authorization_is_fail_closed() {
        let (mut l, _) = ledger();
        assert!(matches!(
            l.reserve("nao-existe", "development", "p1", "h", 1),
            Err(LedgerError::UnknownCampaign(_))
        ));
        l.create_campaign("c1", 1_000).unwrap();
        assert!(matches!(
            l.reserve("c1", "smoke", "p1", "h", 1),
            Err(LedgerError::MissingAuthorization(_))
        ));
    }

    #[test]
    fn concurrent_reservations_preserve_the_invariant() {
        let (mut l, path) = ledger();
        l.create_campaign("c1", 10_000).unwrap();
        l.authorize("c1", "development", 10_000, "autor").unwrap();
        drop(l);

        // Cada thread abre a PROPRIA conexao no mesmo arquivo — o cenario
        // multi-processo real, serializado por BEGIN IMMEDIATE + busy_timeout.
        let mut handles = Vec::new();
        for i in 0..8 {
            let path = path.clone();
            handles.push(std::thread::spawn(move || {
                let mut l = Ledger::open(&path).expect("abre");
                let mut ok = 0u32;
                for _ in 0..25 {
                    if l.reserve("c1", "development", &format!("p{i}"), "agente", 100)
                        .is_ok()
                    {
                        ok += 1;
                    }
                }
                ok
            }));
        }
        let total: u32 = handles.into_iter().map(|h| h.join().unwrap()).sum();
        let l = Ledger::open(&path).unwrap();
        let st = l.status("c1").unwrap();
        // 10 000 / 100 = 100 reservas cabem; nunca mais que isso.
        assert_eq!(total, 100);
        assert_eq!(st.outstanding_micro_usd, 10_000);
        assert!(st.confirmed_micro_usd + st.outstanding_micro_usd <= st.authorized_micro_usd);
    }

    #[test]
    fn cost_above_the_reservation_opens_an_incident_and_blocks_new_admissions() {
        let (mut l, _) = ledger();
        l.create_campaign("c1", 1_000).unwrap();
        l.authorize("c1", "development", 1_000, "autor").unwrap();
        let r = l.reserve("c1", "development", "p1", "agente", 100).unwrap();
        // custo real acima da reserva: incidente registrado
        l.reconcile(&r, Some(400), &call("dds")).unwrap();
        assert_eq!(l.open_incidents("c1").unwrap().len(), 1);
        // novas admissões bloqueadas até reconciliação
        assert!(matches!(
            l.reserve("c1", "development", "p1", "agente", 10),
            Err(LedgerError::IncidentOpen(_))
        ));
        // resolver com evidência libera novas admissões
        assert!(
            l.resolve_incident("c1", "cobranca confirmada no extrato")
                .unwrap()
                >= 1
        );
        assert!(l.open_incidents("c1").unwrap().is_empty());
        // o excedente continua registrado como gasto confirmado
        assert_eq!(l.status("c1").unwrap().confirmed_micro_usd, 400);
    }

    #[test]
    fn incident_resolution_requires_evidence() {
        let (mut l, _) = ledger();
        l.create_campaign("c1", 1_000).unwrap();
        l.authorize("c1", "development", 1_000, "autor").unwrap();
        let r = l.reserve("c1", "development", "p1", "agente", 100).unwrap();
        l.reconcile(&r, Some(400), &call("dds")).unwrap();
        assert!(matches!(
            l.resolve_incident("c1", "   "),
            Err(LedgerError::InvalidState(_))
        ));
    }

    #[test]
    fn ledger_survives_reopen() {
        let (mut l, path) = ledger();
        l.create_campaign("c1", 1_000).unwrap();
        l.authorize("c1", "development", 1_000, "autor").unwrap();
        let r = l.reserve("c1", "development", "p1", "agente", 400).unwrap();
        l.reconcile(&r, Some(400), &call("langgraph")).unwrap();
        drop(l);

        let reopened = Ledger::open(path).unwrap();
        let st = reopened.status("c1").unwrap();
        assert_eq!(st.confirmed_micro_usd, 400);
        assert_eq!(st.authorized_micro_usd, 1_000);
    }
}
