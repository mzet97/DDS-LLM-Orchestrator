"""Ledger financeiro da campanha — lado Python (baselines MAF/LangGraph).

Mesmo esquema, mesmas tabelas e o MESMO invariante do `openrouter::ledger`
(Rust), para que os dois lados operem o mesmo arquivo SQLite:

    confirmado + reservado <= autorizado

Regras preservadas:
- valores em micro-USD inteiros (nunca float);
- reserva em `BEGIN IMMEDIATE` (serializa entre processos);
- custo desconhecido (`None`) mantém a reserva em `unknown`: NUNCA vira zero;
- custo acima da reserva abre incidente e BLOQUEIA novas admissões até
  reconciliação com evidência;
- liberação de reserva exige evidência.

Nenhuma chamada de inferência acontece aqui.
"""

from __future__ import annotations

import os
import sqlite3
import time

SCHEMA = """
PRAGMA journal_mode=WAL;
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
);
"""

SQL_INSERT_CAMPAIGN = """
INSERT INTO campaigns(campaign_id, authorized_micro_usd, created_at_ns, revision)
VALUES (?, ?, ?, 1) ON CONFLICT(campaign_id) DO NOTHING
"""

SQL_INSERT_AUTH = """
INSERT INTO authorizations(authorization_id, campaign_id, profile,
     granted_micro_usd, granted_by, granted_at_ns)
VALUES (?, ?, ?, ?, ?, ?)
ON CONFLICT(authorization_id) DO UPDATE SET
     granted_micro_usd = excluded.granted_micro_usd,
     granted_by = excluded.granted_by,
     granted_at_ns = excluded.granted_at_ns
"""

SQL_INSERT_RESERVATION = """
INSERT INTO reservations(reservation_id, campaign_id, profile, process_id,
     holder, reserved_micro_usd, state, created_at_ns)
VALUES (?, ?, ?, ?, ?, ?, 'open', ?)
"""

SQL_INSERT_INCIDENT = """
INSERT INTO incidents(incident_id, campaign_id, reservation_id, kind,
     detail, created_at_ns)
VALUES (?, ?, ?, 'cost_exceeds_reservation', ?, ?)
"""

SQL_SETTLE_RESERVATION = """
UPDATE reservations SET state = ?, settled_at_ns = ? WHERE reservation_id = ?
"""

SQL_INSERT_CALL = """
INSERT INTO calls(call_id, reservation_id, framework, requested_model,
     resolved_model, provider, endpoint, input_tokens, output_tokens,
     reasoning_tokens, cached_tokens, cost_micro_usd, cost_status,
     retry_index, started_at_ns, ended_at_ns, status, error_class)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
"""

SQL_RELEASE = """
UPDATE reservations SET state = 'released', settled_at_ns = ?, evidence = ?
WHERE reservation_id = ?
"""

SQL_RESOLVE_INCIDENT = """
UPDATE incidents SET resolved_at_ns = ?, evidence = ?
WHERE campaign_id = ? AND resolved_at_ns IS NULL
"""

SQL_OPEN_INCIDENTS = """
SELECT kind || ': ' || COALESCE(detail, '') FROM incidents
WHERE campaign_id = ? AND resolved_at_ns IS NULL
"""

SQL_CONFIRMED = """
SELECT COALESCE(SUM(cost_micro_usd), 0) FROM calls
WHERE reservation_id IN (SELECT reservation_id FROM reservations WHERE campaign_id = ?)
"""

SQL_OUTSTANDING = """
SELECT COALESCE(SUM(reserved_micro_usd), 0) FROM reservations
WHERE campaign_id = ? AND state IN ('open', 'unknown')
"""

SQL_UNKNOWN = """
SELECT COUNT(*) FROM reservations WHERE campaign_id = ? AND state = 'unknown'
"""


class LedgerError(Exception):
    """Falha do ledger — sempre fail-closed."""


class BudgetExceeded(LedgerError):
    pass


class IncidentOpen(LedgerError):
    pass


def _now_ns() -> int:
    return time.time_ns()


