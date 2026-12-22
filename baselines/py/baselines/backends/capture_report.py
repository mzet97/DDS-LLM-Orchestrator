"""Compara as capturas por braço (B4 / residual de FIX17).

Uso:
    python -m baselines.backends.capture_report langgraph=/tmp/cap-lg.jsonl \
        maf=/tmp/cap-maf.jsonl dds=/tmp/cap-dds.jsonl

Cada arquivo é um JSONL produzido por `capture_proxy`. A comparação usa
`request_capture.compare_requests` sobre a forma canônica do último registro
de cada braço: divergências em campos que devem bater e diferenças documentadas.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from baselines import request_capture as rc


def load_last(path: str) -> dict | None:
    records = [
        json.loads(line)
        for line in Path(path).read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    if not records:
        return None
    return records[-1].get("normalized") or None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="baselines.backends.capture_report")
    parser.add_argument("captures", nargs="+", help="nome=caminho.jsonl")
    args = parser.parse_args(argv)

    arms: dict[str, dict] = {}
    counts: dict[str, int] = {}
    for spec in args.captures:
        name, _, path = spec.partition("=")
        if not name or not path:
            print(f"especificacao invalida: {spec}")
            return 2
        normalized = load_last(path)
        lines = [
            line for line in Path(path).read_text(encoding="utf-8").splitlines()
            if line.strip()
        ]
        counts[name] = len(lines)
        if normalized is None:
            print(f"{name}: sem registros em {path}")
            continue
        arms[name] = normalized

    if len(arms) < 2:
        print("sao necessarios ao menos dois bracos com captura")
        return 2

    divergences, documented = rc.compare_requests(arms)
    print(json.dumps({
        "arms": sorted(arms),
        "registros_por_braco": counts,
        "divergencias": divergences,
        "diferencas_documentadas": documented,
    }, indent=2, ensure_ascii=False))
    return 1 if divergences else 0


if __name__ == "__main__":
    raise SystemExit(main())
