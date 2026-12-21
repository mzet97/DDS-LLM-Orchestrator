#!/usr/bin/env python3
"""Analisa uma execução do t01_run.sh: casa, por ID, o desfecho que o cliente
viu (JSONL do dds-bench) com a telemetria do agente e do bench (logs).

  analyze_t01.py <dir da execução> [--ids N] [--serie]

`--serie` imprime a linha por segundo do diagnóstico dos caches (execução
instrumentada) dos dois processos.

Para cada par imprime: contagens por desfecho, instante da primeira recusa de
cache em cada processo (relativo ao início do bench), os contadores finais
quando a execução é instrumentada, e a reconstrução dos primeiros N IDs com
falha: instante do envio, se o agente concluiu e se o envio veio antes ou
depois da primeira recusa de cada processo. Os IDs saem anonimizados
(sha256 truncado). Só le arquivos; não altera nada.
"""
import glob
import hashlib
import json
import os
import re
import sys
from datetime import datetime, timezone

TS = re.compile(r"^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d+)Z\s+(\w+)\s+(\S+):\s(.*)$")
FIELD = re.compile(r'(\w+)=("(?:[^"\\]|\\.)*"|\S+)')
ANSI = re.compile(r"\x1b\[[0-9;]*m")


def epoch(ts):
    """Os logs das VMs saem em UTC (sufixo Z): nunca interpretar na hora local."""
    return datetime.strptime(ts, "%Y-%m-%dT%H:%M:%S.%f").replace(tzinfo=timezone.utc).timestamp()


def anon(task_id):
    return hashlib.sha256(task_id.encode()).hexdigest()[:12]


def parse_log(path):
    """Devolve (eventos, primeira_recusa, series_cache_stats, ultimas_stats)."""
    events, first_reject, series, last = [], None, {}, {}
    if not os.path.isfile(path):
        return events, first_reject, series, last
    with open(path, "r", encoding="utf-8", errors="replace") as fh:
        for raw in fh:
            m = TS.match(ANSI.sub("", raw.rstrip("\n")))
            if not m:
                continue
            ts, _level, target, rest = m.groups()
            fields = {k: v.strip('"') for k, v in FIELD.findall(rest)}
            if "task cache full" in rest and first_reject is None:
                first_reject = epoch(ts)
            if target.endswith("cache_stats"):
                series.setdefault("cache_stats", []).append((ts, fields))
                last["cache_stats"] = fields
            elif target.endswith("agent_stats"):
                last["agent_stats"] = fields
            elif target.endswith("bench_stats"):
                last["bench_stats"] = fields
            elif "task concluída" in rest and "task_id" in fields:
                events.append(fields["task_id"])
    return events, first_reject, series, last


