#!/usr/bin/env python3
"""Empacota execuções (runs/<rótulo>/) já baixadas da VM para evidence/<etapa>/.

  pack_runs.py <dir baixado> <destino> --vm 63

Copia, por execução, o manifest e os logs (test, clippy, fmt, bench, apply, trace,
build), sem `pids` nem sentinela — os `.log` viram `_log.txt`, porque o repositório
ignora `*.log` —, trocando o diretório raiz da campanha na VM por `<R>`,
qualquer caminho `/home/<usuário>` por `<HOME>` e os endereços IPv4 privados
da LAN por `<LAN>` (o traço do CycloneDDS lista a interface escolhida). Gera `INDEX.txt` (uma linha
por execução: rótulo, VM, commit, estado da árvore, resultado e as linhas
principais do log) e `SHA256SUMS.txt`. Não grava credencial: só lê o que está
nos arquivos baixados.
"""
import hashlib
import io
import os
import re
import sys

ROOT_RE = re.compile(r"/home/[^/\s\"']+/dds-e2-2026-12-21")
HOME_RE = re.compile(r"/home/[^/\s\"']+")
IP_RE = re.compile(r"\b(?:\d{1,3}\.){3}\d{1,3}\b")
LOGS = ("test.log", "clippy.log", "fmt.log", "bench.log", "apply.log", "trace.log", "build.log")
KEY = (
    ("test.log", re.compile(r"^(test result:|test .* \.\.\. FAILED|error: \d+ targets? failed|error: test failed|TEST rc=)|^\[\d+\] (output_cache_flow|cache_admission_dds):")),
    ("bench.log", re.compile(r"^(topic_caches_|write_loan|cache_|dhat)|^\s+time:|change:|No change in performance|Performance has|BENCH rc=")),
    ("fmt.log", re.compile(r"^FMT rc=|^(error|warning)(\[|:)")),
    ("clippy.log", re.compile(r"^(error|warning)(\[|:)")),
    ("trace.log", re.compile(r"Failed|error|out of range")),
    ("build.log", re.compile(r"^BUILD|^(error|warning)(\[|:)")),
)


def sem_lan(match):
    """Troca um endereço IPv4 privado (RFC 1918) por <LAN>; os demais ficam."""
    o = [int(x) for x in match.group(0).split(".")]
    if o[0] == 10 or (o[0] == 192 and o[1] == 168) or (o[0] == 172 and 16 <= o[1] <= 31):
        return "<LAN>"
    return match.group(0)


def clean(text):
    text = ROOT_RE.sub("<R>", text)
    text = HOME_RE.sub("<HOME>", text)
    return IP_RE.sub(sem_lan, text)