class Ledger:
    def __init__(self, path) -> None:
        self._conn = sqlite3.connect(str(path), timeout=10.0, isolation_level=None)
        self._conn.executescript(SCHEMA)

    def close(self) -> None:
        self._conn.close()

    def create_campaign(self, campaign_id: str, authorized_micro_usd: int) -> None:
        self._conn.execute(
            SQL_INSERT_CAMPAIGN, (campaign_id, int(authorized_micro_usd), _now_ns())
        )

    def authorize(self, campaign_id: str, profile: str, granted_micro_usd: int, granted_by: str) -> None:
        row = self._conn.execute(
            "SELECT 1 FROM campaigns WHERE campaign_id = ?", (campaign_id,)
        ).fetchone()
        if row is None:
            raise LedgerError(f"campanha ausente: {campaign_id}")
        self._conn.execute(
            SQL_INSERT_AUTH,
            (
                f"auth-{campaign_id}-{profile}",
                campaign_id,
                profile,
                int(granted_micro_usd),
                granted_by,
                _now_ns(),
            ),
        )

    def reserve(self, campaign_id: str, profile: str, process_id: str, holder: str, reserved_micro_usd: int) -> str:
        cur = self._conn.cursor()
        cur.execute("BEGIN IMMEDIATE")
        try:
            row = cur.execute(
                "SELECT authorized_micro_usd FROM campaigns WHERE campaign_id = ?", (campaign_id,)
            ).fetchone()
            if row is None:
                raise LedgerError(f"campanha ausente: {campaign_id}")
            authorized = int(row[0])

            incident = cur.execute(
                "SELECT 1 FROM incidents WHERE campaign_id = ? AND resolved_at_ns IS NULL LIMIT 1",
                (campaign_id,),
            ).fetchone()
            if incident is not None:
                raise IncidentOpen(f"campanha {campaign_id} com incidente aberto")

            granted = cur.execute(
                "SELECT granted_micro_usd FROM authorizations WHERE campaign_id = ? AND profile = ?",
                (campaign_id, profile),
            ).fetchone()
            if granted is None:
                raise LedgerError(f"autorizacao ausente para o perfil {profile}")

            confirmed = int(cur.execute(SQL_CONFIRMED, (campaign_id,)).fetchone()[0])
            outstanding = int(cur.execute(SQL_OUTSTANDING, (campaign_id,)).fetchone()[0])
            requested = int(reserved_micro_usd)
            if confirmed + outstanding + requested > authorized:
                raise BudgetExceeded(
                    f"confirmado {confirmed} + reservado {outstanding} + pedido {requested} > autorizado {authorized}"
                )

            reservation_id = f"res-{_now_ns()}-{os.getpid()}"
            cur.execute(
                SQL_INSERT_RESERVATION,
                (reservation_id, campaign_id, profile, process_id, holder, requested, _now_ns()),
            )
            cur.execute("COMMIT")
            return reservation_id
        except Exception:
            cur.execute("ROLLBACK")
            raise

    def reconcile(self, reservation_id: str, cost_micro_usd, call: dict) -> None:
        cur = self._conn.cursor()
        cur.execute("BEGIN IMMEDIATE")
        try:
            row = cur.execute(
                "SELECT campaign_id, reserved_micro_usd, state FROM reservations WHERE reservation_id = ?",
                (reservation_id,),
            ).fetchone()
            if row is None:
                raise LedgerError(f"reserva ausente: {reservation_id}")
            campaign_id, reserved, state = row[0], int(row[1]), row[2]
            if state not in ("open", "unknown"):
                raise LedgerError(f"reserva em estado {state}")

            known = cost_micro_usd is not None
            new_state = "reconciled" if known else "unknown"
            cost_status = call.get("cost_status", "known") if known else "unknown"

            if known and int(cost_micro_usd) > reserved:
                cur.execute(
                    SQL_INSERT_INCIDENT,
                    (
                        f"inc-{reservation_id}",
                        campaign_id,
                        reservation_id,
                        f"custo {cost_micro_usd} > reserva {reserved}",
                        _now_ns(),
                    ),
                )

            cur.execute(SQL_SETTLE_RESERVATION, (new_state, _now_ns(), reservation_id))
            cur.execute(
                SQL_INSERT_CALL,
                (
                    f"call-{reservation_id}-{_now_ns()}",
                    reservation_id,
                    call.get("framework", "python"),
                    call.get("requested_model"),
                    call.get("resolved_model"),
                    call.get("provider"),
                    call.get("endpoint"),
                    call.get("input_tokens"),
                    call.get("output_tokens"),
                    call.get("reasoning_tokens"),
                    call.get("cached_tokens"),
                    None if not known else int(cost_micro_usd),
                    cost_status,
                    call.get("retry_index"),
                    call.get("started_at_ns"),
                    call.get("ended_at_ns"),
                    call.get("status"),
                    call.get("error_class"),
                ),
            )
            cur.execute("COMMIT")
        except Exception:
            cur.execute("ROLLBACK")
            raise

    def release(self, reservation_id: str, evidence: str) -> None:
        if not evidence.strip():
            raise LedgerError("liberacao exige evidencia")
        state = self._conn.execute(
            "SELECT state FROM reservations WHERE reservation_id = ?", (reservation_id,)
        ).fetchone()
        if state is None:
            raise LedgerError(f"reserva ausente: {reservation_id}")
        if state[0] != "open":
            raise LedgerError(f"reserva em estado {state[0]}")
        self._conn.execute(SQL_RELEASE, (_now_ns(), evidence, reservation_id))

    def resolve_incident(self, campaign_id: str, evidence: str) -> int:
        if not evidence.strip():
            raise LedgerError("resolucao exige evidencia")
        cur = self._conn.execute(SQL_RESOLVE_INCIDENT, (_now_ns(), evidence, campaign_id))
        return cur.rowcount

    def open_incidents(self, campaign_id: str) -> list[str]:
        rows = self._conn.execute(SQL_OPEN_INCIDENTS, (campaign_id,)).fetchall()
        return [r[0] for r in rows]

    def status(self, campaign_id: str) -> dict:
        row = self._conn.execute(
            "SELECT authorized_micro_usd FROM campaigns WHERE campaign_id = ?", (campaign_id,)
        ).fetchone()
        if row is None:
            raise LedgerError(f"campanha ausente: {campaign_id}")
        authorized = int(row[0])
        confirmed = int(self._conn.execute(SQL_CONFIRMED, (campaign_id,)).fetchone()[0])
        outstanding = int(self._conn.execute(SQL_OUTSTANDING, (campaign_id,)).fetchone()[0])
        unknown = int(self._conn.execute(SQL_UNKNOWN, (campaign_id,)).fetchone()[0])
        return {
            "authorized_micro_usd": authorized,
            "confirmed_micro_usd": confirmed,
            "outstanding_micro_usd": outstanding,
            "unknown_reservations": unknown,
            "remaining_micro_usd": max(0, authorized - confirmed - outstanding),
        }


