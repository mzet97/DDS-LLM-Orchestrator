#!/usr/bin/env python3
"""Calcula concordância inter-anotador (κ de Cohen) entre Avaliador 1 e Avaliador 2
para o dataset de 100 prompts do EXP6 e gera lista de divergências / consenso.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "baselines" / "py"))
from baselines.dissertation.stats import cohens_kappa

FIELDS = (
    "expected_mode",
    "expected_topology",
    "expected_qos_profile",
    "requires_tools",
    "should_reject_or_clarify",
)


def load_annotations(path: Path) -> dict[str, dict]:
    out = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.strip():
            rec = json.loads(line)
            out[rec["prompt_id"]] = rec
    return out


def compute_agreement(a_map: dict[str, dict], b_map: dict[str, dict]) -> dict:
    ids = sorted(set(a_map) & set(b_map))
    incomplete = [
        pid for pid in ids
        if any(a_map[pid].get(f) is None or b_map[pid].get(f) is None for f in FIELDS)
    ]
    if incomplete:
        return {
            "ready_for_confirmatory": False,
            "paired_ids": len(ids),
            "incomplete_count": len(incomplete),
            "incomplete_sample": incomplete[:10],
            "kappas": {},
            "disagreements": [],
        }

    kappas = {}
    for f in FIELDS:
        la = [a_map[pid][f] for pid in ids]
        lb = [b_map[pid][f] for pid in ids]
        kappas[f] = round(cohens_kappa(la, lb), 4)

    disagreements = []
    for pid in ids:
        diffs = {
            f: {"eval1": a_map[pid][f], "eval2": b_map[pid][f]}
            for f in FIELDS
            if a_map[pid][f] != b_map[pid][f]
        }
        if diffs:
            disagreements.append({"prompt_id": pid, "diffs": diffs})

    min_kappa = min(kappas.values()) if kappas else 0.0
    return {
        "ready_for_confirmatory": len(ids) == 100 and min_kappa >= 0.75,
        "paired_ids": len(ids),
        "incomplete_count": 0,
        "kappas": kappas,
        "min_kappa": min_kappa,
        "disagreement_count": len(disagreements),
        "disagreements": disagreements,
    }


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(description="Calcula κ de Cohen para EXP6")
    p.add_argument("--eval1", required=True, type=Path)
    p.add_argument("--eval2", required=True, type=Path)
    p.add_argument("--out", type=Path, default=None)
    args = p.parse_args(argv)

    rep = compute_agreement(load_annotations(args.eval1), load_annotations(args.eval2))
    text = json.dumps(rep, indent=2, ensure_ascii=False)
    print(text)
    if args.out:
        args.out.write_text(text + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
