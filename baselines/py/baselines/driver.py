"""Driver da campanha (T-907-10 / REQ-907-010): 1+ sistemas × cenário × n runs.

Ordem intercalada round-robin entre sistemas (drift térmico igual); warmup
descartado na análise mas gravado; seed por run (reprodutibilidade); JSONL por
sistema + manifest.json. Uso:

  python -m baselines.driver --systems langgraph,maf,dds --scenario seq \
      --runs 30 --warmup 10 --llama-url http://127.0.0.1:8083 --model gemma-4-12b \
      --out ~/.cache/tese-results-907/exp1-seq/ \
      [--dds-bin PATH --dds-domain 79] [--concurrency 4] [--case caso-04]
"""

from __future__ import annotations

import argparse
import asyncio
import json
import platform
import time
from datetime import datetime, timezone
from pathlib import Path

from baselines.contracts import WorkflowInput
from baselines.ports import (CallCounterPort, FaultyPort, OpenRouterPort,
                             TimingPort, ToolLoopPort)
from baselines.providers.llama import LlamaClient
from baselines.providers.openrouter import DEFAULT_BASE_URL, OpenRouterClient
from baselines.scenarios.concurrency import (run_concurrency_langgraph,
                                             run_concurrency_maf)
from baselines.scenarios.recovery import run_recovery_langgraph, run_recovery_maf
from baselines.scenarios.stream import stream_langgraph, stream_maf
from baselines.systems.dds_rust import (DdsSubmitOne, run_concurrency_dds,
                                        run_forkjoin_dds, run_seq_dds)
from baselines.systems.dds_active import (ActiveConfig, DdsActiveClient,
                                          run_concurrency_dds_active,
                                          run_forkjoin_dds_active,
                                          run_seq_dds_active)
from baselines.systems.langgraph.forkjoin import run_forkjoin_langgraph
from baselines.systems.langgraph.seq import run_seq_langgraph
from baselines.systems.maf.forkjoin import run_forkjoin_maf
from baselines.systems.maf.seq import run_seq_maf

PROMPTS_DIR = str(Path(__file__).resolve().parents[1] / "baselines" / "prompts")
FIXTURES = Path(__file__).resolve().parents[1] / "baselines" / "fixtures" / "cases.jsonl"

SCENARIOS = ("seq", "forkjoin", "serial", "concurrency", "stream", "recovery")


def load_entry(case_id: str, fixtures: Path | None = None) -> str:
    """Enunciado do caso. Aceita os dois esquemas de JSONL:

    - legado: {"case_id", "entry_text"} (fixtures/cases.jsonl)
    - carga real: {"id", "entry"} (fixtures/cases_real.jsonl)
    """
    path = fixtures or FIXTURES
    for line in path.read_text().splitlines():
        if line.strip():
            c = json.loads(line)
            cid = c.get("case_id") or c.get("id")
            if cid == case_id:
                return c.get("entry_text") or c["entry"]
    raise SystemExit(f"case {case_id} não está em {path}")


CATALOG_DEFAULT = (Path(__file__).resolve().parents[3] / "config"
                   / "models.openrouter.toml")


def load_catalog(path: Path) -> dict:
    """Catálogo canônico de modelos (mesmo arquivo do caminho ativo Rust)."""
    import tomllib

    return tomllib.loads(path.read_text(encoding="utf-8"))


def resolve_model(args) -> str:
    """Modelo pedido: por tier do catálogo, ou --model validado contra a
    allowlist (nenhum modelo fora do catálogo entra nos baselines)."""
    if args.provider != "openrouter":
        return args.model
    catalog = load_catalog(Path(args.catalog))
    tiers = catalog.get("tiers", {})
    if args.tier:
        entry = tiers.get(args.tier)
        if not entry:
            raise SystemExit(f"tier {args.tier} ausente no catálogo {args.catalog}")
        return entry["model"]
    allowed = {e["model"] for e in tiers.values()}
    if args.model not in allowed:
        raise SystemExit(
            f"modelo {args.model} fora da allowlist do catálogo: {sorted(allowed)}"
        )
    return args.model


