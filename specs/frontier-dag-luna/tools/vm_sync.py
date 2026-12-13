#!/usr/bin/env python3
"""Sincroniza o workspace Rust (fontes) para uma VM via SFTP.

Copia apenas o necessario para compilar/testar: Cargo.toml, Cargo.lock e
crates/. Ignora target/, .git/, specs/, workers/, dist/ e arquivos grandes.
Nao toca em ~/tese (copia implantada): o destino e um diretorio novo.

Uso:
    python vm_sync.py <inventory.ini> <host|ip> <origem_local> <destino_remoto>
"""
from __future__ import annotations

import os
import sys

import paramiko

from vm_exec import load_inventory  # mesma pasta

SKIP_DIRS = {"target", ".git", "node_modules", "__pycache__", "dist"}
MAX_BYTES = 5 * 1024 * 1024
INCLUDE_TOP = {
    "Cargo.toml",
    "Cargo.lock",
    "deny.toml",
    ".cargo/audit.toml",
    ".env",
    # artefatos citados pela carga real (caso real-04) e pelo sandbox
    "README.md",
    "AGENTS.md",
}


def walk(root: str):
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS]
        rel_dir = os.path.relpath(dirpath, root)
        for name in filenames:
            rel = os.path.normpath(os.path.join(rel_dir, name))
            if rel.startswith(".."):
                continue
            rel_posix = rel.replace(os.sep, "/")
            top = rel_posix.split("/")[0]
            # crates/ (codigo), config/ (catalogo de modelos) e tools/
            # (scripts de gate) sao necessarios para compilar/testar.
            specs_tools = rel.replace(os.sep, "/").startswith(
                "specs/frontier-dag-luna/tools"
            )
            # FIX09/W5: a evidência da prontidão experimental é lida por testes
            # (fixture de paridade, contrato do ledger, lockfile experimental),
            # então precisa acompanhar o código na VM.
            specs_evidence = rel.replace(os.sep, "/").startswith(
                "specs/experimental-readiness/evidence"
            )
            if (
                top in {"crates", "config", "tools", "baselines"}
                or rel_posix in INCLUDE_TOP
                or specs_tools
                or specs_evidence
            ):
                yield os.path.join(dirpath, name), rel


def main() -> int:
    if len(sys.argv) != 5:
        print(__doc__)
        return 2
    inv_path, target, src_root, dst_root = sys.argv[1:5]
    hosts = load_inventory(inv_path)
    host = hosts.get(target) or next(
        (h for h in hosts.values() if h["address"] == target), None
    )
    if host is None:
        print(f"host {target} nao encontrado", file=sys.stderr)
        return 3

    client = paramiko.SSHClient()
    client.set_missing_host_key_policy(paramiko.AutoAddPolicy())
    client.connect(
        host["address"],
        username=host["user"],
        password=host["password"],
        timeout=20,
        look_for_keys=False,
        allow_agent=False,
    )
    sftp = client.open_sftp()
    copied = 0
    skipped = 0
    total = 0
    made: set[str] = set()

    def ensure_dir(remote_dir: str) -> None:
        if remote_dir in made:
            return
        parts = remote_dir.strip("/").split("/")
        path = ""
        for part in parts:
            path = f"{path}/{part}" if path else f"/{part}"
            try:
                sftp.stat(path)
            except FileNotFoundError:
                sftp.mkdir(path)
        made.add(remote_dir)

    try:
        for local_path, rel in walk(src_root):
            size = os.path.getsize(local_path)
            if size > MAX_BYTES:
                skipped += 1
                continue
            remote_path = f"{dst_root.rstrip('/')}/{rel.replace(os.sep, '/')}"
            ensure_dir(os.path.dirname(remote_path))
            sftp.put(local_path, remote_path)
            copied += 1
            total += size
    finally:
        sftp.close()
        client.close()

    print(f"copiados={copied} bytes={total} ignorados={skipped}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
