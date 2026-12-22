#!/usr/bin/env python3
"""Gera evidence/workflow_fixture.json (M6): DAG congelado + hashes de prompts
+ mapeamento node_id -> model_id por condicao, para que os tres bracos
(DDS, MAF, LangGraph) executem o MESMO grafo e os MESMOS modelos.

Uso: python src/rust/specs/frontier-dag-luna/tools/gen_workflow_fixture.py
"""

from __future__ import annotations

import hashlib
import json
import re
import tomllib
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]  # src/rust
BASE = ROOT / "baselines" / "py" / "baselines"
CATALOG = ROOT / "config" / "models.openrouter.toml"
OUT = ROOT / "specs" / "frontier-dag-luna" / "evidence" / "workflow_fixture.json"

NODE_RE = re.compile(
    r"-\s*\{step_id:\s*(?P<id>\w+),\s*role:\s*(?P<role>\w+),\s*"
    r"prompt_file:\s*(?P<prompt>[\w/\.]+),\s*needs:\s*\[(?P<needs>[^\]]*)\]\}"
)
ORDER_RE = re.compile(r"^ordering:\s*\[(?P<v>[^\]]*)\]", re.M)
CONS_RE = re.compile(r"^consolidation_order:\s*\[(?P<v>[^\]]*)\]", re.M)


def sha256_file(p: Path) -> str:
    return hashlib.sha256(p.read_bytes()).hexdigest()


def main() -> None:
    catalog = tomllib.loads(CATALOG.read_text(encoding="utf-8"))

    workloads: dict = {}
    for name in ("seq_chain_v1", "fork_join_v1", "fork_join_serial_v1"):
        p = BASE / "workloads" / f"{name}.yaml"
        if not p.exists():
            continue
        text = p.read_text(encoding="utf-8")
        nodes = []
        for m in NODE_RE.finditer(text):
            prompt = BASE / m.group("prompt")
            nodes.append(
                {
                    "step_id": m.group("id"),
                    "role": m.group("role"),
                    "prompt_file": m.group("prompt"),
                    "prompt_sha256": sha256_file(prompt),
                    "needs": [
                        x.strip() for x in m.group("needs").split(",") if x.strip()
                    ],
                }
            )
        entry: dict = {
            "workload_id": name,
            "workload_sha256": sha256_file(p),
            "nodes": nodes,
        }
        om = ORDER_RE.search(text)
        if om:
            entry["ordering"] = [x.strip() for x in om.group("v").split(",") if x.strip()]
        cm = CONS_RE.search(text)
        if cm:
            entry["consolidation_order"] = [
                x.strip() for x in cm.group("v").split(",") if x.strip()
            ]
        workloads[name] = entry

    conditions = {
        tier: {
            "model_requested": e["model"],
            "alias_is_moving": bool(e.get("alias_is_moving", False)),
            "resolved_model": e.get("resolved_model"),
        }
        for tier, e in catalog["tiers"].items()
    }

    node_model_map = {
        wname: {
            n["step_id"]: {tier: c["model_requested"] for tier, c in conditions.items()}
            for n in w["nodes"]
        }
        for wname, w in workloads.items()
    }

    cases: dict = {}
    for line in (BASE / "fixtures" / "cases.jsonl").read_text(encoding="utf-8").splitlines():
        if line.strip():
            c = json.loads(line)
            cases[c["case_id"]] = {
                "entry_sha256": hashlib.sha256(
                    c["entry_text"].encode("utf-8")
                ).hexdigest(),
                "entry_len": len(c["entry_text"]),
            }

    fixture = {
        "fixture_version": 1,
        "generated_at_utc": datetime.now(timezone.utc).isoformat(),
        "purpose": (
            "DAG congelado + hashes de prompts + mapeamento node_id -> model_id "
            "por condicao (paridade M6)"
        ),
        "catalog": {
            "path": "src/rust/config/models.openrouter.toml",
            "sha256": sha256_file(CATALOG),
            "planner_model": catalog["planner"]["model"],
            "limits": catalog["limits"],
        },
        "conditions": conditions,
        "mode_b_uniform_model": (
            "todas as etapas de uma condicao usam o MESMO modelo remoto congelado"
        ),
        "mode_c_tiered": (
            "o mapeamento por no vem do execution-plan.v2 congelado ANTES da "
            "janela cronometrada (hash registrado por run)"
        ),
        "workloads": workloads,
        "node_model_map": node_model_map,
        "cases": cases,
    }

    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(fixture, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"escrito: {OUT}")
    print(f"workloads: {list(workloads)}")
    print("condicoes:", {k: v["model_requested"] for k, v in conditions.items()})
    print(f"casos: {len(cases)}")


if __name__ == "__main__":
    main()
