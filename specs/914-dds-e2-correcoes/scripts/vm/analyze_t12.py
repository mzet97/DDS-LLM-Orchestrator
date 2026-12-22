#!/usr/bin/env python3
"""Analisa a matriz release T-914-22 (A/B principal, sustentado, sobrecarga e falha)."""
import csv
import glob
import json
import os
import re
import statistics
import sys
from collections import Counter

RUN = sys.argv[1]


def pct(xs, p):
    if not xs:
        return 0.0
    xs = sorted(xs)
    k = (len(xs) - 1) * p / 100.0
    f = int(k)
    c = min(f + 1, len(xs) - 1)
    return xs[f] + (xs[c] - xs[f]) * (k - f)


def read_jsonl(d):
    files = sorted(glob.glob(os.path.join(d, "*.jsonl")))
    recs = []
    for fn in files:
        with open(fn, "r", encoding="utf-8", errors="replace") as fh:
            for line in fh:
                line = line.strip()
                if line.startswith("{"):
                    recs.append(json.loads(line))
    return recs


def read_res(d):
    fn = os.path.join(d, "res.csv")
    if not os.path.exists(fn):
        return []
    rows = []
    with open(fn, "r", encoding="utf-8") as fh:
        for row in csv.DictReader(fh):
            try:
                rows.append({k: float(v) for k, v in row.items()})
            except Exception:
                pass
    return rows


def rss_at(rows, target_s, col):
    best = None
    for r in rows:
        if r["t_s"] >= target_s:
            best = r[col]
            break
    if best is None and rows:
        best = rows[-1][col]
    return best or 0.0


def summarize_run(name):
    d = os.path.join(RUN, name)
    if not os.path.isdir(d):
        return None
    recs = read_jsonl(d)
    rows = read_res(d)
    sum_txt = open(os.path.join(RUN, "summary.txt"), errors="replace").read()
    m_wall = re.search(rf"RUN {re.escape(name)}:.*?wall=([0-9.]+)s", sum_txt)
    wall = float(m_wall.group(1)) if m_wall else 0.0
    statuses = Counter(r.get("status", "?") for r in recs)
    meas = [r for r in recs if not r.get("warmup", False)]
    meas_st = Counter(r.get("status", "?") for r in meas)
    ok_lats = [r["latency_ms"] for r in meas if r.get("status") == "ok" and r.get("latency_ms", 0) > 0]
    distinct_ids = len({r.get("trace_id") or r.get("task_id") for r in recs if r.get("trace_id") or r.get("task_id")})
    acpu = max((r["agent_cpu_s"] for r in rows), default=0.0)
    bcpu = max((r["bench_cpu_s"] for r in rows), default=0.0)
    arss_mb = max((r["agent_rss_kb"] for r in rows), default=0.0) / 1024.0
    brss_mb = max((r["bench_rss_kb"] for r in rows), default=0.0) / 1024.0
    ok_total = statuses.get("ok", 0)
    tput_total = ok_total / wall if wall > 0 else 0.0
    cpu_per_ok_ms = ((acpu + bcpu) / ok_total * 1000.0) if ok_total > 0 else 0.0
    return {
        "name": name,
        "total": len(recs),
        "distinct_ids": distinct_ids,
        "ok_total": ok_total,
        "statuses": dict(statuses),
        "meas_total": len(meas),
        "meas_ok": meas_st.get("ok", 0),
        "meas_statuses": dict(meas_st),
        "wall_s": wall,
        "tput_total": tput_total,
        "p50": pct(ok_lats, 50),
        "p95": pct(ok_lats, 95),
        "p99": pct(ok_lats, 99),
        "acpu": acpu,
        "bcpu": bcpu,
        "cpu_per_ok_ms": cpu_per_ok_ms,
        "arss_mb": arss_mb,
        "brss_mb": brss_mb,
        "rows": rows,
        "recs": recs,
    }