def main():
    # O console do Windows pode estar em cp1252: a saída sai em UTF-8.
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="replace")
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    show = 4
    serie = "--serie" in sys.argv[1:]
    for a in sys.argv[1:]:
        if a.startswith("--ids="):
            show = int(a.split("=", 1)[1])
    if not args:
        raise SystemExit(__doc__)
    root = args[0]
    for sub in sorted(d for d in os.listdir(root) if os.path.isdir(os.path.join(root, d))):
        d = os.path.join(root, sub)
        jsonls = glob.glob(os.path.join(d, "*.jsonl"))
        bench_log = os.path.join(d, "bench.log")
        agent_log = os.path.join(d, "agent.log")
        if not jsonls or not os.path.isfile(bench_log):
            continue
        records = []
        for path in jsonls:
            with open(path, "r", encoding="utf-8", errors="replace") as fh:
                records += [json.loads(line) for line in fh if line.strip()]
        # Início do bench: primeiro carimbo de tempo do log do próprio bench.
        with open(bench_log, "r", encoding="utf-8", errors="replace") as fh:
            first = next((ln for ln in fh if TS.match(ANSI.sub("", ln))), None)
        t0 = epoch(TS.match(ANSI.sub("", first)).group(1)) if first else None
        concluded, agent_reject, agent_series, agent_last = parse_log(agent_log)
        _unused, bench_reject, bench_series, bench_last = parse_log(bench_log)
        by = {}
        for r in records:
            by[r.get("status", "?")] = by.get(r.get("status", "?"), 0) + 1
        print(f"\n== {sub}: {len(records)} registros " + " ".join(f"{k}={v}" for k, v in sorted(by.items())))
        if t0 is not None:
            ends = [r["finished_at_ns"] / 1e9 for r in records if r.get("finished_at_ns")]
            if ends:
                print(f"   janela: bench de +0,00 s a +{max(ends) - t0:.2f} s")
        for name, rej in (("agente", agent_reject), ("bench", bench_reject)):
            if rej is not None and t0 is not None:
                print(f"   1ª recusa de cache — {name}: +{rej - t0:.2f} s")
        if agent_reject is not None and bench_reject is not None:
            print(f"   Δ entre as duas primeiras recusas: {abs(agent_reject - bench_reject) * 1000:.1f} ms")
        for name, last in (("agente", agent_last), ("bench", bench_last)):
            cs = last.get("cache_stats")
            if cs:
                key = "agent_stats" if name == "agente" else "bench_stats"
                extra = " ".join(f"{k}={v}" for k, v in last.get(key, {}).items())
                # T-914-08b: só existe nas execuções com o diagnóstico dos outputs.
                outs = (f" outputs_len={cs['outputs_len']} output_key_rejections={cs['output_key_rejections']}"
                        + (f" output_keys_evicted={cs['output_keys_evicted']}" if "output_keys_evicted" in cs else "")
                        if "output_key_rejections" in cs else "")
                print(f"   {name} (instrumentado): tasks_len={cs.get('tasks_len')} tasks_rejected={cs.get('tasks_rejected')} "
                      f"tasks_evicted={cs.get('tasks_evicted')} cache_rejections={cs.get('cache_rejections')} "
                      f"rejections_by_kind={cs.get('rejections_by_kind', 'nenhuma')} "
                      f"output_bytes_rejected={cs.get('output_bytes_rejected')} rss_kb={cs.get('rss_kb')}{(' ' + extra) if extra else ''}{outs}")
        if serie:
            pontos = sorted({ts for side in (agent_series, bench_series) for ts, _ in side.get("cache_stats", [])})
            print("   série (segundo; tasks_len/recusas/RSS MiB [outputs_len/blocos recusados por teto de chaves]):")
            for ts in pontos:
                cel = []
                for side in (agent_series, bench_series):
                    cs = dict(side.get("cache_stats", [])).get(ts)
                    if cs is None:
                        cel.append("·")
                        continue
                    c = (f"{cs.get('tasks_len')}/{int(cs.get('tasks_rejected', 0)) + int(cs.get('cache_rejections', 0))}/"
                         f"{int(cs.get('rss_kb', 0)) // 1024}")
                    if "output_key_rejections" in cs:
                        kr = sum(int(v.split("=")[1]) for v in cs["output_key_rejections"].split(",") if "=" in v)
                        c += f" [{cs.get('outputs_len')}/{kr}]"
                    cel.append(c)
                if t0 is not None:
                    print(f"     +{epoch(ts) - t0:6.2f}s  agente {cel[0]:>14}  bench {cel[1]:>14}")
        concl = set(concluded)
        print(f"   tasks concluídas pelo agente (linhas de log): {len(concl)}")
        failed = sorted((r for r in records if r.get("status") != "ok"), key=lambda r: r.get("started_at_ns", 0))
        ok_after = sum(1 for r in records if r.get("status") == "ok" and agent_reject is not None
                       and t0 is not None and r.get("started_at_ns", 0) / 1e9 > agent_reject + 0.05)
        failed_before = sum(1 for r in failed if agent_reject is not None and t0 is not None
                            and r.get("started_at_ns", 0) / 1e9 < agent_reject - 0.05)
        print(f"   IDs com falha enviados ANTES da 1ª recusa: {failed_before}; IDs ok enviados DEPOIS dela: {ok_after}")
        for r in failed[:show]:
            sent = (r["started_at_ns"] / 1e9 - t0) if t0 is not None else float("nan")
            rel = "-" if agent_reject is None else ("depois" if sent >= agent_reject - t0 - 0.05 else "ANTES")
            print(f"     id={anon(r['trace_id'])} envio=+{sent:.3f}s ({rel} da recusa) status={r.get('status')} "
                  f"concluída_no_agente={'sim' if r['trace_id'] in concl else 'não'}")
        if len(failed) > show:
            print(f"     … mais {len(failed) - show} IDs com falha")


if __name__ == "__main__":
    main()
