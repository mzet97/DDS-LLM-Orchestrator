"""Orquestrador SSH multi-VM para o cluster Linux da dissertação (.61–.64).

Segurança:
- NUNCA grava credenciais nem IPs crus em disco ou relatórios.
- Lê host/usuário/senha de variáveis de ambiente transitórias (`TESE_VM_PREFIX`,
  `TESE_VM_USER`, `TESE_VM_PASS`) quando acionado do host Windows, ou roda
  comandos locais diretamente quando executado dentro de uma VM Linux.
- Garante limpeza de processos órfãos DDS antes e depois de cada run.
"""

from __future__ import annotations

import os
import subprocess
import time
from dataclasses import dataclass
from typing import Any


@dataclass(frozen=True)
class VmNode:
    label: str  # "vm61" | "vm62" | "vm63" | "vm64"
    octet: str
    user: str = "agent"

    def address(self) -> str:
        prefix = os.environ.get("TESE_VM_PREFIX", "")
        if not prefix:
            raise RuntimeError("Defina TESE_VM_PREFIX (ex.: prefixo da LAN) no ambiente")
        return f"{prefix}.{self.octet}"


NODES = {
    "vm61": VmNode("vm61", "61"),
    "vm62": VmNode("vm62", "62"),
    "vm63": VmNode("vm63", "63"),
    "vm64": VmNode("vm64", "64"),
}


def ssh_exec(
    node_label: str,
    command: str,
    timeout_s: int = 300,
    password: str | None = None,
) -> tuple[int, str, str]:
    """Executa um comando em uma VM Linux do cluster via paramiko."""
    import paramiko

    node = NODES[node_label]
    pw = password or os.environ.get("TESE_VM_PASS", "")
    if not pw:
        raise RuntimeError("Defina TESE_VM_PASS no ambiente transitório")
    client = paramiko.SSHClient()
    client.set_missing_host_key_policy(paramiko.AutoAddPolicy())
    client.connect(node.address(), username=node.user, password=pw, timeout=10)
    try:
        _, stdout, stderr = client.exec_command(command, timeout=timeout_s)
        rc = stdout.channel.recv_exit_status()
        out = stdout.read().decode("utf-8", errors="replace")
        err = stderr.read().decode("utf-8", errors="replace")
        return rc, out, err
    finally:
        client.close()


def cleanup_dds_processes(node_label: str, password: str | None = None) -> None:
    """Encerra processos órfãos de campanha na VM alvo antes/depois de um run."""
    pattern = r"dds-bench|det-responder|llm-gateway|mcp-gateway|policy-engine|policy-pub|wf-run|luna-run|security_echo|target/.*/agent\b|target/.*/orchestrator\b"
    cmd = f"pkill -9 -f '{pattern}' 2>/dev/null || true; sleep 0.2"
    ssh_exec(node_label, cmd, timeout_s=30, password=password)


def run_local(cmd: list[str], cwd: str | None = None, env: dict[str, str] | None = None, timeout_s: int = 300) -> dict[str, Any]:
    merged_env = os.environ.copy()
    if env:
        merged_env.update(env)
    t0 = time.monotonic()
    proc = subprocess.run(
        cmd,
        cwd=cwd,
        env=merged_env,
        capture_output=True,
        text=True,
        timeout=timeout_s,
        check=False,
    )
    return {
        "returncode": proc.returncode,
        "stdout": proc.stdout,
        "stderr": proc.stderr,
        "elapsed_s": time.monotonic() - t0,
    }