_LEDGER = None
_MCP_CLIENT = None


def _get_ledger(args):
    """Ledger da campanha (teto global fail-closed); None = sem ledger."""
    global _LEDGER
    path = getattr(args, "ledger", None)
    if not path:
        return None
    if _LEDGER is None:
        from baselines.ledger import Ledger
        _LEDGER = Ledger(path)
    return _LEDGER


def _get_mcp_client(args):
    """Cliente MCP dos braços Python (um servidor por processo de driver)."""
    global _MCP_CLIENT
    server_py = getattr(args, "mcp_server_python", None)
    root = getattr(args, "mcp_root", None)
    if not server_py or not root:
        return None
    if _MCP_CLIENT is None:
        from baselines.mcp.client import McpToolClient
        cwd = str(Path(__file__).resolve().parents[1])  # baselines/py
        _MCP_CLIENT = McpToolClient(
            [server_py, "-m", "baselines.mcp.server", "--root", root],
            cwd=cwd,
        )
    return _MCP_CLIENT


async def _close_mcp_client() -> None:
    """Fecha o cliente MCP sem derrubar o driver.

    O `stdio_client` do SDK usa um cancel scope do anyio: fecha-lo em task
    diferente da que abriu estoura `RuntimeError`. Como os nos do LangGraph
    rodam em tasks proprias, o fechamento e best-effort — o processo do
    servidor MCP termina junto com o driver.
    """
    global _MCP_CLIENT
    client, _MCP_CLIENT = _MCP_CLIENT, None
    if client is None:
        return
    try:
        await client.aclose()
    except Exception as exc:  # noqa: BLE001 - fechamento nao pode falhar a campanha
        print(f"[driver] aviso: fechar o cliente MCP falhou ({exc}); "
              f"o servidor termina com o processo", flush=True)


def _make_llm_port(args, seed: int, system: str = "python"):
    """Porta de inferência dos baselines (llama local ou OpenRouter)."""
    if args.provider == "openrouter":
        client = OpenRouterClient(
            resolve_model(args),
            base_url=args.openrouter_base_url,
            timeout_s=args.timeout_s,
            temperature=args.temperature,
            # Paridade: o CloudEngine Rust NAO envia `seed`; so envia se o
            # operador pedir explicitamente (diferenca registrada).
            seed=seed if args.send_seed else None,
            max_tokens=args.max_tokens,
            max_retries=args.max_retries,
            budget_microusd=args.budget_microusd,
            allow_paid=args.allow_paid_api,
            # Teto global da campanha: a reserva no ledger é autoritativa.
            ledger=_get_ledger(args),
            campaign_id=getattr(args, "campaign_id", "default"),
            ledger_profile=getattr(args, "ledger_profile", "development"),
            framework=f"python-{system}",
        )
        port = OpenRouterPort(client)
        mcp = _get_mcp_client(args)
        if mcp is not None:
            # Tool calling real: o laço de turnos acontece DENTRO da porta.
            port = ToolLoopPort(port, mcp,
                                max_turns=getattr(args, "tool_max_turns", 6))
        return port
    client = LlamaClient(args.llama_url, args.model, temperature=args.temperature,
                         seed=seed, max_tokens=args.max_tokens,
                         timeout_s=args.timeout_s)
    return _Llama(client)


