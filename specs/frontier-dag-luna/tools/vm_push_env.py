#!/usr/bin/env python3
"""Envia o `.env` local (OPENROUTER_API_KEY) para uma VM, SEM expor a chave.

SFTP put com modo 0600. A senha SSH vem do inventory.ini em TEMPO DE EXECUCAO:
nunca aparece no comando, no log desta sessao nem na saida. O conteudo do
arquivo NUNCA e impresso — apenas o caminho remoto e o tamanho.

Uso:
    python vm_push_env.py <inventory.ini> <host|ip> <env_local> [destino_remoto]

No host remoto, o consumo e por `source` (a chave nao vai para argv):
    set -a; . ~/.env-openrouter; set +a; <comando>
"""
from __future__ import annotations

import os
import sys

import paramiko

from vm_exec import load_inventory  # mesma pasta


def main() -> int:
    if len(sys.argv) not in (4, 5):
        print(__doc__)
        return 2
    inv_path, target, local_path = sys.argv[1:4]
    hosts = load_inventory(inv_path)
    host = hosts.get(target) or next(
        (h for h in hosts.values() if h["address"] == target), None
    )
    if host is None:
        print(f"host {target} nao encontrado", file=sys.stderr)
        return 3
    if not os.path.isfile(local_path):
        print(f"arquivo local ausente: {local_path}", file=sys.stderr)
        return 3
    remote_path = (
        sys.argv[4] if len(sys.argv) == 5 else f"/home/{host['user']}/.env-openrouter"
    )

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
        sftp.put(local_path, remote_path)
        sftp.chmod(remote_path, 0o600)
        size = sftp.stat(remote_path).st_size
    finally:
        sftp.close()
        client.close()

    print(f"enviado={remote_path} bytes={size} modo=0600")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
