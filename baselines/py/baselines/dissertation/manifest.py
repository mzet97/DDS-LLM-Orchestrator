"""Manifesto imutável por run, schema JSONL unificado, recursos CPU/RAM e guarda de orçamento.

Regra metodológica (dissertação §§4.12, 5.4, 6.1):
- Toda execução experimental produz um `manifest.json` + `<exp>.jsonl` com
  metadados verificáveis (SHA git, SHA-256 dos binários, verificação de build
  estático `NEEDED_ddsc=0`, seed, parâmetros, host, domínio DDS).
- Nenhuma chamada paga ao OpenRouter ocorre sem `--allow-paid-api`, teto
  explícito no ledger SQLite (default rígido US$ 20 = 20_000_000 micro-USD) e
  confirmação explícita do bloco.
"""

from __future__ import annotations

import hashlib
import json
import os
import platform
import shutil
import socket
import subprocess
import time
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

DEFAULT_BUDGET_CAP_MICROUSD = 20_000_000  # US$ 20,00 (aprovado pelo autor)


def sha256_file(path: Path | str) -> str | None:
    p = Path(path)
    if not p.is_file():
        return None
    h = hashlib.sha256()
    with p.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 16), b""):
            h.update(chunk)
    return h.hexdigest()


def check_static_ddsc(binary: Path | str) -> dict[str, Any]:
    """Verifica `NEEDED_ddsc=0` em binários ELF Linux via `ldd`."""
    p = Path(binary)
    if not p.is_file():
        return {"path": str(p), "exists": False, "needed_ddsc": None}
    ldd = shutil.which("ldd")
    if not ldd:
        return {"path": str(p), "exists": True, "needed_ddsc": None, "note": "ldd indisponivel"}
    proc = subprocess.run([ldd, str(p)], capture_output=True, text=True, check=False)
    lines = proc.stdout.splitlines()
    ddsc_refs = [ln.strip() for ln in lines if "libddsc" in ln]
    return {
        "path": str(p),
        "exists": True,
        "sha256": sha256_file(p),
        "needed_ddsc": len(ddsc_refs),
        "ddsc_refs": ddsc_refs,
    }


def git_head_info(repo_dir: Path | str) -> dict[str, Any]:
    p = Path(repo_dir)
    def _run(args: list[str]) -> str:
        res = subprocess.run(["git", *args], cwd=p, capture_output=True, text=True, check=False)
        return res.stdout.strip() if res.returncode == 0 else "unknown"

    dirty = _run(["status", "--porcelain"])
    return {
        "sha": _run(["rev-parse", "HEAD"]),
        "branch": _run(["rev-parse", "--abbrev-ref", "HEAD"]),
        "dirty": bool(dirty),
    }


def sample_proc_resources(pid: int) -> dict[str, Any]:
    """Lê CPU ticks (utime+stime) e memória (VmRSS/VmHWM em kB) em `/proc/<pid>`."""
    out: dict[str, Any] = {"pid": pid, "vm_rss_kb": None, "vm_hwm_kb": None, "cpu_ticks": None}
    status_p = Path(f"/proc/{pid}/status")
    if status_p.is_file():
        try:
            for line in status_p.read_text(encoding="utf-8", errors="replace").splitlines():
                if line.startswith("VmRSS:"):
                    out["vm_rss_kb"] = int(line.split()[1])
                elif line.startswith("VmHWM:"):
                    out["vm_hwm_kb"] = int(line.split()[1])
        except OSError:
            pass
    stat_p = Path(f"/proc/{pid}/stat")
    if stat_p.is_file():
        try:
            raw = stat_p.read_text(encoding="utf-8", errors="replace")
            rparen = raw.rfind(")")
            fields = raw[rparen + 2 :].split()
            # utime = fields[11], stime = fields[12]
            utime, stime = int(fields[11]), int(fields[12])
            clk = os.sysconf("SC_CLK_TCK") if hasattr(os, "sysconf") else 100
            out["cpu_ticks"] = utime + stime
            out["cpu_s"] = (utime + stime) / float(clk)
        except (OSError, IndexError, ValueError):
            pass
    return out


