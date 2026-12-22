#!/usr/bin/env python3
"""Tabela antes/depois por célula a partir das pastas de evidência (ANALISE.txt
e res.csv de cada par, como as que o analyze_t01.py e o pack_evidence.py
montam).

  tabela_e2.py <rotulo>=<dir de evidência> [<rotulo>=<dir> ...] [--md]

Uma linha por célula e por rodada: registros/ok, janela medida, vazão útil
(ok ÷ janela), CPU acumulada e RSS máximo do agente e do cliente. A janela é a
do bench (do início ao fim da medição): numa corrida com timeouts ela inclui a
espera pelo prazo, por isso a vazão útil de antes e depois não se compara sem
ler a coluna de timeouts. CPU e RSS vêm de /proc, amostrados a cada 0,5 s.
"""
import csv
import io
import os
import re
import sys


def num(l, k):
    try:
        return float((l.get(k) or "").strip())
    except ValueError:
        return None


def par(dirp, sub):
    p = os.path.join(dirp, sub, "res.csv")
    if not os.path.isfile(p):
        return None
    linhas = [l for l in csv.DictReader(io.open(p, encoding="utf-8")) if num(l, "agent_cpu_s") is not None]
    if not linhas:
        return None
    return dict(
        agent_cpu=num(linhas[-1], "agent_cpu_s"),
        bench_cpu=num(linhas[-1], "bench_cpu_s"),
        agent_rss=max(num(l, "agent_rss_kb") or 0 for l in linhas) / 1024,
        bench_rss=max(num(l, "bench_rss_kb") or 0 for l in linhas) / 1024,
    )


def analise(dirp, sub):
    p = os.path.join(dirp, "ANALISE.txt")
    if not os.path.isfile(p):
        return None
    s = io.open(p, encoding="utf-8").read()
    m = re.search(r"== " + re.escape(sub) + r": (\d+) registros ok=(\d+)", s)
    w = re.search(
        r"== " + re.escape(sub) + r":.*?janela: bench de \+[\d.,]+ s a \+([\d.,]+) s", s, re.S
    )
    if not (m and w):
        return None
    return int(m.group(1)), int(m.group(2)), float(w.group(1).replace(",", "."))


def main():
    a = sys.argv[1:]
    md = "--md" in a
    rodadas = [x.split("=", 1) for x in a if not x.startswith("--")]
    subs = []
    for _, d in rodadas:
        if os.path.isdir(d):
            subs += [x for x in sorted(os.listdir(d)) if os.path.isfile(os.path.join(d, x, "res.csv"))]
    subs = sorted(dict.fromkeys(subs))
    br = float(os.environ.get("BR", "0"))  # reservado: amostras de aquecimento (não usado)
    del br
    if md:
        print("| Célula | Rodada | Registros | OK | Falhas | Janela (s) | Vazão útil (ok/s) | CPU agente (s) | CPU cliente (s) | RSS máx. agente (MiB) | RSS máx. cliente (MiB) |")
        print("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
    else:
        print("celula | rodada | registros | ok | falhas | janela_s | vazao_util_ok_por_s | cpu_agente_s | cpu_cliente_s | rss_max_agente_MiB | rss_max_cliente_MiB")
    for sub in subs:
        for nome, d in rodadas:
            r, x = par(d, sub), analise(d, sub)
            if r is None or x is None:
                continue
            reg, ok, fim = x
            falhas = reg - ok
            cel = sub.replace("w", "", 1).replace("_d", " × ", 1).replace("_", " ", 1).replace("per-worker", "per-worker").replace("shared", "shared")
            if md:
                print(f"| {cel} | `{nome}` | {reg} | {ok} | {falhas} | {fim:.1f} | {ok / fim:.0f} | {r['agent_cpu']:.2f} | {r['bench_cpu']:.2f} | {r['agent_rss']:.1f} | {r['bench_rss']:.1f} |")
            else:
                print(f"{sub} | {nome} | {reg} | {ok} | {falhas} | {fim:.2f} | {ok / fim:.1f} | {r['agent_cpu']:.2f} | {r['bench_cpu']:.2f} | {r['agent_rss']:.1f} | {r['bench_rss']:.1f}")


if __name__ == "__main__":
    main()
