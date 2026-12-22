#!/usr/bin/env python3
"""Copia um arquivo entre duas VMs do inventario SEM expor o conteudo.

Utilitario para segredos de infraestrutura (credenciais de banco): o arquivo
viaja por SFTP de uma VM para outra e NADA do conteudo e impresso — so o
caminho, o tamanho e a permissao aplicada no destino.

Uso:
    python vm_copy.py <inv_origem> <host_origem> <caminho_origem> \
                      <inv_destino> <host_destino> <caminho_destino> [modo]

Exemplo:
    python vm_copy.py inv.ini 192.168.1.52 /home/spsql/pg_credentials.md \
                      inv2.ini 192.168.1.62 /home/agent/.cache/tese-mcp/pg_credentials.md 600
"""
from __future__ import annotations

import os
import stat
import sys

import paramiko

from vm_exec import load_inventory  # mesma pasta


def _connect(inv_path: str, target: str) -> paramiko.SSHClient:
    hosts = load_inventory(inv_path)
    host = hosts.get(target) or next(
        (h for h in hosts.values() if h["address"] == target), None
    )
    if host is None:
        raise SystemExit(f"host {target} nao encontrado em {inv_path}")
    if not host["user"] or not host["password"]:
        raise SystemExit(f"host {target} sem usuario/senha no inventario")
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
    return client


def main() -> int:
    if len(sys.argv) not in (7, 8):
        print(__doc__)
        return 2
    src_inv, src_host, src_path, dst_inv, dst_host, dst_path = sys.argv[1:7]
    mode = int(sys.argv[7], 8) if len(sys.argv) == 8 else 0o600

    src = _connect(src_inv, src_host)
    try:
        sftp_src = src.open_sftp()
        with sftp_src.open(src_path, "rb") as fh:
            data = fh.read()
        sftp_src.close()
    finally:
        src.close()

    dst = _connect(dst_inv, dst_host)
    try:
        sftp_dst = dst.open_sftp()
        parent = os.path.dirname(dst_path)
        if parent:
            try:
                sftp_dst.stat(parent)
            except FileNotFoundError:
                # cria os diretorios intermediarios (sem ecoar conteudo)
                parts = parent.strip("/").split("/")
                current = ""
                for part in parts:
                    current = f"{current}/{part}"
                    try:
                        sftp_dst.stat(current)
                    except FileNotFoundError:
                        sftp_dst.mkdir(current, 0o700)
        with sftp_dst.open(dst_path, "wb") as fh:
            fh.write(data)
        sftp_dst.chmod(dst_path, mode)
        st = sftp_dst.stat(dst_path)
        sftp_dst.close()
    finally:
        dst.close()

    print(
        f"copiado: {src_host}:{src_path} -> {dst_host}:{dst_path} "
        f"({st.st_size} bytes, modo {stat.S_IMODE(st.st_mode):o})"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
