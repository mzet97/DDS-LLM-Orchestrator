"""Materializa a raiz de sandbox da campanha REAL.

Copia do repositorio os artefatos citados pelos casos reais
(fixtures/cases_real.jsonl), preservando o caminho relativo, e grava um
manifesto (.sandbox-manifest.json) com o que foi copiado: caminho relativo,
bytes e sha256.

Politica de seguranca (o sandbox e lido por um agente, nao e confiavel):
- .env (e .env.*), chaves privadas, credenciais e diretorios de build
  (target/, .git/) NUNCA sao copiados: o pedido e recusado e fica em
  "skipped" com o motivo;
- caminho absoluto ou com ".." e recusado;
- symlink que resolve para fora da raiz do repo e recusado;
- a sandbox termina contendo EXATAMENTE o que o manifesto declara (arquivo
  antigo de uma execucao anterior e removido com --force, ou o comando
  falha pidiendo --force).

Uso:
    python -m baselines.tools.make_sandbox \
        --cases baselines/fixtures/cases_real.jsonl \
        --out /caminho/da/sandbox
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path, PurePosixPath, PureWindowsPath

MANIFEST_NAME = ".sandbox-manifest.json"

#: Diretorios que nunca entram no sandbox (build, VCS, caches, credenciais).
DENY_DIRS = frozenset({
    "target", ".git", ".hg", ".svn", "node_modules", ".venv", "venv",
    "__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache",
    "secrets", ".ssh", ".gnupg", "dist", "build",
})

#: Nomes de arquivo que nunca entram no sandbox.
DENY_NAMES = frozenset({
    ".env", "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519",
    "authorized_keys", "known_hosts", "credentials", "secrets",
    "shadow", ".netrc", ".pgpass",
})

#: Extensoes de chave/credencial.
DENY_SUFFIXES = (".pem", ".key", ".p12", ".pfx", ".jks", ".keystore",
                 ".ppk", ".asc", ".gpg")


class SandboxError(RuntimeError):
    """Erro operacional do materializador (caminho invalido, sandbox sujo)."""


@dataclass
class SandboxReport:
    """Resultado da materializacao."""

    sandbox_root: Path
    copied: int = 0
    copied_paths: list[str] = field(default_factory=list)
    skipped: list[dict] = field(default_factory=list)

    @property
    def skipped_paths(self) -> list[str]:
        return [item["path"] for item in self.skipped]


def _normalize(raw: str) -> str:
    """Normaliza um caminho de artefato para a forma posix relativa."""
    return str(raw).replace("\\", "/").strip()


def _reject_reason(raw: str) -> str | None:
    """Motivo da recusa do caminho, ou None se o caminho e aceitavel."""
    text = _normalize(raw)
    if not text:
        return "caminho vazio"
    if text.startswith("/"):
        return f"caminho absoluto recusado: {text}"
    if PureWindowsPath(text).drive:
        return f"caminho com drive recusado: {text}"
    parts = PurePosixPath(text).parts
    if ".." in parts:
        return f"caminho com .. recusado: {text}"
    for part in parts:
        if part in DENY_DIRS:
            return f"diretorio proibido no sandbox: {part}/"
        if part in DENY_NAMES:
            return f"arquivo de credencial proibido: {part}"
        if part.startswith(".env"):
            return f"arquivo .env proibido: {part}"
    name = parts[-1].lower() if parts else ""
    if name.endswith(DENY_SUFFIXES):
        return f"extensao de chave/credencial proibida: {name}"
    return None


def _sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def load_artifacts(cases_path: Path) -> list[str]:
    """Union dos artefatos citados pelos casos, na ordem de primeira
    aparição."""
    seen: list[str] = []
    text = Path(cases_path).read_text(encoding="utf-8")
    for line in text.splitlines():
        if not line.strip():
            continue
        case = json.loads(line)
        for rel in case.get("artifacts", []):
            name = _normalize(rel)
            if name not in seen:
                seen.append(name)
    return seen


def build_sandbox(cases_path: Path, repo_root: Path, sandbox_root: Path,
                  force: bool = False) -> SandboxReport:
    """Copia os artefatos citados para sandbox_root e grava o manifesto."""
    cases_path = Path(cases_path).resolve()
    repo_root = Path(repo_root).resolve()
    sandbox_root = Path(sandbox_root).resolve()
    report = SandboxReport(sandbox_root=sandbox_root)

    artifacts = load_artifacts(cases_path)
    copied: list[dict] = []

    for rel in artifacts:
        reason = _reject_reason(rel)
        if reason is not None:
            report.skipped.append({"path": rel, "reason": reason})
            continue
        source = (repo_root / rel).resolve()
        try:
            source.relative_to(repo_root)
        except ValueError:
            report.skipped.append(
                {"path": rel, "reason": "symlink/resolucao fora do repositorio"})
            continue
        if not source.is_file():
            report.skipped.append(
                {"path": rel, "reason": "artefato inexistente no repositorio"})
            continue
        destination = sandbox_root / rel
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, destination)
        copied.append({
            "path": rel,
            "bytes": destination.stat().st_size,
            "sha256": _sha256(destination),
            "source": rel,
        })
        report.copied_paths.append(rel)

    report.copied = len(copied)

    # O sandbox tem que conter EXATAMENTE o manifesto.
    declared = {entry["path"] for entry in copied}
    extras = []
    if sandbox_root.is_dir():
        for path in sandbox_root.rglob("*"):
            if not path.is_file() or path.name == MANIFEST_NAME:
                continue
            rel = path.relative_to(sandbox_root).as_posix()
            if rel not in declared:
                extras.append(path)
    if extras:
        if not force:
            raise SandboxError(
                "a sandbox contem arquivos fora do manifesto "
                f"({len(extras)}); rode com --force para limpa-los: "
                + ", ".join(sorted(p.relative_to(sandbox_root).as_posix()
                                  for p in extras)[:10]))
        for path in extras:
            path.unlink()

    manifest = {
        "created_utc": datetime.now(timezone.utc).isoformat(),
        "cases": str(cases_path),
        "cases_sha256": _sha256(cases_path),
        "repo_root": str(repo_root),
        "sandbox_root": str(sandbox_root),
        "files": copied,
        "skipped": report.skipped,
        "deny": {
            "dirs": sorted(DENY_DIRS),
            "names": sorted(DENY_NAMES),
            "suffixes": list(DENY_SUFFIXES),
        },
    }
    sandbox_root.mkdir(parents=True, exist_ok=True)
    (sandbox_root / MANIFEST_NAME).write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8")
    return report


def default_repo_root() -> Path:
    """Raiz do repositorio Rust (src/rust) a partir da posicao do script."""
    return Path(__file__).resolve().parents[4]


def default_cases_path() -> Path:
    """fixtures/cases_real.jsonl ao lado do pacote."""
    return Path(__file__).resolve().parents[1] / "fixtures" / "cases_real.jsonl"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="baselines.tools.make_sandbox",
        description="Materializa a sandbox da carga real da campanha.",
    )
    parser.add_argument("--cases", default=str(default_cases_path()),
                        help="JSONL dos casos (id, entry, artifacts, needs_db)")
    parser.add_argument("--repo-root", default=str(default_repo_root()),
                        help="raiz do repositorio de onde copiar")
    parser.add_argument("--out", required=True,
                        help="raiz da sandbox a materializar")
    parser.add_argument("--force", action="store_true",
                        help="remove arquivos antigos fora do manifesto")
    args = parser.parse_args(argv)

    try:
        report = build_sandbox(
            cases_path=Path(args.cases),
            repo_root=Path(args.repo_root),
            sandbox_root=Path(args.out),
            force=args.force,
        )
    except SandboxError as exc:
        print(f"erro: {exc}")
        return 2

    print(f"sandbox: {report.sandbox_root}")
    print(f"copiados: {report.copied}")
    for rel in report.copied_paths:
        print(f"  + {rel}")
    for item in report.skipped:
        print(f"  - {item['path']}: {item['reason']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
