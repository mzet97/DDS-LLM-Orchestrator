#!/usr/bin/env python3
"""Resumo de uma celula da campanha: status, tempo, turnos, tools e custo.

Uso: python summarize_cell.py <diretorio_da_celula>
"""
from __future__ import annotations

import glob
import json
import os
import sys


def main() -> int:
    if len(sys.argv) < 2:
        print(__doc__)
        return 2
    d = sys.argv[1]
    for f in sorted(glob.glob(os.path.join(d, "*.jsonl"))):
        base = os.path.basename(f)
        if base.startswith("agent-"):
            continue
        for line in open(f, encoding="utf-8"):
            line = line.strip()
            if not line:
                continue
            r = json.loads(line)
            print(
                f"== {r.get('system')} {r.get('status')} "
                f"t_total={r.get('t_total_s', 0):.1f}s warmup={r.get('warmup')}"
            )
            for st in r.get("stage_timings", []) or []:
                print(
                    "   stage", st.get("stage"),
                    "turns=", st.get("turns"),
                    "tool_calls=", st.get("tool_calls"),
                    "dur=", round(st.get("dur_s", 0) or 0, 1),
                    "cost=", st.get("cost_microusd"),
                    "tok=", st.get("tokens_prompt"), "/", st.get("tokens_completion"),
                )
            for k, v in (r.get("content_head") or {}).items():
                print(f"   head[{k}] = {v[:140]!r}")
            if r.get("dds_active"):
                da = r["dds_active"]
                print("   dds_active:", {k: da.get(k) for k in ("e2e_s", "tokens_source", "plan_hash")})
    # telemetria do agente (braco DDS)
    for name in ("agent-telemetry.jsonl", "agent-tools.jsonl"):
        p = os.path.join(d, name)
        if not os.path.exists(p):
            continue
        n = 0
        tools = {}
        cost = 0
        for line in open(p, encoding="utf-8"):
            line = line.strip()
            if not line:
                continue
            n += 1
            try:
                rec = json.loads(line)
            except json.JSONDecodeError:
                continue
            if rec.get("event") == "tool_call":
                t = rec.get("tool_name")
                tools[t] = tools.get(t, 0) + 1
            if rec.get("event") == "cloud_inference":
                cost += int(rec.get("cost_microusd") or 0)
        print(f"-- {name}: {n} linhas", ("tools=" + json.dumps(tools)) if tools else "",
              (f"custo={cost} micro-USD") if cost else "")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
