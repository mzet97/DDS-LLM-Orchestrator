#!/usr/bin/env python3
"""Extrai métricas p50/p95/p99, fila e distribuição por agente do JSONL do dds-bench."""
import collections
import glob
import json
import sys

run_dir = sys.argv[1]
files = sorted(glob.glob(f"{run_dir}/*.jsonl"))
lats = []
qlats = []
ags = collections.Counter()
n_all = 0
n_ok = 0
n_retry = 0

for fn in files:
    with open(fn, encoding="utf-8") as fh:
        for ln in fh:
            ln = ln.strip()
            if not ln:
                continue
            r = json.loads(ln)
            if r.get("warmup"):
                continue
            n_all += 1
            if r.get("status") == "ok":
                n_ok += 1
                lats.append(float(r["latency_ms"]))
                if "t_agent_queue_ns" in r:
                    qlats.append(float(r["t_agent_queue_ns"]) / 1e6)
                if r.get("agent_id"):
                    ags[r["agent_id"]] += 1
                if int(r.get("terminal_retry_count", 0)) > 0:
                    n_retry += 1

lats.sort()
qlats.sort()


def pct(xs, p):
    if not xs:
        return 0.0
    idx = min(len(xs) - 1, int(p * (len(xs) - 1)))
    return xs[idx]


print(json.dumps({
    "measured_n": n_all,
    "measured_ok": n_ok,
    "p50_ms": pct(lats, 0.50),
    "p95_ms": pct(lats, 0.95),
    "p99_ms": pct(lats, 0.99),
    "queue_p50_ms": pct(qlats, 0.50),
    "retried": n_retry,
    "by_agent": dict(ags),
}))
