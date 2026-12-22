#!/usr/bin/env python3
"""Equivalência funcional OFFLINE dos baselines (M6/G19), sem chave e sem gasto.

Sobe o provedor MOCK determinístico em loopback e executa o MESMO workflow
congelado (`seq_chain_v1`) nos dois braços Python — LangGraph e MAF — pelo
adaptador OpenRouter. Compara o conteúdo de cada etapa byte a byte.

O braço DDS deve ser executado à parte, contra o MESMO mock:
    luna-run --planner mock ...            # sem chamada ao planejador
    agent --engine cloud --allow-paid-api --openrouter-base-url http://127.0.0.1:PORT

Requer o venv de campanha (langgraph, agent-framework, httpx):
    src/rust/baselines/py/requirements-frozen.txt

Uso:
  python src/rust/specs/frontier-dag-luna/tools/parity_offline.py [--tier medium]
"""

from __future__ import annotations

import argparse
import asyncio
import json
import os
import sys
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]  # src/rust
BASELINES_PY = ROOT / "baselines" / "py"
sys.path.insert(0, str(BASELINES_PY))
sys.path.insert(0, str(Path(__file__).resolve().parent))

from mock_openrouter import serve  # noqa: E402

OUT = ROOT / "specs" / "frontier-dag-luna" / "evidence" / "PARITY_OFFLINE.json"
PROMPTS_DIR = BASELINES_PY / "baselines" / "prompts"
ENTRY = "Texto de entrada fixo para a equivalencia funcional."


async def run_arm(system: str, base_url: str, model: str, log_path: Path) -> dict:
    from baselines.contracts import WorkflowInput
    from baselines.ports import OpenRouterPort
    from baselines.providers.openrouter import OpenRouterClient

    if system == "langgraph":
        from baselines.systems.langgraph.seq import run_seq_langgraph as run
    else:
        from baselines.systems.maf.seq import run_seq_maf as run

    client = OpenRouterClient(
        model,
        base_url=base_url,
        # chave placeholder: o provedor é um mock em loopback e o cliente
        # permanece fail-closed (sem chave real, sem gasto).
        api_key="offline-mock",
        allow_paid=True,
        budget_microusd=1_000_000,
        temperature=0.0,
        max_tokens=64,
    )
    port = OpenRouterPort(client)
    wf = WorkflowInput(
        case_id="parity-offline",
        workflow_id=f"{system}-seq-parity",
        workload_id="seq_chain_v1",
    )
    result = await run(wf, port, str(PROMPTS_DIR), ENTRY)
    requests = []
    if log_path.exists():
        for line in log_path.read_text(encoding="utf-8").splitlines():
            if line.strip():
                requests.append(json.loads(line))
        log_path.write_text("", encoding="utf-8")
    return {
        "status": result.status,
        "steps": {s.step_id: s.content for s in result.stages},
        "requests": requests,
    }


async def main_async(model: str) -> int:
    server = serve(0, 0, 500)
    port = server.server_address[1]
    import threading

    threading.Thread(target=server.serve_forever, daemon=True).start()
    base_url = f"http://127.0.0.1:{port}"

    log_path = OUT.parent / "PARITY_OFFLINE_REQUESTS.jsonl"
    log_path.write_text("", encoding="utf-8")
    os.environ["MOCK_REQUEST_LOG"] = str(log_path)

    lang = await run_arm("langgraph", base_url, model, log_path)
    maf = await run_arm("maf", base_url, model, log_path)
    log_path.unlink(missing_ok=True)

    steps = sorted(set(lang["steps"]) | set(maf["steps"]))
    comparison = {
        s: {
            "langgraph": lang["steps"].get(s),
            "maf": maf["steps"].get(s),
            "identical": lang["steps"].get(s) == maf["steps"].get(s),
        }
        for s in steps
    }
    identical = all(c["identical"] for c in comparison.values())

    report = {
        "generated_at_utc": datetime.now(timezone.utc).isoformat(),
        "purpose": "equivalencia funcional sobre respostas fixas (mock deterministico)",
        "provider": "mock_openrouter (loopback, sem rede, sem gasto)",
        "model": model,
        "workload": "seq_chain_v1",
        "arms": ["langgraph", "maf"],
        "comparison": comparison,
        "identical": identical,
        "requests": {"langgraph": lang["requests"], "maf": maf["requests"]},
        "dds_arm": (
            "executar a parte contra o mesmo mock: luna-run --planner mock + "
            "agent --engine cloud --openrouter-base-url"
        ),
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"identical": identical, "steps": steps}, ensure_ascii=False))
    print(f"escrito: {OUT}")
    server.shutdown()
    return 0 if identical else 1


def tier_model(tier: str) -> str:
    """Modelo do catálogo para o tier (mesma resolução do caminho ativo)."""
    import tomllib

    catalog = tomllib.loads(
        (ROOT / "config" / "models.openrouter.toml").read_text(encoding="utf-8")
    )
    entry = catalog["tiers"].get(tier)
    if not entry:
        raise SystemExit(f"tier {tier} ausente no catálogo")
    return entry["model"]


def main() -> None:
    p = argparse.ArgumentParser(prog="parity_offline")
    p.add_argument("--tier", default="medium")
    args = p.parse_args()
    sys.exit(asyncio.run(main_async(tier_model(args.tier))))


if __name__ == "__main__":
    main()
