#!/usr/bin/env python3
"""Executa um comando numa VM do inventario Ansible sem expor segredos.

A senha vem do inventory.ini em TEMPO DE EXECUCAO: nunca aparece no comando,
no log desta sessao nem na saida (o valor e redigido do stdout/stderr).

Uso:
    python vm_exec.py <inventory.ini> <host|ip> "<comando remoto>"

Convencao do projeto: o inventario usa StrictHostKeyChecking=no, entao a
politica de host key desconhecida e AutoAddPolicy (paridade com o Ansible).
"""
from __future__ import annotations

import sys

import paramiko


def load_inventory(path: str) -> dict[str, dict[str, str]]:
    hosts: dict[str, dict[str, str]] = {}
    group: str | None = None
    with open(path, encoding="utf-8") as fh:
        for raw in fh:
            line = raw.strip()
            if not line or line.startswith(("#", ";")):
                continue
            if line.startswith("[") and line.endswith("]"):
                group = line[1:-1].strip()
                continue
            if not group or group.endswith(":vars") or group.endswith(":children"):
                continue
            parts = line.split()
            name = parts[0]
            variables = dict(p.split("=", 1) for p in parts[1:] if "=" in p)
            hosts[name] = {
                "address": variables.get("ansible_host", name),
                "user": variables.get("ansible_user", ""),
                "password": variables.get("ansible_ssh_pass", ""),
                "group": group,
            }
    return hosts


def main() -> int:
    if len(sys.argv) not in (4, 5):
        print(__doc__)
        return 2
    inv_path, target, command = sys.argv[1], sys.argv[2], sys.argv[3]
    cmd_timeout = int(sys.argv[4]) if len(sys.argv) == 5 else 900
    hosts = load_inventory(inv_path)
    host = hosts.get(target) or next(
        (h for h in hosts.values() if h["address"] == target), None
    )
    if host is None:
        print(f"host {target} nao encontrado no inventario", file=sys.stderr)
        return 3
    if not host["user"] or not host["password"]:
        print(f"host {target} sem usuario/senha no inventario", file=sys.stderr)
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
    # Comando iniciado por 'sudo' roda com a senha do inventario via stdin
    # (sudo -S), sem expo-la no comando nem no log desta sessao.
    sudo = command.lstrip().startswith("sudo ")
    if sudo:
        command = "sudo -S -p '' " + command.lstrip()[len("sudo ") :]
    try:
        stdin, stdout, stderr = client.exec_command(command, timeout=cmd_timeout)
        if sudo:
            stdin.write(host["password"] + "\n")
            stdin.flush()
        out = stdout.read().decode(errors="replace")
        err = stderr.read().decode(errors="replace")
        code = stdout.channel.recv_exit_status()
    finally:
        client.close()

    secret = host["password"]
    if secret:
        out = out.replace(secret, "******")
        err = err.replace(secret, "******")
    sys.stdout.write(out)
    sys.stderr.write(err)
    return code


if __name__ == "__main__":
    raise SystemExit(main())
