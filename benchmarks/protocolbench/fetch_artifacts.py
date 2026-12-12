#!/usr/bin/env python3
"""Baixa os artefatos congelados do ProtocolBench e verifica a integridade.

Regras:
- SOMENTE leitura de rede em raw.githubusercontent.com, no commit congelado;
- nada e escrito dentro da arvore versionada: o destino padrao e
  benchmarks/protocolbench/.cache/artifacts (ignorado pelo git);
- cada arquivo e verificado por git blob sha1 + tamanho contra
  workload/manifest.json; qualquer divergencia aborta com exit 1;
- nenhum provedor de inferencia e chamado.

Uso:  python benchmarks/protocolbench/fetch_artifacts.py [--dest DIR] [--only ROLE]
"""
from __future__ import annotations

import argparse
import hashlib
import json
import sys
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
MANIFEST = HERE / "workload" / "manifest.json"


def git_blob_sha1(data: bytes) -> str:
    return hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="fetch verificado do ProtocolBench")
    parser.add_argument("--dest", default=str(HERE / ".cache" / "artifacts"))
    parser.add_argument("--only", default="", help="filtra por role (code|config|workload|validator|license|doc)")
    args = parser.parse_args(argv)

    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    dest = Path(args.dest)
    resolved = dest.resolve()
    cache_root = (HERE / ".cache").resolve()
    inside_repo = HERE in resolved.parents or resolved == HERE
    inside_cache = resolved == cache_root or cache_root in resolved.parents
    if inside_repo and not inside_cache:
        print("recusado: destino dentro do diretorio versionado do adaptador (use .cache/)", file=sys.stderr)
        return 2
    dest.mkdir(parents=True, exist_ok=True)

    baixados = 0
    ja_presentes = 0
    falhas: list[str] = []
    for art in manifest["artifacts"]:
        if args.only and art["role"] != args.only:
            continue
        target = dest / art["path"]
        if target.exists() and git_blob_sha1(target.read_bytes()) == art["git_blob_sha1"]:
            ja_presentes += 1
            continue
        target.parent.mkdir(parents=True, exist_ok=True)
        try:
            with urllib.request.urlopen(art["url"], timeout=60) as resp:
                data = resp.read()
        except Exception as exc:  # rede: reporta e segue
            falhas.append(f"{art['path']}: download falhou ({exc})")
            continue
        digest = git_blob_sha1(data)
        if digest != art["git_blob_sha1"] or len(data) != art["size"]:
            falhas.append(
                f"{art['path']}: integridade violada ({digest} != {art['git_blob_sha1']})"
            )
            continue
        target.write_bytes(data)
        baixados += 1

    print(json.dumps({
        "destino": str(dest),
        "baixados": baixados,
        "ja_presentes": ja_presentes,
        "falhas": falhas,
        "chamadas_pagas": "nenhuma",
    }, indent=2, ensure_ascii=False))
    return 1 if falhas else 0


if __name__ == "__main__":
    raise SystemExit(main())
