#!/usr/bin/env python3
"""Gera a evidência do contrato cruzado do ledger (Python → Rust).

Cria um banco SQLite com o esquema do lado Python; o teste Rust
`openrouter/tests/ledger_python_contract.rs` abre o MESMO arquivo e confere o
estado, provando que os dois lados falam o mesmo esquema e o mesmo invariante.

Uso:
    python ledger_contract_evidence.py <caminho.db>
"""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from baselines.ledger import Ledger  # noqa: E402


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__)
        return 2
    path = Path(sys.argv[1])
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.exists():
        path.unlink()

    ledger = Ledger(path)
    ledger.create_campaign("contrato", 1_000)
    ledger.authorize("contrato", "development", 1_000, "evidencia")
    r = ledger.reserve("contrato", "development", "py", "maf", 400)
    ledger.reconcile(r, 250, {"framework": "maf"})
    status = ledger.status("contrato")
    ledger.close()

    print(f"evidencia: {path}")
    print(status)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