print("=== 1. A/B PRINCIPAL (5 PARES ALTERNADOS, MESMO INSTRUMENTO dds-bench v2) ===")
for w in (16, 64, 128):
    print(f"\n--- w={w} (populacao latencias: ok fora de warmup) ---")
    ctrls, cands = [], []
    for r in range(1, 6):
        sc = summarize_run(f"ab_w{w}_r{r}_ctrl")
        sd = summarize_run(f"ab_w{w}_r{r}_cand")
        if sc:
            ctrls.append(sc)
            print(f"  r{r} ctrl: tot={sc['total']} (sem_warm={sc['meas_total']}) ok={sc['ok_total']} st={sc['statuses']} wall={sc['wall_s']:.2f}s tput={sc['tput_total']:.1f}/s p50={sc['p50']:.1f} p95={sc['p95']:.1f} p99={sc['p99']:.1f} acpu={sc['acpu']:.2f}s bcpu={sc['bcpu']:.2f}s cpu/ok={sc['cpu_per_ok_ms']:.2f}ms arss={sc['arss_mb']:.1f}MB brss={sc['brss_mb']:.1f}MB")
        if sd:
            cands.append(sd)
            print(f"  r{r} cand: tot={sd['total']} (sem_warm={sd['meas_total']}) ok={sd['ok_total']} st={sd['statuses']} wall={sd['wall_s']:.2f}s tput={sd['tput_total']:.1f}/s p50={sd['p50']:.1f} p95={sd['p95']:.1f} p99={sd['p99']:.1f} acpu={sd['acpu']:.2f}s bcpu={sd['bcpu']:.2f}s cpu/ok={sd['cpu_per_ok_ms']:.2f}ms arss={sd['arss_mb']:.1f}MB brss={sd['brss_mb']:.1f}MB")
    if len(ctrls) == 5 and len(cands) == 5:
        for metric, label in [
            ("tput_total", "vazao_util(/s)"),
            ("p50", "p50(ms)"),
            ("p99", "p99(ms)"),
            ("cpu_per_ok_ms", "cpu_total_por_ok(ms)"),
            ("arss_mb", "agent_rss_pico(MB)"),
            ("brss_mb", "bench_rss_pico(MB)"),
        ]:
            vc = [x[metric] for x in ctrls]
            vd = [x[metric] for x in cands]
            diffs = [d - c for c, d in zip(vc, vd)]
            ctrl_span = max(vc) - min(vc)
            pos = sum(1 for x in diffs if x > 0)
            neg = sum(1 for x in diffs if x < 0)
            print(f"  MEDIANA {label}: ctrl={statistics.median(vc):.2f} [{min(vc):.2f}..{max(vc):.2f}, span={ctrl_span:.2f}] | cand={statistics.median(vd):.2f} [{min(vd):.2f}..{max(vd):.2f}] | diff_med={statistics.median(diffs):+.2f} (pos={pos}/5 neg={neg}/5)")
    sf = summarize_run(f"ab_w{w}_ctrl_full")
    if sf:
        print(f"  ctrl_full (993c269+993c269): tot={sf['total']} (sem_warm={sf['meas_total']}) ok={sf['ok_total']} st={sf['statuses']} wall={sf['wall_s']:.2f}s tput={sf['tput_total']:.1f}/s p50={sf['p50']:.1f} p99={sf['p99']:.1f} acpu={sf['acpu']:.2f}s bcpu={sf['bcpu']:.2f}s arss={sf['arss_mb']:.1f}MB brss={sf['brss_mb']:.1f}MB")

