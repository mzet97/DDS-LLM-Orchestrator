#!/usr/bin/env python3
"""Inspeciona o journal do luna-run de uma celula (plano, tentativas, erros).

Nao imprime conteudo de prompt nem credencial: so metadados e mensagens de
erro do compilador.
"""
from __future__ import annotations

import glob
import json
import os
import sqlite3
import sys


def main() -> int:
    d = sys.argv[1]
    for db in sorted(glob.glob(os.path.join(d, "dds-journals", "**", "*.db"), recursive=True)):
        print("==", db)
        con = sqlite3.connect(db)
        try:
            tables = [r[0] for r in con.execute(
                "SELECT name FROM sqlite_master WHERE type='table'")]
            print("   tabelas:", tables)
            for t in tables:
                try:
                    cols = [r[1] for r in con.execute(f"PRAGMA table_info({t})")]
                    rows = con.execute(f"SELECT * FROM {t} LIMIT 5").fetchall()
                except sqlite3.Error as e:
                    print(f"   {t}: erro {e}")
                    continue
                print(f"   {t} ({cols}):")
                for row in rows:
                    out = []
                    for c, v in zip(cols, row):
                        s = str(v)
                        if len(s) > 160:
                            s = s[:160] + "..."
                        out.append(f"{c}={s}")
                    print("      ", " | ".join(out))
        finally:
            con.close()
    for p in sorted(glob.glob(os.path.join(d, "dds-journals", "**", "proposal.json"), recursive=True)):
        print("== proposal:", p)
        try:
            data = json.load(open(p, encoding="utf-8"))
            print("   chaves:", sorted(data.keys()))
            nodes = data.get("nodes") or []
            print("   nodes:", len(nodes))
            for n in nodes[:6]:
                print("      ", {k: (str(v)[:80] if k != "instruction" else f"<{len(str(v))} chars>")
                               for k, v in n.items()})
        except Exception as e:  # noqa: BLE001
            print("   erro:", e)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