def make_port(system: str, args, seed: int):
    """Porta por sistema; seed por run (LLM) / parâmetros (DDS)."""
    if system in ("langgraph", "maf"):
        return TimingPort(_make_llm_port(args, seed, system))
    if system == "dds":
        if getattr(args, "dds_mode", "legacy") == "active":
            # Caminho ativo: o ENGINE encadeia o DAG (plano + tasks +
            # artefatos); o agente e externo (agent --engine cloud no dominio).
            return DdsActiveClient(ActiveConfig(
                luna_run_bin=args.luna_run_bin,
                domain=args.dds_domain,
                journal_root=str(Path(args.out) / "dds-journals"),
                catalog=str(args.catalog),
                tier=args.tier or "medium",
                planner=args.dds_planner,
                timeout_s=int(args.dds_timeout_s),
                max_parallelism=args.dds_max_parallelism,
                qos_profile=args.dds_qos_profile,
                extra_env={kv.split("=", 1)[0]: kv.split("=", 1)[1]
                           for kv in args.dds_env if "=" in kv},
                agent_telemetry=args.dds_agent_telemetry or None,
                max_tokens=args.max_tokens,
                ledger=getattr(args, "ledger", None),
                campaign_id=getattr(args, "campaign_id", None),
                ledger_profile=getattr(args, "ledger_profile", None),
                budget_microusd=args.budget_microusd,
                tools_file=getattr(args, "dds_tools_file", None),
                agents_file=getattr(args, "dds_agents_file", None),
            ))
        return TimingPort(DdsSubmitOne(args.dds_bin, args.dds_domain, args.model,
                                       max_tokens=args.max_tokens,
                                       temperature=args.temperature,
                                       timeout_ms=int(args.dds_timeout_s * 1000)))
    raise SystemExit(f"sistema desconhecido: {system}")


class _Llama:
    """Adapter mínimo LlamaClient → porta (stage/expects ignorados)."""

    def __init__(self, client: LlamaClient):
        self._c = client

    async def acomplete(self, messages, stage, expects=()):
        return await self._c.acomplete(messages)


def _rep_field(rep, name: str):
    """Campo de um relatório de cenário.

    O braço DDS devolve `dict`; os braços Python devolvem o dataclass
    `ConcurrencyReport`. A regressão que isto evita: o driver acessava o
    relatório por chave e quebrava com
    `'ConcurrencyReport' object is not subscriptable` (medido em 2026-12-12:
    80 de 120 runs do cenário `concurrency` marcados como falha).
    """
    if isinstance(rep, dict):
        return rep.get(name)
    return getattr(rep, name, None)


