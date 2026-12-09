"""Harness experimental (REQ-HARNESS-001) — CLI offline.

Subcomandos:
    plan        monta o plano da campanha e o manifesto
    validate    valida contratos, canônico e invariantes (sem executar)
    dry-run     plano + validação + estimativa (não executa nada)
    run-offline executa os braços Python contra o servidor determinístico local
    estimate    estima custo em cenários otimista/esperado/conservador
    report      consolida um diretório de campanha em JSON + Markdown

NENHUM subcomando executa inferência paga: `--allow-paid-api` nunca é passado e
os perfis `smoke`/`pilot`/`confirmatory` são recusados na execução.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import threading
import time
from http.server import ThreadingHTTPServer
from pathlib import Path

from baselines import canonical as cn

PROFILES = {
    "development": {"budget_micro_usd": 0, "paid": False},
    "smoke": {"budget_micro_usd": 0, "paid": False, "disabled": True},
    "pilot": {"budget_micro_usd": 0, "paid": False, "disabled": True},
    "confirmatory": {"budget_micro_usd": 0, "paid": False, "disabled": True},
}

DEFAULT_SYSTEMS = "langgraph,maf"
DEFAULT_RUNS = 2
DEFAULT_WARMUP = 1


def _canonical(case_id: str, max_output_tokens: int) -> cn.CanonicalWorkflow:
    return cn.from_prompt_files(
        workflow_id=f"wf-seq-{case_id}",
        case_id=case_id,
        steps=cn.SEQ_STEPS,
        model_requested="z-ai/glm-5.3",
        model_resolved="z-ai/glm-5.3",
        max_output_tokens=max_output_tokens,
    )


def cmd_plan(args) -> int:
    workflow = _canonical(args.case, args.max_output_tokens)
    plan = {
        "profile": args.profile,
        "systems": args.systems.split(","),
        "case": args.case,
        "runs": args.runs,
        "warmup": args.warmup,
        "canonical_hash": workflow.hash(),
        "node_hashes": workflow.node_hashes(),
        "max_output_tokens": args.max_output_tokens,
        "paid_calls": False,
        "created_at_unix_ns": time.time_ns(),
    }
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "plan.json").write_text(json.dumps(plan, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"plano: {out / 'plan.json'}")
    print(f"hash canonico: {plan['canonical_hash']}")
    return 0


def cmd_validate(args) -> int:
    problems: list[str] = []
    workflow = _canonical(args.case, args.max_output_tokens)
    problems += [f"canonico: {p}" for p in cn.validate(workflow)]

    arms = {arm: workflow for arm in args.systems.split(",")}
    problems += [f"paridade: {p}" for p in cn.compare_projections(arms)]

    catalog = Path(args.catalog)
    if catalog.exists():
        text = catalog.read_text(encoding="utf-8")
        if "live_requests_enabled = false" not in text:
            problems.append("catalogo: live_requests_enabled deve ser false nesta etapa")
    else:
        problems.append(f"catalogo ausente: {catalog}")

    if args.profile != "development":
        problems.append(f"perfil {args.profile}: execucao nao autorizada nesta etapa")

    for problem in problems:
        print(f"PROBLEMA: {problem}")
    print("validate: OK" if not problems else f"validate: {len(problems)} problema(s)")
    return 0 if not problems else 1


def _estimate(args) -> dict:
    nodes = len(cn.SEQ_STEPS)
    runs = args.runs + args.warmup
    arms = len(args.systems.split(","))
    calls = runs * nodes * arms
    tokens_out = calls * args.max_output_tokens
    # preço desconhecido sem lockfile: o estimador NUNCA inventa preço
    price_out_per_token = None
    price_source = None
    lock = Path(args.lockfile) if args.lockfile else None
    if lock and lock.exists():
        data = json.loads(lock.read_text(encoding="utf-8"))
        entries = data.get("entries", [])
        # prefere o papel do caso (tier.medium); sem ele, o primeiro com preço
        ordered = [e for e in entries if e.get("role") == "tier.medium"] + entries
        for entry in ordered:
            caps = entry.get("capabilities") or {}
            if caps.get("price_output"):
                price_out_per_token = float(caps["price_output"])
                price_source = f"{entry.get('role')}:{entry.get('resolved_id')}"
                break

    def cost(tokens: int) -> float | None:
        if price_out_per_token is None:
            return None
        return tokens * price_out_per_token

    return {
        "workflows": runs * arms,
        "calls": calls,
        "output_tokens": tokens_out,
        "price_output_per_token": price_out_per_token,
        "price_source": price_source,
        "scenarios": {
            "otimista": {"retries": 0, "cost_usd": cost(tokens_out)},
            "esperado": {"retries": 1, "cost_usd": cost(tokens_out * 2)},
            "conservador": {"retries": 3, "cost_usd": cost(tokens_out * 4)},
        },
        "premissas": [
            "chamadas = runs x nos x bracos",
            "tokens de saida = chamadas x max_output_tokens",
            "retry multiplica o custo do cenario",
            "preco ausente => custo desconhecido (None), nunca zero",
        ],
    }


def cmd_estimate(args) -> int:
    data = _estimate(args)
    print(json.dumps(data, indent=2, ensure_ascii=False))
    if args.out:
        out = Path(args.out)
        out.mkdir(parents=True, exist_ok=True)
        (out / "estimate.json").write_text(
            json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
        )
    return 0


def cmd_dry_run(args) -> int:
    rc = cmd_validate(args)
    if rc != 0:
        return rc
    data = _estimate(args)
    print(f"dry-run: {data['calls']} chamadas estimadas; nenhuma execucao realizada")
    return 0


def cmd_run_offline(args) -> int:
    if args.profile != "development":
        print(f"recusado: perfil {args.profile} nao autorizado nesta etapa", file=sys.stderr)
        return 2
    if args.allow_paid_api:
        print("recusado: --allow-paid-api nao e aceito por este harness", file=sys.stderr)
        return 2

    from baselines.backends import deterministic_server as ds

    state = ds.State()
    server = ThreadingHTTPServer(("127.0.0.1", 0), ds.make_handler(state))
    port = server.server_address[1]
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    cmd = [
        sys.executable,
        "-m",
        "baselines.driver",
        "--systems",
        args.systems,
        "--scenario",
        args.scenario,
        "--runs",
        str(args.runs),
        "--warmup",
        str(args.warmup),
        "--case",
        args.case,
        "--provider",
        "llama",
        "--llama-url",
        f"http://127.0.0.1:{port}",
        "--max-tokens",
        str(args.max_output_tokens),
        "--out",
        str(out),
    ]
    print("executando offline contra o servidor deterministico local")
    try:
        result = subprocess.run(cmd, check=False)
        return result.returncode
    finally:
        server.shutdown()
        server.server_close()


def cmd_report(args) -> int:
    directory = Path(args.campaign_dir)
    if not directory.exists():
        print(f"diretorio inexistente: {directory}", file=sys.stderr)
        return 2
    runs: list[dict] = []
    for path in sorted(directory.glob("*.jsonl")):
        for line in path.read_text(encoding="utf-8").splitlines():
            line = line.strip()
            if line:
                runs.append(json.loads(line))
    summary = {
        "campaign_dir": str(directory),
        "runs": len(runs),
        "completed": sum(1 for r in runs if r.get("status") == "completed"),
        "systems": sorted({r.get("system", "?") for r in runs}),
        "paid_calls": False,
    }
    (directory / "report.json").write_text(
        json.dumps(summary, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    md = [
        "# Relatório de campanha (offline)",
        "",
        f"- Diretório: `{directory}`",
        f"- Execuções: {summary['runs']}",
        f"- Concluídas: {summary['completed']}",
        f"- Sistemas: {', '.join(summary['systems'])}",
        "- Chamadas pagas: nenhuma",
        "",
    ]
    (directory / "report.md").write_text("\n".join(md), encoding="utf-8")
    print(json.dumps(summary, indent=2, ensure_ascii=False))
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="baselines.cli")
    sub = parser.add_subparsers(dest="command", required=True)

    def common(p: argparse.ArgumentParser) -> None:
        p.add_argument("--profile", default="development", choices=sorted(PROFILES))
        p.add_argument("--systems", default=DEFAULT_SYSTEMS)
        p.add_argument("--case", default="caso-04")
        p.add_argument("--scenario", default="seq")
        p.add_argument("--runs", type=int, default=DEFAULT_RUNS)
        p.add_argument("--warmup", type=int, default=DEFAULT_WARMUP)
        p.add_argument("--max-output-tokens", type=int, default=512)
        p.add_argument("--catalog", default="config/models.openrouter.toml")
        p.add_argument("--lockfile", default="")
        p.add_argument("--out", default="")

    p_plan = sub.add_parser("plan")
    common(p_plan)
    p_plan.set_defaults(func=cmd_plan)

    p_validate = sub.add_parser("validate")
    common(p_validate)
    p_validate.set_defaults(func=cmd_validate)

    p_dry = sub.add_parser("dry-run")
    common(p_dry)
    p_dry.set_defaults(func=cmd_dry_run)

    p_run = sub.add_parser("run-offline")
    common(p_run)
    p_run.add_argument("--allow-paid-api", action="store_true")
    p_run.set_defaults(func=cmd_run_offline)

    p_est = sub.add_parser("estimate")
    common(p_est)
    p_est.set_defaults(func=cmd_estimate)

    p_rep = sub.add_parser("report")
    p_rep.add_argument("--campaign-id", default="")
    p_rep.add_argument("campaign_dir")
    p_rep.set_defaults(func=cmd_report)

    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main())