def main(argv: list[str] | None = None) -> int:
    """CLI minima do ledger: autorizar campanha e consultar saldo.

    Uso:
        python -m baselines.ledger authorize --path <db> --campaign-id <id> \\
            --budget-micro-usd <n> [--profile development] [--granted-by autor]
        python -m baselines.ledger status --path <db> --campaign-id <id>

    A autorizacao e idempotente: se a campanha ja existe e o perfil ja foi
    autorizado, o comando informa e nao duplica a concessao.
    """
    import argparse
    import json
    import sqlite3

    parser = argparse.ArgumentParser(prog="baselines.ledger")
    sub = parser.add_subparsers(dest="command", required=True)

    p_auth = sub.add_parser("authorize", help="cria a campanha e concede o teto")
    p_auth.add_argument("--path", required=True)
    p_auth.add_argument("--campaign-id", required=True)
    p_auth.add_argument("--budget-micro-usd", type=int, required=True)
    p_auth.add_argument("--profile", default="development")
    p_auth.add_argument("--granted-by", default="autor")

    p_stat = sub.add_parser("status", help="saldo da campanha")
    p_stat.add_argument("--path", required=True)
    p_stat.add_argument("--campaign-id", required=True)

    args = parser.parse_args(argv)
    ledger = Ledger(args.path)
    try:
        if args.command == "authorize":
            ledger.create_campaign(args.campaign_id, args.budget_micro_usd)
            try:
                ledger.authorize(args.campaign_id, args.profile,
                                 args.budget_micro_usd, args.granted_by)
                granted = True
            except sqlite3.IntegrityError:
                granted = False  # ja autorizada para este perfil
            print(json.dumps({
                "campaign_id": args.campaign_id,
                "profile": args.profile,
                "authorized_micro_usd": args.budget_micro_usd,
                "nova_concessao": granted,
            }, indent=2, ensure_ascii=False))
        else:
            print(json.dumps(ledger.status(args.campaign_id), indent=2,
                             ensure_ascii=False))
    finally:
        ledger.close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