async def run_one(system: str, scenario: str, args, port, entry: str,
                  run_idx: int) -> dict:
    wf = WorkflowInput(case_id=args.case,
                       workflow_id=f"{system}-{scenario}-{args.case}-r{run_idx:03d}",
                       workload_id={"serial": "fork_join_serial_v1",
                                    "forkjoin": "fork_join_v1"}.get(scenario,
                                                                    "seq_chain_v1"))
    active = system == "dds" and getattr(args, "dds_mode", "legacy") == "active"
    t0 = time.monotonic()
    rec: dict = {"run_index": run_idx, "system": system, "scenario": scenario,
                 "case_id": args.case, "workflow_id": wf.workflow_id,
                 "seed": args.seed_base + run_idx, "warmup": run_idx < args.warmup,
                 "t_start_monotonic": t0}
    try:
        if scenario == "seq":
            fn = {"langgraph": run_seq_langgraph, "maf": run_seq_maf,
                  "dds": run_seq_dds_active if active else run_seq_dds}[system]
            r = await fn(wf, port, PROMPTS_DIR, entry)
        elif scenario == "forkjoin":
            fn = {"langgraph": run_forkjoin_langgraph, "maf": run_forkjoin_maf,
                  "dds": run_forkjoin_dds_active if active else run_forkjoin_dds}[system]
            if system == "langgraph":
                r = await fn(wf, port, PROMPTS_DIR, entry, limit_p=2)
            elif system == "maf":
                r = await fn(wf, port, PROMPTS_DIR, entry, serial=False)
            else:
                r = await fn(wf, port, PROMPTS_DIR, entry, serial=False)
        elif scenario == "serial":
            fn = {"langgraph": run_forkjoin_langgraph, "maf": run_forkjoin_maf,
                  "dds": run_forkjoin_dds_active if active else run_forkjoin_dds}[system]
            if system == "langgraph":
                r = await fn(wf, port, PROMPTS_DIR, entry, limit_p=1)
            else:
                r = await fn(wf, port, PROMPTS_DIR, entry, serial=True)
        elif scenario == "stream":
            if system == "dds":
                raise SystemExit("stream DDS: usar chunks de TaskOutput via agent (T-907-09 not applicable aqui); cenário 907 cobre direct/LG/MAF")
            base = {"langgraph": stream_langgraph, "maf": stream_maf}[system]
            rep = await base(wf, port, PROMPTS_DIR, entry)
            rec.update(ttfc_s=rep.ttfc_s, granularity=rep.granularity,
                       text_head=rep.text[:80])
            r = None
        elif scenario == "concurrency":
            if system == "dds":
                rep = await (run_concurrency_dds_active if active
                             else run_concurrency_dds)(wf, port, PROMPTS_DIR, entry,
                                                      c=args.concurrency)
            else:
                base = {"langgraph": run_concurrency_langgraph,
                        "maf": run_concurrency_maf}[system]
                rep = await base(wf, port, PROMPTS_DIR, entry, c=args.concurrency)
            rec.update(completed=_rep_field(rep, "completed"),
                       failed=_rep_field(rep, "failed"),
                       makespan_s=_rep_field(rep, "makespan_s"),
                       per_workflow_s=_rep_field(rep, "per_workflow_s"),
                       errors=_rep_field(rep, "errors"))
            r = None
        elif scenario == "recovery":
            if system == "dds":
                raise SystemExit("recovery DDS = protocolo EXP4/880 congelado "
                                 "(reaper/orchestrator); ver REPORT")
            client = _make_llm_port(args, args.seed_base + run_idx)
            counter = CallCounterPort(client)
            port = FaultyPort(counter, fail_on_stage="C", times=1)
            if system == "langgraph":
                rep = await run_recovery_langgraph(wf, port, PROMPTS_DIR, entry,
                                                   counter)
            else:
                maf_dir = Path(args.out) / "maf-ckpt"
                maf_dir.mkdir(parents=True, exist_ok=True)
                rep = await run_recovery_maf(wf, port, PROMPTS_DIR, entry,
                                             str(maf_dir), counter)
            rec["status"] = ("completed" if (rep.failed_first_run
                                             and rep.completed_on_resume) else "failed")
            rec.update(failed_first_run=rep.failed_first_run,
                       completed_on_resume=rep.completed_on_resume,
                       stage_counts=rep.stage_counts, t_fail_s=rep.t_fail_s,
                       t_recover_s=rep.t_recover_s, detail=rep.detail)
            r = None
        else:
            raise SystemExit(f"cenário desconhecido: {scenario}")
        rec["t_total_s"] = time.monotonic() - t0
        if "status" not in rec:
            rec["status"] = "completed" if r is None else r.status
        if r is not None:
            rec["stages"] = [{"step_id": s.step_id,
                              "tokens_prompt": s.tokens_prompt,
                              "tokens_completion": s.tokens_completion}
                             for s in r.stages]
            rec["content_head"] = {s.step_id: s.content[:64] for s in r.stages}
    except Exception as e:  # falha é DADO, não crash do driver
        rec["t_total_s"] = time.monotonic() - t0
        rec["status"] = "failed"
        rec["error"] = str(e)[:300]
    last_run = getattr(port, "last_run", None)
    if last_run is not None:
        rec["dds_active"] = last_run
        port.last_run = None
    port_records = getattr(port, "records", None)
    if port_records is not None:
        rec["stage_timings"] = [dict(r) for r in port_records]
        port.records = []
    return rec


