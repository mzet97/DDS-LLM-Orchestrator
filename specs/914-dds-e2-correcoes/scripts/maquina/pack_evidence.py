#!/usr/bin/env python3
"""Monta a pasta de evidência compacta de uma execução do t01_run.sh.

  pack_evidence.py <dir da execução (baixado da VM)> <dir de destino> [--jsonl]

Copia só o que cabe no repositório: manifest, resumo, `bench.log` e `res.csv` de
cada par, mais a análise do `analyze_t01.py` e as somas SHA-256 de TODOS os
arquivos da execução (os que ficaram só na VM inclusos — os JSONL e o
`agent.log` brutos continuam na VM, identificados pela soma). Com `--jsonl` os
JSONL também entram. Lê de um diretório e escreve no outro; não altera a origem.
Nas cópias sai o usuário da VM (`/home/<usuário>` vira `<HOME>`) e os endereços
IPv4 privados da LAN (viram `<LAN>`); as somas são das originais, na VM.
"""
import glob
import hashlib
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
KEEP = ("manifest.txt", "summary.txt", "bench.log", "res.csv")
ANSI = re.compile(rb"\x1b\[[0-9;]*m")
HOME_RE = re.compile(r"/home/[^/\s\"']+")
IP_RE = re.compile(r"\b(?:\d{1,3}\.){3}\d{1,3}\b")


def sem_lan(match):
    """Troca um endereço IPv4 privado (RFC 1918) por <LAN>; os demais ficam."""
    o = [int(x) for x in match.group(0).split(".")]
    if o[0] == 10 or (o[0] == 192 and o[1] == 168) or (o[0] == 172 and 16 <= o[1] <= 31):
        return "<LAN>"
    return match.group(0)


def clean(text):
    return IP_RE.sub(sem_lan, HOME_RE.sub("<HOME>", text))


def copy_clean(path, out):
    """Copia um arquivo de texto: sem ANSI (logs), com LF, sem usuário da VM nem LAN."""
    with open(path, "rb") as fh:
        raw = fh.read()
    if path.endswith(".log"):
        raw = ANSI.sub(b"", raw)
    with open(out, "w", encoding="utf-8", newline="\n") as oh:
        oh.write(clean(raw.decode("utf-8", errors="replace")).replace("\r\n", "\n"))


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for block in iter(lambda: fh.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    with_jsonl = "--jsonl" in sys.argv[1:]
    if len(args) != 2:
        raise SystemExit(__doc__)
    src, dst = os.path.abspath(args[0]), os.path.abspath(args[1])
    if not os.path.isfile(os.path.join(src, "summary.txt")):
        raise SystemExit(f"{src} não é um diretório de execução do t01_run.sh")
    os.makedirs(dst, exist_ok=True)
    sums = []
    for root, _, files in os.walk(src):
        for name in sorted(files):
            path = os.path.join(root, name)
            rel = os.path.relpath(path, src)
            sums.append(f"{sha256(path)}  {rel}")
            if name not in KEEP and not (with_jsonl and name.endswith(".jsonl")):
                continue
            # `*.log` está no .gitignore da raiz: a cópia sai com sufixo .txt.
            out = os.path.join(dst, os.path.dirname(rel), name[:-4] + "_log.txt" if name == "bench.log" else name)
            os.makedirs(os.path.dirname(out), exist_ok=True)
            copy_clean(path, out)
    with open(os.path.join(dst, "SHA256SUMS.txt"), "w", encoding="utf-8", newline="\n") as fh:
        fh.write("# Somas dos arquivos brutos da execução, como estão na VM\n")
        fh.write("\n".join(sums) + "\n")
    r = subprocess.run([sys.executable, "-I", os.path.join(HERE, "analyze_t01.py"), src, "--ids=8"],
                       capture_output=True, text=True, encoding="utf-8")
    with open(os.path.join(dst, "ANALISE.txt"), "w", encoding="utf-8", newline="\n") as fh:
        fh.write(clean(r.stdout))
        if r.returncode != 0:
            fh.write(f"\n[analyze_t01.py rc={r.returncode}]\n{r.stderr}")
    # Série por segundo do diagnóstico dos caches (vazia quando a execução não
    # foi instrumentada).
    r2 = subprocess.run([sys.executable, "-I", os.path.join(HERE, "analyze_t01.py"), src, "--ids=0", "--serie"],
                        capture_output=True, text=True, encoding="utf-8")
    with open(os.path.join(dst, "SERIE.txt"), "w", encoding="utf-8", newline="\n") as fh:
        fh.write(clean(r2.stdout))
        if r2.returncode != 0:
            fh.write(f"\n[analyze_t01.py --serie rc={r2.returncode}]\n{r2.stderr}")
    # Cadeia de eventos dos primeiros IDs com falha de cada par (recon_t01.py).
    for sub in sorted(d for d in os.listdir(src) if os.path.isdir(os.path.join(src, d))):
        pair = os.path.join(src, sub)
        if not glob.glob(os.path.join(pair, "*.jsonl")) or not os.path.isfile(os.path.join(pair, "agent.log")):
            continue
        r3 = subprocess.run([sys.executable, "-I", os.path.join(HERE, "recon_t01.py"), pair, "--ids=3"],
                            capture_output=True, text=True, encoding="utf-8")
        out_dir = os.path.join(dst, sub)
        os.makedirs(out_dir, exist_ok=True)
        with open(os.path.join(out_dir, "RECON.txt"), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(clean(r3.stdout))
            if r3.returncode != 0:
                fh.write(f"\n[recon_t01.py rc={r3.returncode}]\n{r3.stderr}")
    print(f"{len(sums)} arquivos somados; evidência em {dst} (analyze rc={r.returncode}/{r2.returncode})")


if __name__ == "__main__":
    main()
