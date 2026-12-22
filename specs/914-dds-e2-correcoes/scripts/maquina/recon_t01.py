#!/usr/bin/env python3
"""Reconstrói, para os primeiros IDs com falha de um par, a cadeia de eventos
por processo: envio (JSONL do cliente), admissão/claim/execução/blocos/
terminal (linhas do log do agente que citam o ID), leitura (desfecho do
cliente). Conta amostras e IDs distintos separadamente.

  recon_t01.py <dir do par> [--ids N]

Os IDs saem anonimizados (sha256 truncado). Só lê arquivos.
"""
import glob
import hashlib
import json
import os
import re
import sys
from datetime import datetime, timezone

ANSI = re.compile(r"\x1b\[[0-9;]*m")
TS = re.compile(r"^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d+)Z")


def anon(task_id):
    return hashlib.sha256(task_id.encode()).hexdigest()[:12]


def main():
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="replace")
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    show = next((int(a.split("=", 1)[1]) for a in sys.argv[1:] if a.startswith("--ids=")), 3)
    d = args[0]
    records = []
    for path in glob.glob(os.path.join(d, "*.jsonl")):
        with open(path, "r", encoding="utf-8", errors="replace") as fh:
            records += [json.loads(ln) for ln in fh if ln.strip()]
    logs = {}
    for name in ("bench.log", "agent.log"):
        with open(os.path.join(d, name), "r", encoding="utf-8", errors="replace") as fh:
            logs[name] = [ANSI.sub("", ln.rstrip("\n")) for ln in fh]
    first_ts = next(TS.match(ln).group(1) for ln in logs["bench.log"] if TS.match(ln))
    t0 = datetime.strptime(first_ts, "%Y-%m-%dT%H:%M:%S.%f").replace(tzinfo=timezone.utc).timestamp()
    failed = sorted((r for r in records if r.get("status") != "ok"), key=lambda r: r.get("started_at_ns", 0))
    ok = [r for r in records if r.get("status") == "ok"]
    print(f"== {os.path.basename(d)}: {len(records)} registros = {len(ok)} ok + {len(failed)} com falha")
    ids = {r["trace_id"] for r in records}
    print(f"   IDs distintos: {len(ids)}; amostras_status (contador do bench): "
          f"veja summary.txt; IDs com falha distintos: {len({r['trace_id'] for r in failed})}")
    print("   primeiros IDs com falha (tempos desde a 1ª linha do log do bench):")
    for r in failed[:show]:
        tid = r["trace_id"]
        sent = r["started_at_ns"] / 1e9 - t0
        end = r.get("finished_at_ns", 0) / 1e9 - t0
        a_lines = [ln for ln in logs["agent.log"] if tid in ln]
        b_lines = [ln for ln in logs["bench.log"] if tid in ln]
        concl = any("task concluída" in ln for ln in a_lines)
        claim = any("claim" in ln.lower() for ln in a_lines)
        print(f"     id={anon(tid)} retry_count={r.get('retry_count', 'n/d no JSONL')} envio=+{sent:.3f}s "
              f"fim=+{end:.3f}s status={r.get('status')} latency_ms={r.get('latency_ms')}")
        print(f"       agente: {len(a_lines)} linha(s) com o ID; claim={claim}; concluída={concl}")
        for ln in a_lines[:3]:
            # O ID bruto é trocado pela forma anonimizada também dentro da linha.
            print(f"         {ln.replace(tid, anon(tid))[:150]}")
        print(f"       cliente: {len(b_lines)} linha(s) com o ID; campos de tempo ausentes no registro: "
              f"{[k for k in ('t_agent_queue_ns', 't_inference_ns') if k not in r]}")


if __name__ == "__main__":
    main()