async def main_async(args):
    # A carga real troca o diretório de prompts e o arquivo de casos; os
    # sistemas leem PROMPTS_DIR (nomes seq_*/fork_* dentro dele).
    global PROMPTS_DIR
    PROMPTS_DIR = str(args.prompts_dir)
    entry = load_entry(args.case, Path(args.cases))
    systems = [s.strip() for s in args.systems.split(",") if s.strip()]
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    # Sobe a sessao MCP NA task principal: os nos do LangGraph/MAF rodam em
    # tasks proprias e o cancel scope do SDK nao pode ser fechado em outra.
    mcp = _get_mcp_client(args)
    if mcp is not None:
        await mcp.list_tool_defs()
    files = {s: open(out / f"{s}-{args.scenario}.jsonl", "a") for s in systems}
    manifest = {
        "created_utc": datetime.now(timezone.utc).isoformat(),
        "scenario": args.scenario, "systems": systems, "runs": args.runs,
        "warmup": args.warmup, "case": args.case, "model": args.model,
        "llama_url": args.llama_url, "temperature": args.temperature,
        "max_tokens": args.max_tokens, "seed_base": args.seed_base,
        "concurrency": args.concurrency, "dds_domain": args.dds_domain,
        "python": platform.python_version(), "prompts_dir": PROMPTS_DIR,
        "cases_file": str(args.cases),
        "provider": args.provider,
    }
    if args.provider == "openrouter":
        import hashlib

        manifest.update({
            "openrouter_base_url": args.openrouter_base_url,
            "model_requested": resolve_model(args),
            "tier": args.tier,
            "catalog": str(args.catalog),
            "catalog_sha256": hashlib.sha256(
                Path(args.catalog).read_bytes()).hexdigest(),
            "budget_microusd": args.budget_microusd,
            "max_retries": args.max_retries,
            "allow_paid_api": args.allow_paid_api,
        })
    if "dds" in systems and getattr(args, "dds_mode", "legacy") == "active":
        manifest.update({
            "dds_mode": "active",
            "luna_run_bin": args.luna_run_bin,
            "dds_planner": args.dds_planner,
            "dds_qos_profile": args.dds_qos_profile,
            "dds_max_parallelism": args.dds_max_parallelism,
            "dds_journal_root": str(Path(args.out) / "dds-journals"),
            "dds_env": list(args.dds_env),
            "dds_prompt_assembly": (
                "engine (template do no + secoes de artefato resolvido); "
                "NAO e build_messages — ver BASELINE_CLOUD_PARITY.md"
            ),
            "dds_tokens_source": ("agent telemetry jsonl" if args.dds_agent_telemetry
                                  else "telemetria do agente (o journal nao carrega tokens/custo)"),
            "dds_agent_telemetry": args.dds_agent_telemetry,
        })
    for i in range(args.runs + args.warmup):
        for s in systems:  # round-robin entre sistemas (drift térmico igual)
            port = make_port(s, args, seed=args.seed_base + i)
            rec = await run_one(s, args.scenario, args, port, entry, i)
            files[s].write(json.dumps(rec, ensure_ascii=False) + "\n")
            files[s].flush()
            print(f"[{i + 1}/{args.runs + args.warmup}] {s} {args.scenario}: "
                  f"{rec['status']} {rec['t_total_s']:.2f}s", flush=True)
    for f in files.values():
        f.close()
    await _close_mcp_client()
    if _LEDGER is not None:
        _LEDGER.close()
    if "dds" in systems:
        # B5 (residual de FIX12): pico de bytes do cache de TaskOutput medido
        # pelos `submit-one` desta campanha.
        from baselines.systems import dds_rust
        manifest["dds_output_bytes_peak"] = dds_rust.PEAK_OUTPUT_BYTES
    (out / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False,
                                                  indent=2))
    print(f"ok: {out}/")


