#!/usr/bin/env python3
"""Remove a primeira linha (validacao antiga) dos JSONL de uma celula.

A celula `real-01-legacy` acumula, alem dos runs da grade, os registros da
primeira validacao (tetos antigos). Esta ferramenta move essa primeira linha
de cada `*-seq.jsonl` para `_v1-stale.jsonl`, preservando o historico.

Uso: python strip_stale.py <diretorio_da_celula> <linhas_esperadas_antes>
"""
from __future__ import annotations

import os
import sys

NAMES = ("langgraph-seq.jsonl", "maf-seq.jsonl", "dds-seq.jsonl")


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    d = sys.argv[1]
    expected = int(sys.argv[2])
    stale: list[str] = []
    for name in NAMES:
        p = os.path.join(d, name)
        if not os.path.exists(p):
            continue
        with open(p, encoding="utf-8") as fh:
            lines = fh.readlines()
        if len(lines) != expected:
            print(f"{name}: {len(lines)} linhas (esperado {expected}) — nao mexido")
            continue
        stale.append(lines[0])
        with open(p, "w", encoding="utf-8") as fh:
            fh.writelines(lines[1:])
    if stale:
        with open(os.path.join(d, "_v1-stale.jsonl"), "a", encoding="utf-8") as fh:
            fh.writelines(stale)
    print(f"movidas {len(stale)} linhas para _v1-stale.jsonl em {d}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
