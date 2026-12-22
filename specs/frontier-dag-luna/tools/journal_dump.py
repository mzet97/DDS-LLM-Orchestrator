#!/usr/bin/env python3
"""Dump de um journal do engine (sqlite): workflows, tentativas, artefatos e
as ultimas entradas de outbox (estado publicado, com motivo de falha).

Uso:
  python specs/frontier-dag-luna/tools/journal_dump.py <caminho/engine.db>
"""
from __future__ import annotations

import json
import sqlite3
import sys
from pathlib import Path


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__)
        return 2
    db = Path(sys.argv[1])
    if not db.exists():
        print(f"journal ausente: {db}", file=sys.stderr)
        return 3
    con = sqlite3.connect(db)
    try:
        print("workflows:", con.execute("SELECT workflow_id FROM workflows").fetchall())
        print("attempts:", con.execute(
            "SELECT node_id, attempt, state FROM attempts").fetchall())
        print("artifacts:", con.execute(
            "SELECT node_id, output_name, length(content) FROM artifacts").fetchall())
        rows = con.execute(
            "SELECT kind, payload FROM outbox ORDER BY seq DESC LIMIT 8").fetchall()
        for kind, payload in rows:
            try:
                parsed = json.loads(payload)
            except (TypeError, ValueError):
                parsed = payload
            text = json.dumps(parsed, ensure_ascii=False) if not isinstance(parsed, str) else parsed
            print("outbox", kind, text[:700])
    finally:
        con.close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