def main():
    p = argparse.ArgumentParser(prog="baselines.driver")
    p.add_argument("--systems", required=True,
                   help="lista separada por vírgulas: langgraph,maf,dds")
    p.add_argument("--scenario", required=True, choices=SCENARIOS)
    p.add_argument("--runs", type=int, default=30)
    p.add_argument("--warmup", type=int, default=10)
    p.add_argument("--case", default="caso-04")
    p.add_argument("--cases", default=str(FIXTURES),
                   help="JSONL de casos (ex.: baselines/fixtures/cases_real.jsonl)")
    p.add_argument("--prompts-dir", default=PROMPTS_DIR,
                   help="diretório de prompts (ex.: baselines/prompts/real "
                        "para a carga real; os sistemas esperam os nomes "
                        "seq_*/fork_* dentro dele)")
    p.add_argument("--llama-url", default="http://127.0.0.1:8083")
    p.add_argument("--model", default="gemma-4-12b")
    p.add_argument("--temperature", type=float, default=0.0)
    p.add_argument("--max-tokens", type=int, default=512)
    p.add_argument("--timeout-s", type=float, default=180.0)
    p.add_argument("--seed-base", type=int, default=1000)
    p.add_argument("--concurrency", type=int, default=4)
    p.add_argument("--provider", choices=("llama", "openrouter"), default="llama",
                   help="backend de inferência dos baselines (M6)")
    p.add_argument("--openrouter-base-url", default=DEFAULT_BASE_URL)
    p.add_argument("--catalog", default=str(CATALOG_DEFAULT))
    p.add_argument("--tier", choices=("low", "medium", "advanced", "ultra"),
                   help="resolve o modelo pelo catálogo (paridade com o braço DDS)")
    p.add_argument("--allow-paid-api", action="store_true",
                   help="opt-in explícito de gasto (nunca automático)")
    p.add_argument("--budget-microusd", type=int, default=0)
    p.add_argument("--max-retries", type=int, default=2)
    p.add_argument("--send-seed", action="store_true",
                   help="envia seed ao provedor (o braço DDS nao envia; padrao off)")
    p.add_argument("--dds-bin", default="submit-one")
    p.add_argument("--dds-domain", type=int, default=79)
    p.add_argument("--dds-mode", choices=("legacy", "active"), default="legacy",
                   help="legacy = submit-one (historico); active = luna-run + "
                        "agent --engine cloud (caminho ativo)")
    p.add_argument("--luna-run-bin", default="luna-run")
    p.add_argument("--dds-planner", choices=("mock", "luna"), default="mock",
                   help="mock = sem chamada paga ao planejador; luna = 1 chamada "
                        "por workflow (modo C do protocolo)")
    p.add_argument("--dds-qos-profile", default="balanced")
    p.add_argument("--dds-timeout-s", type=float, default=180.0)
    p.add_argument("--dds-max-parallelism", type=int, default=1)
    p.add_argument("--dds-agent-telemetry",
                   help="JSONL de telemetria do agente (agent --telemetry-jsonl) "
                        "para tokens, custo e generation id por chamada")
    p.add_argument("--dds-env", action="append", default=[],
                   help="KEY=VALUE repassado ao luna-run (repetivel; ex.: "
                        "LD_LIBRARY_PATH=/opt/cyclonedds/lib)")
    p.add_argument("--dds-tools-file",
                   help="JSON de ferramentas MCP repassado ao luna-run (--tools-file)")
    p.add_argument("--dds-agents-file",
                   help="JSON de catalogo de agentes repassado ao luna-run (--agents)")
    p.add_argument("--mcp-server-python",
                   help="python do servidor MCP (venv própria); com "
                        "--mcp-root liga as tools reais nos braços Python")
    p.add_argument("--mcp-root", help="raiz do sandbox do servidor MCP")
    p.add_argument("--tool-max-turns", type=int, default=6,
                   help="teto de turnos do laço de tools (paridade com o agente)")
    p.add_argument("--ledger",
                   help="SQLite do ledger da campanha (teto global fail-closed "
                        "nos três braços)")
    p.add_argument("--campaign-id", default="default")
    p.add_argument("--ledger-profile", default="development")
    p.add_argument("--out", required=True)
    asyncio.run(main_async(p.parse_args()))


if __name__ == "__main__":
    main()
