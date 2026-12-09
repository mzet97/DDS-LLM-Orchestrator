#!/usr/bin/env python3
"""Braço DDS da equivalência offline (M6/G19), contra o MESMO mock.

Sobe o provedor mock determinístico, escreve um `workflow-request.v1` e uma
`plan-proposal.v2` com o DAG congelado `seq_chain_v1` (A -> B -> C), sobe um
agente Rust (`--engine cloud`) e o `luna-run --planner mock`, e lê os
artefatos por nó do JOURNAL (sqlite) — sem precisar de reader DDS.

Uso (na VM, com os binários compilados com `--features dds`):
  python specs/frontier-dag-luna/tools/parity_dds_arm.py \
      --agent-bin ~/.cache/tese-rust-target/debug/agent \
      --luna-run-bin ~/.cache/tese-rust-target/debug/luna-run
"""

from __future__ import annotations

import argparse
import json
import sqlite3
import subprocess
import sys
import threading
import time
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]  # src/rust
sys.path.insert(0, str(Path(__file__).resolve().parent))

from mock_openrouter import serve  # noqa: E402

PROMPTS = ROOT / "baselines" / "py" / "baselines" / "prompts"
OUT = ROOT / "specs" / "frontier-dag-luna" / "evidence" / "PARITY_DDS_ARM.json"
DOMAIN = 96
ENTRY = "Texto de entrada fixo para a equivalencia funcional."


def prompt(name: str) -> str:
    return (PROMPTS / name).read_text(encoding="utf-8")


def build_proposal() -> dict:
    return {
        "schema_version": "plan-proposal.v2",
        "status": "ready",
        "summary": "seq_chain_v1 (paridade offline)",
        "questions": [],
        "nodes": [
            {
                "node_id": "a",
                "title": "Analista",
                "instruction": prompt("seq_A_analyst_v1.txt"),
                "action": "llm",
                "capability": "analysis",
                "tool_id": None,
                "depends_on": [],
                "input_refs": [
                    {
                        "name": "entrada",
                        "source": "user",
                        "node_id": None,
                        "output_key": "intent",
                    }
                ],
                "outputs": [{"key": "analysis", "type": "text"}],
                "difficulty_tier": "low",
                "tier_rationale": None,
            },
            {
                "node_id": "b",
                "title": "Revisor",
                "instruction": prompt("seq_B_reviewer_v1.txt"),
                "action": "llm",
                "capability": "general",
                "tool_id": None,
                "depends_on": ["a"],
                "input_refs": [
                    {
                        "name": "analise",
                        "source": "node",
                        "node_id": "a",
                        "output_key": "analysis",
                    }
                ],
                "outputs": [{"key": "review", "type": "text"}],
                "difficulty_tier": "low",
                "tier_rationale": None,
            },
            {
                "node_id": "c",
                "title": "Consolidador",
                "instruction": prompt("seq_C_consolidator_v1.txt"),
                "action": "llm",
                "capability": "general",
                "tool_id": None,
                "depends_on": ["a", "b"],
                "input_refs": [
                    {
                        "name": "analise",
                        "source": "node",
                        "node_id": "a",
                        "output_key": "analysis",
                    },
                    {
                        "name": "revisao",
                        "source": "node",
                        "node_id": "b",
                        "output_key": "review",
                    },
                ],
                "outputs": [{"key": "final", "type": "text"}],
                "difficulty_tier": "low",
                "tier_rationale": None,
            },
        ],
        "final_node_id": "c",
    }


def build_request() -> dict:
    return {
        "schema_version": "workflow-request.v1",
        "request_id": "parity-dds-1",
        "intent": ENTRY,
        "directives": {
            "qos_profile": "balanced",
            "mode": "auto_dag",
            "max_parallelism": 1,
            "deadline_ms": 120000,
            "budget_microusd": 500000,
            "output_format": "markdown",
            "approval": "external",
            "privacy": "remote_allowed",
        },
        "requested_steps": [],
        "attachments": [],
    }


