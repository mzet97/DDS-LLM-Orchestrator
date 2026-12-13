#!/usr/bin/env python3
"""Estatisticas por braco das celulas da grade (modo legado).

Le os JSONL de cada celula, descarta o warmup e calcula, por braco:
n, concluidos, mediana do tempo total, custo somado e chamadas de tool.
Para o braco DDS, custo e tools vem da telemetria do agente (o JSONL do
driver nao carrega custo nesse modo).

Uso: python campaign_stats.py <BASE> <caso1,caso2,...>
"""
from __future__ import annotations

import glob
import json
import os
import statistics
import sys


def load(path: str) -> list[dict]:
    out = []
    if not os.path.exists(path):
        return out
    with open(path, encoding="utf-8") as fh:
        for line in fh:
            line = line.strip()
            if line:
                out.append(json.loads(line))
    return out


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    base, cases = sys.argv[1], sys.argv[2].split(",")
    rows = []
    for case in cases:
        d = os.path.join(base, f"{case}-legacy")
        if not os.path.isdir(d):
            continue
        for arm in ("langgraph", "maf", "dds"):
            recs = [r for r in load(os.path.join(d, f"{arm}-seq.jsonl"))
                    if not r.get("warmup")]
            if not recs:
                continue
            times = [float(r.get("t_total_s", 0.0)) for r in recs]
            done = sum(1 for r in recs if r.get("status") == "completed")
            cost = 0
            tools = 0
            for r in recs:
                for st in r.get("stage_timings") or []:
                    cost += int(st.get("cost_microusd") or 0)
                    tools += int(st.get("tool_calls") or 0)
            if arm == "dds":
                for rec in load(os.path.join(d, "agent-telemetry.jsonl")):
                    if rec.get("event") == "cloud_inference":
                        cost += int(rec.get("cost_microusd") or 0)
                tools = len([r for r in load(os.path.join(d, "agent-tools.jsonl"))
                             if r.get("event") == "tool_call"])
            rows.append({
                "caso": case, "braco": arm, "n": len(recs), "concluidos": done,
                "mediana_s": statistics.median(times) if times else 0.0,
                "custo_usd": cost / 1_000_000, "tool_calls": tools,
            })

    print("| caso | braço | n | concluídos | mediana (s) | tool calls | custo (US$) |")
    print("|---|---|---|---|---|---|---|")
    for r in rows:
        print(
            f"| {r['caso']} | {r['braco']} | {r['n']} | {r['concluidos']} | "
            f"{r['mediana_s']:.1f} | {r['tool_calls']} | {r['custo_usd']:.4f} |"
        )

    print()
    for arm in ("langgraph", "maf", "dds"):
        sel = [r for r in rows if r["braco"] == arm]
        if not sel:
            continue
        n = sum(r["n"] for r in sel)
        done = sum(r["concluidos"] for r in sel)
        med = statistics.median([r["mediana_s"] for r in sel])
        print(
            f"- {arm}: n={n}, concluídos={done}, mediana das medianas={med:.1f}s, "
            f"tool calls={sum(r['tool_calls'] for r in sel)}, "
            f"custo={sum(r['custo_usd'] for r in sel):.4f} US$"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