def sanitize_host_label(raw_host: str) -> str:
    """Remove IPs crus de artefatos públicos (mantém apenas o último octeto ou hostname)."""
    if raw_host.count(".") == 3 and all(p.isdigit() for p in raw_host.split(".")):
        return f"<LAN>.{raw_host.split('.')[-1]}"
    return raw_host


@dataclass
class PaidApiGate:
    """Barreira fail-closed contra gasto não autorizado em OpenRouter."""
    allow_paid_api: bool = False
    budget_cap_microusd: int = DEFAULT_BUDGET_CAP_MICROUSD
    ledger_path: Path | None = None
    block_approved_flag: bool = False

    def assert_authorized(self, experiment_id: str) -> None:
        if not self.allow_paid_api:
            raise PermissionError(
                f"{experiment_id}: bloqueado (experimento pago exige --allow-paid-api)"
            )
        if not self.block_approved_flag:
            raise PermissionError(
                f"{experiment_id}: bloqueado (exige aprovação explícita --approve-paid-block {experiment_id})"
            )
        if self.budget_cap_microusd <= 0 or self.budget_cap_microusd > DEFAULT_BUDGET_CAP_MICROUSD:
            raise PermissionError(
                f"{experiment_id}: teto inválido ({self.budget_cap_microusd} micro-USD; teto máximo {DEFAULT_BUDGET_CAP_MICROUSD})"
            )
        if self.ledger_path is None:
            raise PermissionError(
                f"{experiment_id}: bloqueado (experimento pago exige --ledger <sqlite>)"
            )


@dataclass
class RunManifest:
    experiment_id: str
    block_id: str
    mode: str  # dry-run | pilot | full
    dds_domain: int
    seed_base: int
    runs_planned: int
    paid_api: bool = False
    params: dict[str, Any] = field(default_factory=dict)
    binaries: list[dict[str, Any]] = field(default_factory=list)
    repo_dir: Path | None = None

    def to_dict(self) -> dict[str, Any]:
        return {
            "schema_version": "dissertation-manifest.v1",
            "created_utc": datetime.now(timezone.utc).isoformat(),
            "experiment_id": self.experiment_id,
            "block_id": self.block_id,
            "mode": self.mode,
            "host": sanitize_host_label(socket.gethostname()),
            "platform": platform.platform(),
            "python": platform.python_version(),
            "dds_domain": self.dds_domain,
            "seed_base": self.seed_base,
            "runs_planned": self.runs_planned,
            "paid_api": self.paid_api,
            "git": git_head_info(self.repo_dir) if self.repo_dir else {},
            "binaries": self.binaries,
            "params": self.params,
        }

    def save(self, out_dir: Path) -> Path:
        out_dir.mkdir(parents=True, exist_ok=True)
        path = out_dir / "manifest.json"
        path.write_text(
            json.dumps(self.to_dict(), indent=2, ensure_ascii=False) + "\n",
            encoding="utf-8",
        )
        return path


class JsonlRunWriter:
    """Gravador atômico linha-a-linha no schema unificado da dissertação."""

    def __init__(self, path: Path) -> None:
        path.parent.mkdir(parents=True, exist_ok=True)
        self.path = path
        self._fh = path.open("a", encoding="utf-8")

    def write(self, record: dict[str, Any]) -> None:
        rec = dict(record)
        rec.setdefault("schema_version", "dissertation-run.v1")
        rec.setdefault("recorded_utc", datetime.now(timezone.utc).isoformat())
        rec.setdefault("recorded_monotonic_ns", time.monotonic_ns())
        self._fh.write(json.dumps(rec, ensure_ascii=False) + "\n")
        self._fh.flush()

    def close(self) -> None:
        self._fh.close()

    def __enter__(self) -> "JsonlRunWriter":
        return self

    def __exit__(self, *exc: Any) -> None:
        self.close()