print("\n=== 2. SUSTENTADO (>= 90 s e >= 10 000 IDs DISTINTOS) ===")
for name in ("sust_w64_d95", "sust_w128_d95"):
    s = summarize_run(name)
    if not s:
        continue
    rows = s["rows"]
    ar30 = rss_at(rows, 30.0, "agent_rss_kb") / 1024.0
    ar90 = rss_at(rows, 90.0, "agent_rss_kb") / 1024.0
    br30 = rss_at(rows, 30.0, "bench_rss_kb") / 1024.0
    br90 = rss_at(rows, 90.0, "bench_rss_kb") / 1024.0
    da_mb = ar90 - ar30
    da_pct = (da_mb / ar30 * 100.0) if ar30 > 0 else 0.0
    db_mb = br90 - br30
    db_pct = (db_mb / br30 * 100.0) if br30 > 0 else 0.0
    t0s = [r.get("started_at_ns", 0) for r in s["recs"] if r.get("started_at_ns", 0) > 0]
    win_str = ""
    if t0s:
        base = min(t0s)
        buckets = Counter(int((r["started_at_ns"] - base) / 10_000_000_000) for r in s["recs"] if r.get("status") == "ok" and r.get("started_at_ns", 0) > 0)
        win_str = " ".join(f"w{k}={buckets[k]}" for k in sorted(buckets))
    print(f"  {name}: tot={s['total']} distinct_ids={s['distinct_ids']} sem_warm={s['meas_total']} ok={s['ok_total']} st={s['statuses']} wall={s['wall_s']:.2f}s tput={s['tput_total']:.1f}/s p50={s['p50']:.1f} p95={s['p95']:.1f} p99={s['p99']:.1f}")
    print(f"    agent RSS: t30={ar30:.1f}MB t90={ar90:.1f}MB delta={da_mb:+.1f}MB ({da_pct:+.1f}%) pico={s['arss_mb']:.1f}MB | acpu={s['acpu']:.2f}s")
    print(f"    bench RSS: t30={br30:.1f}MB t90={br90:.1f}MB delta={db_mb:+.1f}MB ({db_pct:+.1f}%) pico={s['brss_mb']:.1f}MB | bcpu={s['bcpu']:.2f}s")
    print(f"    janelas_10s_ok: {win_str}")

print("\n=== 3. SOBRECARGA E FALHA ===")
for name in ("ov_cap_reject", "ov_slow_reader", "ov_deadline_expired", "ov_kill9_restart", "ov_ack_1ms"):
    s = summarize_run(name)
    if not s:
        continue
    d = os.path.join(RUN, name)
    extra = []
    starts = Counter()
    for alog in sorted(glob.glob(os.path.join(d, "agent*.log"))):
        txt = open(alog, errors="replace").read()
        for m in re.finditer(r"claim_phases.*?task_id=(\S+).*?retry_count=(\d+)", txt):
            starts[(m.group(1), int(m.group(2)))] += 1
        rej = re.findall(r"tasks_rejected=(\d+)", txt)
        if rej:
            extra.append(f"{os.path.basename(alog)}:max_tasks_rejected={max(int(x) for x in rej)}")
        ev = re.findall(r"tasks_evicted=(\d+)", txt)
        if ev:
            extra.append(f"{os.path.basename(alog)}:max_tasks_evicted={max(int(x) for x in ev)}")
    if starts:
        dups = sum(v - 1 for v in starts.values() if v > 1)
        by_task = Counter(k[0] for k in starts.keys())
        retried_tasks = sum(1 for v in by_task.values() if v > 1)
        extra.append(f"raw_exec_starts={sum(starts.values())} distinct_attempts={len(starts)} raw_dups_same_attempt={dups} tasks_with_retry={retried_tasks}")
    if os.path.exists(os.path.join(d, "bench.log")):
        btxt = open(os.path.join(d, "bench.log"), errors="replace").read()
        for pat in ("lidos=", "roteados=", "sem_assinante=", "caixa_cheia=", "caixa_fechada=", "stream_end"):
            m = re.search(rf"{pat}\d+", btxt)
            if m:
                extra.append(m.group(0))
    if os.path.exists(os.path.join(d, "orch.log")):
        otxt = open(os.path.join(d, "orch.log"), errors="replace").read()
        extra.append(f"orch_deadline_expired={otxt.count('DEADLINE_EXCEEDED')}")
        extra.append(f"orch_reassigned={otxt.count('reassigned') + otxt.count('reatribu')}")
    print(f"  {name}: tot={s['total']} distinct_ids={s['distinct_ids']} ok={s['ok_total']} st={s['statuses']} wall={s['wall_s']:.2f}s {' '.join(extra)}")