def main():
    a = [x for x in sys.argv[1:] if not x.startswith("--")]
    if len(a) != 2:
        raise SystemExit(__doc__)
    vm = next((x.split("=", 1)[1] for x in sys.argv[1:] if x.startswith("--vm=")), "?")
    src, dst = a
    os.makedirs(dst, exist_ok=True)
    index = []
    sums = []
    for label in sorted(os.listdir(src)):
        run = os.path.join(src, label)
        if not os.path.isdir(run) or not os.path.isfile(os.path.join(run, "manifest.txt")):
            continue
        out = os.path.join(dst, label)
        os.makedirs(out, exist_ok=True)
        # A VM pode ser dada por execução (`<execução>/.vm`, escrito ao montar
        # o diretório baixado) quando o mesmo pacote reúne VMs diferentes.
        marca = os.path.join(run, ".vm")
        vm_run = io.open(marca, encoding="utf-8").read().strip() if os.path.isfile(marca) else vm
        man = {}
        keys = []
        # Além do manifest e dos logs de gate: as saídas de `perf stat`
        # (`perfstat_*.txt`), do Criterion sob ele (`perfcrit_*.txt`) e da
        # comparação de código de máquina (`disassembly.txt`, `dump_*.txt`).
        # Listagem maior que 150 KB (a função inteira do benchmark) fica de fora.
        extras = [
            n for n in sorted(os.listdir(run))
            if n.endswith(".txt") and n not in LOGS + ("manifest.txt",)
            and os.path.getsize(os.path.join(run, n)) <= 150_000
        ]
        for name in ["manifest.txt"] + list(LOGS) + extras:
            path = os.path.join(run, name)
            if not os.path.isfile(path) or os.path.getsize(path) == 0:
                continue
            text = clean(io.open(path, encoding="utf-8", errors="replace").read())
            # O repositório ignora *.log: a cópia versionada termina em _log.txt.
            saida = name[:-4] + "_log.txt" if name.endswith(".log") else name
            with io.open(os.path.join(out, saida), "w", encoding="utf-8", newline="\n") as fh:
                fh.write(text)
            if name == "manifest.txt":
                for line in text.splitlines():
                    # `manifest_src` grava `diff_sha256` e `diff_linhas` soltos
                    # no INÍCIO da execução (árvore como estava, às vezes com o
                    # patch de uma execução anterior); `test914.sh`/`check914.sh`
                    # gravam o par depois de aplicar o `wip.patch` — é o que vale.
                    par = re.match(r"^diff_sha256=(\S+) diff_linhas=(\d+)$", line)
                    if par:
                        man["diff_sha256"], man["diff_linhas"] = par.group(1), par.group(2)
                    else:
                        k, _, v = line.partition("=")
                        man.setdefault(k, v)
            for lname, rx in KEY:
                if lname == name:
                    keys += [ln.strip() for ln in text.splitlines() if rx.search(ln)]
        diff = man.get("diff_sha256", "")
        tree = "limpa" if man.get("diff_linhas") == "0" else f"+patch {diff[:12]} ({man.get('diff_linhas', '?')} linhas)"
        head = man.get("git_head", "?")[:7]
        index.append(
            f"{label} | .{vm_run} | {head} | {tree} | {man.get('inicio_utc', '?')} → {man.get('fim_utc', '?')} | "
            f"{man.get('resultado', man.get('rc', '?'))} | {man.get('rustc_na_arvore', man.get('rustc_vm_default', '?'))}"
        )
        index += [f"    {k}" for k in keys]
        for name in sorted(os.listdir(out)):
            digest = hashlib.sha256(io.open(os.path.join(out, name), "rb").read()).hexdigest()
            sums.append(f"{digest}  {label}/{name}")
    # Cada execução seguida das suas linhas de log, em ordem de rótulo.
    blocks, cur = [], None
    for line in index:
        if line.startswith("    "):
            cur.append(line)
        else:
            cur = [line]
            blocks.append(cur)
    blocks.sort(key=lambda b: b[0].split(" | ")[0])
    with io.open(os.path.join(dst, "INDEX.txt"), "w", encoding="utf-8", newline="\n") as fh:
        fh.write(
            "Execuções da fase 914 baixadas da VM (resumo; os arquivos de cada diretório são os originais da VM,\n"
            "com o diretório raiz da campanha trocado por <R> e os logs renomeados para *_log.txt, porque o repositório\n"
            "ignora *.log). Colunas: rótulo | VM | commit | estado da árvore\n"
            "(limpa = sem patch; +patch = sha256 do `git diff HEAD` aplicado) | início → fim (UTC) | resultado | rustc.\n"
            "Abaixo de cada execução vêm as linhas principais do log.\n\n"
        )
        for b in blocks:
            fh.write("\n".join(b) + "\n")
    with io.open(os.path.join(dst, "SHA256SUMS.txt"), "w", encoding="utf-8", newline="\n") as fh:
        fh.write("\n".join(sums) + "\n")
    print(f"{len(blocks)} execuções, {len(sums)} arquivos -> {dst}")


if __name__ == "__main__":
    main()