def main() -> None:
    p = argparse.ArgumentParser(prog="parity_dds_arm")
    p.add_argument("--agent-bin", required=True)
    p.add_argument("--luna-run-bin", required=True)
    p.add_argument("--catalog", default=str(ROOT / "config" / "models.openrouter.toml"))
    p.add_argument(
        "--tier",
        default="medium",
        help="tier do catalogo; medium = mesmo modelo dos bracos Python",
    )
    args = p.parse_args()

    import os
    import tomllib

    catalog = tomllib.loads(Path(args.catalog).read_text(encoding="utf-8"))
    model_expected = catalog["tiers"][args.tier]["model"]

    work = Path("/tmp/parity-dds-arm")
    # SEMPRE limpo: um journal antigo faz o runtime recuperar o workflow
    # anterior em vez de executar (e os artefatos lidos seriam os da rodada
    # passada).
    import shutil

    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True, exist_ok=True)
    journal = work / "journal"
    (work / "request.json").write_text(json.dumps(build_request()), encoding="utf-8")
    (work / "proposal.json").write_text(json.dumps(build_proposal()), encoding="utf-8")

    os.environ["MOCK_REQUEST_LOG"] = str(work / "requests.jsonl")
    server = serve(0, 0, 500)
    port = server.server_address[1]
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base_url = f"http://127.0.0.1:{port}"

    agent = subprocess.Popen(
        [
            args.agent_bin,
            "--dds-domain", str(DOMAIN),
            "--agent-id", "parity-agent",
            "--engine", "cloud",
            "--allow-paid-api",
            "--cloud-budget-microusd", "1000000",
            "--openrouter-base-url", base_url,
            "--env-file", "/tmp/parity-dds-arm/nao-existe.env",
            "--catalog-revision", "2",
            "--slots", "1",
        ],
        env={**__import__("os").environ, "OPENROUTER_API_KEY": "offline-mock"},
        stdout=open(work / "agent.out", "w"),
        stderr=open(work / "agent.err", "w"),
    )
    time.sleep(3)

    rows = []
    run_out = ""
    run_err = ""
    journal_summary: dict = {}
    try:
        proc = subprocess.run(
            [
                args.luna_run_bin,
                "--domain", str(DOMAIN),
                "--planner", "mock",
                "--proposal-file", str(work / "proposal.json"),
                "--intent-file", str(work / "request.json"),
                "--calibration-pin", "frontier:dag:qos-tag:v1",
                "--catalog-revision", "2",
                "--catalog", args.catalog,
                "--tier", args.tier,
                "--journal-dir", str(journal),
                "--timeout-s", "90",
                "--expect", "1",
            ],
            env={**__import__("os").environ, "OPENROUTER_API_KEY": "offline-mock"},
            capture_output=True,
            text=True,
            timeout=180,
        )
        run_out = (proc.stdout or "")[-8000:]
        run_err = (proc.stderr or "")[-8000:]
        db = journal / "engine.db"
        journal_summary = {}
        if db.exists():
            con = sqlite3.connect(db)
            rows = con.execute(
                "SELECT node_id, output_name, content FROM artifacts ORDER BY node_id"
            ).fetchall()
            for table in ("decisions", "workflows", "plans", "attempts", "artifacts"):
                try:
                    journal_summary[table] = con.execute(
                        f"SELECT COUNT(*) FROM {table}"
                    ).fetchone()[0]
                except sqlite3.Error as exc:  # tabela ausente
                    journal_summary[table] = f"erro: {exc}"
            try:
                journal_summary["attempts_rows"] = con.execute(
                    "SELECT workflow_id, node_id, attempt, task_id, state FROM attempts"
                ).fetchall()
            except sqlite3.Error:
                pass
            con.close()
    finally:
        agent.terminate()
        try:
            agent.wait(timeout=10)
        except subprocess.TimeoutExpired:
            agent.kill()
        server.shutdown()

    requests: list = []
    req_log = work / "requests.jsonl"
    if req_log.exists():
        for line in req_log.read_text(encoding="utf-8").splitlines():
            if line.strip():
                requests.append(json.loads(line))

    report = {
        "generated_at_utc": datetime.now(timezone.utc).isoformat(),
        "purpose": "braco DDS da equivalencia offline contra o mesmo mock",
        "provider": "mock_openrouter (loopback, sem rede, sem gasto)",
        "workload": "seq_chain_v1",
        "domain": DOMAIN,
        "tier": args.tier,
        "model_expected": model_expected,
        "requests": requests,
        "artifacts": [
            {"node_id": n, "output_name": o, "content": c} for (n, o, c) in rows
        ],
        "journal_summary": journal_summary,
        "luna_run_stdout_tail": run_out,
        "luna_run_stderr_tail": run_err,
        "agent_stdout_tail": (work / "agent.out").read_text(errors="replace")[-8000:],
        "agent_stderr_tail": (work / "agent.err").read_text(errors="replace")[-8000:],
        "note": (
            "o braco DDS monta o prompt como template + secoes de artefato "
            "resolvidos (input_refs), enquanto os baselines usam build_messages "
            "(prompt + entrada + saidas anteriores rotuladas) — a montagem NAO e "
            "byte-identica, logo as respostas deterministicas do mock diferem. "
            "Registrado como diferenca estrutural (M6: nao alegar comparacao "
            "identica); a equivalencia byte a byte vale para LangGraph x MAF."
        ),
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"artifacts": len(rows)}, ensure_ascii=False))
    print(f"escrito: {OUT}")


if __name__ == "__main__":
    main()
