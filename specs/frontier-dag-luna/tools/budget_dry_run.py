#!/usr/bin/env python3
"""Dry-run de orçamento da campanha cloud (M7).

Calcula **limites máximos** de chamadas, tokens e gasto enforced pelo sistema
ANTES de coletar. Não faz nenhuma chamada de rede e não gasta nada.

Regras:
- o teto de gasto é `chamadas x reserva_por_chamada` — é exatamente o que o
  `Budget` (Rust) e o provider Python cobram quando o custo real é
  desconhecido; o custo REAL só é conhecido depois da campanha (`usage.cost`);
- preços por modelo NÃO estão no catálogo (deliberadamente), então o dry-run
  não estima custo por token — ele reporta o teto enforced e marca o custo
  como desconhecido;
- se o teto ultrapassar o orçamento autorizado, o dry-run RECUSA.

Uso:
  python src/rust/specs/frontier-dag-luna/tools/budget_dry_run.py \
      [--mode B] [--arms dds,maf,langgraph] [--conditions low,medium,advanced,ultra] \
      [--runs 30] [--warmup 10] [--calls-per-workflow 3] \
      [--planner-calls 0] [--reserve-microusd 50000] \
      [--authorized-microusd 0] [--out CAMINHO.json]
"""

from __future__ import annotations

import argparse
import json
import tomllib
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]  # src/rust
CATALOG = ROOT / "config" / "models.openrouter.toml"
DEFAULT_OUT = ROOT / "specs" / "frontier-dag-luna" / "evidence" / "BUDGET_DRY_RUN_EXAMPLE.json"


def main() -> None:
    p = argparse.ArgumentParser(prog="budget_dry_run")
    p.add_argument("--mode", choices=("A", "B", "C"), default="B")
    p.add_argument("--arms", default="dds,maf,langgraph")
    p.add_argument("--conditions", default="low,medium,advanced,ultra")
    p.add_argument("--runs", type=int, default=30)
    p.add_argument("--warmup", type=int, default=10)
    p.add_argument("--calls-per-workflow", type=int, default=3)
    p.add_argument("--planner-calls", type=int, default=0,
                   help="chamadas ao planner por workflow (modo C = 1)")
    p.add_argument("--reserve-microusd", type=int, default=50_000)
    p.add_argument("--authorized-microusd", type=int, default=0,
                   help="0 = nenhum gasto autorizado: o dry-run apenas reporta")
    p.add_argument("--out", default=str(DEFAULT_OUT))
    args = p.parse_args()

    catalog = tomllib.loads(CATALOG.read_text(encoding="utf-8"))
    limits = catalog["limits"]
    arms = [a.strip() for a in args.arms.split(",") if a.strip()]
    conditions = [c.strip() for c in args.conditions.split(",") if c.strip()]

    # Modo A (infra-only) não usa inferência: zero chamadas pagas.
    paid = args.mode in ("B", "C")
    workflows_per_condition = args.runs + args.warmup
    calls_per_workflow = (args.calls_per_workflow + args.planner_calls) if paid else 0

    per_condition = {}
    total_calls = 0
    for cond in conditions:
        calls = len(arms) * workflows_per_condition * calls_per_workflow
        tokens_ceiling = calls * (limits["max_input_tokens"] + limits["max_output_tokens"])
        per_condition[cond] = {
            "workflows": len(arms) * workflows_per_condition,
            "calls": calls,
            "tokens_ceiling": tokens_ceiling,
            "budget_ceiling_microusd": calls * args.reserve_microusd,
            "model_requested": catalog["tiers"][cond]["model"] if cond in catalog["tiers"] else None,
        }
        total_calls += calls

    total_ceiling = total_calls * args.reserve_microusd
    report = {
        "generated_at_utc": datetime.now(timezone.utc).isoformat(),
        "mode": args.mode,
        "paid_inference": paid,
        "arms": arms,
        "conditions": conditions,
        "runs_per_condition": args.runs,
        "warmup_per_condition": args.warmup,
        "calls_per_workflow": calls_per_workflow,
        "reserve_microusd_per_call": args.reserve_microusd,
        "catalog": {
            "path": "src/rust/config/models.openrouter.toml",
            "limits": limits,
        },
        "per_condition": per_condition,
        "total_calls": total_calls,
        "total_budget_ceiling_microusd": total_ceiling,
        "real_cost": "DESCONHECIDO antes da campanha (usage.cost por chamada; "
                     "precos por modelo nao estao no catalogo)",
        "authorized_microusd": args.authorized_microusd,
    }

    if args.authorized_microusd > 0 and total_ceiling > args.authorized_microusd:
        report["verdict"] = "RECUSADO"
        report["reason"] = (
            f"teto {total_ceiling} > autorizado {args.authorized_microusd}"
        )
    elif not paid:
        report["verdict"] = "OK"
        report["reason"] = "modo A: nenhuma chamada de inferencia paga"
    else:
        report["verdict"] = "OK"
        report["reason"] = "teto dentro do autorizado (ou nenhum teto autorizado)"

    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({k: report[k] for k in
                      ("mode", "total_calls", "total_budget_ceiling_microusd",
                       "verdict", "reason")}, ensure_ascii=False))
    print(f"escrito: {out}")


if __name__ == "__main__":
    main()
