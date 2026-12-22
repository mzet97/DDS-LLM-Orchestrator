#!/usr/bin/env python3
"""Baixa UM arquivo de uma VM do inventario Ansible via SFTP.

Espelho de `vm_sync.py` (que so empurra). A senha vem do inventory.ini em
TEMPO DE EXECUCAO: nunca aparece no comando, no log desta sessao nem na saida.

Uso:
    python vm_fetch.py <inventory.ini> <host|ip> <caminho_remoto> <destino_local>
"""
from __future__ import annotations

import os
import sys

import paramiko

from vm_exec import load_inventory  # mesma pasta


def main() -> int:
    if len(sys.argv) != 5:
        print(__doc__)
        return 2
    inv_path, target, remote_path, local_path = sys.argv[1:5]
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
    try:
        parent = os.path.dirname(os.path.abspath(local_path))
        try:
            os.makedirs(parent, exist_ok=True)
        except FileExistsError:
            # Rede SMB: makedirs pode acusar WinError 183 mesmo com exist_ok
            pass
        sftp.get(remote_path, local_path)
        size = os.path.getsize(local_path)
    finally:
        sftp.close()
        client.close()

    print(f"baixado={local_path} bytes={size}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
