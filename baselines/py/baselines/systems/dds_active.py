"""Braço DDS do driver no CAMINHO ATIVO (`luna-run` + `agent --engine cloud`).

Substitui o braço legado (`dds_rust.py`: bin `submit-one` por estágio, com o
encadeamento A→B→C dirigido pelo harness) quando `--dds-mode active`.

Diferença estrutural: aqui o ENCADEAMENTO é do ENGINE (plano + tasks +
artefatos resolvidos por `input_refs`), então a montagem de prompt NÃO é a
`build_messages` dos baselines. A diferença está registrada em
`BASELINE_CLOUD_PARITY.md` §6 e **não se afirma equivalência byte a byte**
entre o braço DDS e os braços Python.

O agente NÃO é gerenciado aqui: a campanha sobe os agentes
(`agent --engine cloud`) no domínio informado e este braço publica um
workflow por `luna-run`, lendo o resultado do journal (sqlite).

O que o journal fornece: conteúdo e hash por nó, `task_id` e estado por
tentativa, `plan_hash` e a telemetria da chamada ao planner. O que NÃO
fornece: tokens e custo da inferência (vivem na telemetria do agente) — por
isso `tokens_*` saem 0 e `last_run` marca `tokens_source`.
"""

from __future__ import annotations

import asyncio
import json
import os
import shutil
import sqlite3
import time
from dataclasses import dataclass, field
from pathlib import Path

from baselines.contracts import StageOutput, WorkflowInput, WorkflowResult
from baselines.systems.assembly import load_prompt

SEQ_PROMPTS = {
    "A": "seq_A_analyst_v1.txt",
    "B": "seq_B_reviewer_v1.txt",
    "C": "seq_C_consolidator_v1.txt",
}
FORK_PROMPTS = {
    "A": "fork_A_correctness_v1.txt",
    "B": "fork_B_security_v1.txt",
    "C": "fork_C_consolidator_v1.txt",
}
# O compilador v2 exige node_id ASCII estavel: [a-z][a-z0-9_]{0,47}.
# Os nos usam minusculas e sao mapeados para o step_id dos baselines.
STEP_OF = {"a": "A", "b": "B", "c": "C"}


def _node(node_id: str, prompt_file: str, prompts_dir: str, depends_on: list[str],
          input_refs: list[dict], output_key: str) -> dict:
    return {
        "node_id": node_id,
        "title": node_id,
        "instruction": load_prompt(prompts_dir, prompt_file),
        "action": "llm",
        # capabilities do catálogo rev 2 (as mesmas do harness de paridade).
        "capability": "analysis" if node_id == "a" else "general",
        "tool_id": None,
        "depends_on": list(depends_on),
        "input_refs": list(input_refs),
        "outputs": [{"key": output_key, "type": "text"}],
        "difficulty_tier": "low",
        "tier_rationale": None,
    }


def _user_input() -> dict:
    return {"name": "entrada", "source": "user", "node_id": None, "output_key": "intent"}


def _node_input(producer: str, output_key: str) -> dict:
    return {"name": f"saida_{producer.lower()}", "source": "node",
            "node_id": producer, "output_key": output_key}


def build_proposal(scenario: str, prompts_dir: str) -> dict:
    """DAG congelado do cenário no formato plan-proposal.v2 (nós A/B/C)."""
    if scenario == "seq":
        p = SEQ_PROMPTS
        nodes = [
            _node("a", p["A"], prompts_dir, [], [_user_input()], "analysis"),
            _node("b", p["B"], prompts_dir, ["a"], [_node_input("a", "analysis")], "review"),
            _node("c", p["C"], prompts_dir, ["a", "b"],
                  [_node_input("a", "analysis"), _node_input("b", "review")], "final"),
        ]
    elif scenario in ("forkjoin", "serial"):
        p = FORK_PROMPTS
        # forkjoin: A e B independentes; serial: B espera A (ordem) sem consumir A.
        deps_b = [] if scenario == "forkjoin" else ["a"]
        nodes = [
            _node("a", p["A"], prompts_dir, [], [_user_input()], "correctness"),
            _node("b", p["B"], prompts_dir, deps_b, [_user_input()], "security"),
            _node("c", p["C"], prompts_dir, ["a", "b"],
                  [_node_input("a", "correctness"), _node_input("b", "security")], "final"),
        ]
    else:
        raise ValueError(f"cenário sem proposta no caminho ativo: {scenario}")
    return {
        "schema_version": "plan-proposal.v2",
        "status": "ready",
        "summary": f"{scenario} (caminho ativo)",
        "questions": [],
        "nodes": nodes,
        "final_node_id": "c",
    }


def build_request(request_id: str, entry: str, cfg: "ActiveConfig") -> dict:
    """workflow-request.v1 do cenário (mesma forma do harness de paridade)."""
    return {
        "schema_version": "workflow-request.v1",
        "request_id": request_id,
        "intent": entry,
        "directives": {
            "qos_profile": cfg.qos_profile,
            "mode": "auto_dag",
            "max_parallelism": cfg.max_parallelism,
            "deadline_ms": cfg.deadline_ms,
            "budget_microusd": cfg.budget_microusd,
            "output_format": "markdown",
            "approval": "external",
            "privacy": "remote_allowed",
        },
        "requested_steps": [],
        "attachments": [],
    }


def read_agent_telemetry(path, offset=0):
    """Le INCREMENTALMENTE o JSONL de telemetria do agente.

    `request_id` e `{task_id}#{retry}`. Devolve (request_id -> registro,
    novo offset em bytes): o offset evita reler a campanha inteira a cada run.
    """
    if not path or not Path(path).exists():
        return {}, offset
    with open(path, 'rb') as fh:
        fh.seek(offset)
        raw = fh.read()
        new_offset = fh.tell()
    out = {}
    for line in raw.decode('utf-8', errors='replace').splitlines():
        if not line.strip():
            continue
        try:
            rec = json.loads(line)
        except ValueError:
            continue
        rid = rec.get('request_id', '')
        if rid:
            out[rid] = rec
    return out, new_offset


def attach_telemetry(nodes, telemetry):
    """Correlaciona no -> telemetria pelo `task_id` (`{task_id}#{retry}`).

    Devolve {'per_step': {step_id: {...}}, 'totals': {...}}. Custo ausente e
    `None` (desconhecido) e marca `cost_known: false` - nunca zero.
    """
    by_task = {rid.split('#', 1)[0]: rec for rid, rec in telemetry.items()}
    per_step = {}
    totals = {'tokens_prompt': 0, 'tokens_completion': 0, 'cost_microusd': 0,
              'cost_known': True, 'matched': 0}
    for n in nodes:
        rec = by_task.get(n.get('task_id', ''))
        if not rec:
            continue
        entry = {
            'generation_id': rec.get('generation_id'),
            'model_resolved': rec.get('model_resolved'),
            'tokens_prompt': int(rec.get('prompt_tokens', 0) or 0),
            'tokens_completion': int(rec.get('completion_tokens', 0) or 0),
            'cost_microusd': rec.get('cost_microusd'),
            'ttft_ms': rec.get('ttft_ms'),
            'total_ms': rec.get('total_ms'),
            'itl_max_us': rec.get('itl_max_us'),
            'itl_mean_us': rec.get('itl_mean_us'),
            'chunks': rec.get('chunks'),
            'failure': rec.get('failure'),
        }
        per_step[n['step_id']] = entry
        totals['matched'] += 1
        totals['tokens_prompt'] += entry['tokens_prompt']
        totals['tokens_completion'] += entry['tokens_completion']
        cost = entry['cost_microusd']
        if cost is None:
            totals['cost_known'] = False
        else:
            totals['cost_microusd'] += int(cost)
    return {'per_step': per_step, 'totals': totals}


@dataclass
class ActiveConfig:
    luna_run_bin: str
    domain: int
    journal_root: str
    catalog: str
    tier: str = "medium"
    planner: str = "mock"          # mock = sem chamada paga ao planejador
    timeout_s: int = 180
    max_parallelism: int = 1
    max_prompt_bytes: int = 65_536
    budget_microusd: int = 500_000
    deadline_ms: int = 120_000
    qos_profile: str = "balanced"
    calibration_pin: str = "frontier:dag:qos-tag:v1"
    catalog_revision: int = 2
    # Ambiente extra do `luna-run` (ex.: LD_LIBRARY_PATH do CycloneDDS).
    extra_env: dict[str, str] = field(default_factory=dict)
    # JSONL de telemetria do agente (`agent --telemetry-jsonl`): fonte de
    # tokens, custo e generation id por chamada.
    agent_telemetry: str | None = None
    # Teto de tokens por no (paridade com os bracos Python do driver).
    max_tokens: int | None = None
    # Ledger da campanha: o custo do PLANNER entra no mesmo teto global.
    ledger: str | None = None
    campaign_id: str | None = None
    ledger_profile: str | None = None
    # Catalogos sanitizados repassados ao `luna-run` (--tools-file / --agents)
    # para que o GPT Luna enxergue agentes e ferramentas read-only disponiveis.
    tools_file: str | None = None
    agents_file: str | None = None


@dataclass
class JournalView:
    workflow_id: str = ""
    plan_hash: str = ""
    planner_call: dict = field(default_factory=dict)
    nodes: list[dict] = field(default_factory=list)


def read_journal(db: Path) -> JournalView:
    """Lê o journal (sqlite) de UM workflow: artefatos, tentativas, plano."""
    view = JournalView()
    con = sqlite3.connect(db)
    try:
        row = con.execute("SELECT workflow_id FROM workflows LIMIT 1").fetchone()
        if row:
            view.workflow_id = row[0]
        row = con.execute(
            "SELECT plan_hash FROM plans ORDER BY plan_revision DESC LIMIT 1"
        ).fetchone()
        if row:
            view.plan_hash = row[0]
        row = con.execute(
            "SELECT planner_id, planner_revision, planner_tokens, microunits_reserved,"
            " latency_ms, cost_microusd, generation_id FROM planner_calls"
            " ORDER BY plan_revision DESC LIMIT 1"
        ).fetchone()
        if row:
            view.planner_call = {
                "planner_id": row[0], "planner_revision": row[1],
                "planner_tokens": row[2], "microunits_reserved": row[3],
                "latency_ms": row[4], "cost_microusd": row[5],
                "generation_id": row[6],
            }
        attempts = {
            node: (task_id, state)
            for (node, task_id, state) in con.execute(
                "SELECT node_id, task_id, state FROM attempts"
            )
        }
        # `artifacts` nao tem task_id: a correlacao no -> task vem de
        # `attempts` (chave (workflow_id, node_id, attempt)).
        for node, output_name, content_hash, content in con.execute(
            "SELECT node_id, output_name, content_hash, content"
            " FROM artifacts ORDER BY node_id"
        ):
            att = attempts.get(node, ("", ""))
            view.nodes.append({
                "node_id": node,
                "step_id": STEP_OF.get(node, node.upper()),
                "output_name": output_name,
                "content_hash": content_hash,
                "content": content,
                "task_id": att[0],
                "state": att[1],
            })
    finally:
        con.close()
    return view


class DdsActiveClient:
    """Publica UM workflow pelo `luna-run` e devolve os artefatos do journal."""

    def __init__(self, cfg: ActiveConfig):
        self.cfg = cfg
        self.last_run: dict | None = None
        self._tele_offset = 0

    async def run_workflow(self, workflow_id: str, scenario: str, prompts_dir: str,
                           entry: str) -> WorkflowResult:
        cfg = self.cfg
        work = Path(cfg.journal_root) / workflow_id
        # journal limpo por run: um journal antigo faria o runtime recuperar o
        # workflow anterior em vez de executar (artefatos da rodada passada).
        shutil.rmtree(work, ignore_errors=True)
        work.mkdir(parents=True, exist_ok=True)
        req_path = work / "request.json"
        prop_path = work / "proposal.json"
        proposal = build_proposal(scenario, prompts_dir)
        req_path.write_text(json.dumps(build_request(workflow_id, entry, cfg)),
                            encoding="utf-8")
        prop_path.write_text(json.dumps(proposal), encoding="utf-8")

        cmd = [
            cfg.luna_run_bin,
            "--domain", str(cfg.domain),
            "--planner", cfg.planner,
            "--proposal-file", str(prop_path),
            "--intent-file", str(req_path),
            "--calibration-pin", cfg.calibration_pin,
            "--catalog-revision", str(cfg.catalog_revision),
            "--catalog", cfg.catalog,
            "--tier", cfg.tier,
            "--journal-dir", str(work / "journal"),
            "--timeout-s", str(cfg.timeout_s),
            "--expect", "1",
            "--max-parallelism", str(cfg.max_parallelism),
            "--max-prompt-bytes", str(cfg.max_prompt_bytes),
        ]
        if cfg.tools_file:
            cmd += ["--tools-file", cfg.tools_file]
        if cfg.agents_file:
            cmd += ["--agents", cfg.agents_file]
        elif cfg.planner == "luna":
            # Sem --agents explicito, gera inventario minimo sanitizado das
            # capabilities ativas para que o GPT Luna nao rejeite por catalogo vazio.
            default_agents = work / "agents.json"
            default_agents.write_text(
                json.dumps([
                    {
                        "agent_id": "camp-a1",
                        "capabilities": [
                            "analysis",
                            "code_review",
                            "security_audit",
                            "summarization",
                            "general",
                        ],
                    }
                ]),
                encoding="utf-8",
            )
            cmd += ["--agents", str(default_agents)]
        if cfg.ledger:
            cmd += ["--ledger", cfg.ledger]
            if cfg.campaign_id:
                cmd += ["--campaign-id", cfg.campaign_id]
            if cfg.ledger_profile:
                cmd += ["--ledger-profile", cfg.ledger_profile]
        if cfg.planner == "luna":
            # O planner faz chamada paga: o opt-in explicito e obrigatorio.
            cmd += ["--allow-paid-api"]
        if cfg.budget_microusd:
            cmd += ["--budget-micro-usd", str(cfg.budget_microusd)]
        if cfg.max_tokens is not None:
            # `luna-run --max-tokens` e o TETO AGREGADO do plano: o compilador
            # deriva o teto por no como (agregado - tokens do planner) / nos.
            # Para um teto por chamada N: agregado = N * nos + folga (64, que
            # cobre o planner mock). Com `--dds-planner luna`, a folga precisa
            # cobrir os tokens reais do planner — o compile falha fechado.
            nodes = len(proposal["nodes"])
            # Com planner luna a folga precisa cobrir os tokens REAIS do
            # planner (o compile falha fechado se o teto nao fechar).
            folga = 4096 if cfg.planner == "luna" else 64
            cmd += ["--max-tokens", str(cfg.max_tokens * nodes + folga)]
        t0 = time.monotonic()
        env = {**os.environ, **cfg.extra_env}
        proc = await asyncio.create_subprocess_exec(
            *cmd, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE,
            env=env)
        out, err = await proc.communicate()
        e2e_s = time.monotonic() - t0
        if proc.returncode != 0:
            raise RuntimeError(
                f"luna-run rc={proc.returncode}: {err.decode(errors='replace')[:300]}"
            )

        db = work / "journal" / "engine.db"
        if not db.exists():
            raise RuntimeError(f"journal ausente apos luna-run: {db}")
        view = read_journal(db)
        if not view.nodes:
            raise RuntimeError("luna-run terminou sem artefatos no journal")

        # tokens/custo/generation id vêm da telemetria do agente (o journal
        # não os carrega); sem `--dds-agent-telemetry` ficam 0 e o manifesto
        # registra a origem ausente.
        tele_by_step = {}
        totals = {}
        if cfg.agent_telemetry:
            telemetry, self._tele_offset = read_agent_telemetry(
                Path(cfg.agent_telemetry), self._tele_offset)
            attached = attach_telemetry(view.nodes, telemetry)
            tele_by_step = attached["per_step"]
            totals = attached["totals"]

        stages = tuple(
            StageOutput(
                request_id=n["task_id"],
                step_id=n["step_id"],
                content=n["content"],
                output_hash=n["content_hash"],
                tokens_prompt=int(
                    tele_by_step.get(n["step_id"], {}).get("tokens_prompt", 0)),
                tokens_completion=int(
                    tele_by_step.get(n["step_id"], {}).get("tokens_completion", 0)),
            )
            for n in view.nodes
        )
        self.last_run = {
            "mode": "active",
            "workflow_id": view.workflow_id or workflow_id,
            "plan_hash": view.plan_hash,
            "planner_call": view.planner_call,
            "journal_db": str(db),
            "e2e_s": e2e_s,
            "tier": cfg.tier,
            "planner": cfg.planner,
            "qos_profile": cfg.qos_profile,
            "tokens_source": ("agent telemetry jsonl" if cfg.agent_telemetry
                              else "agent_telemetry (nao disponivel no journal)"),
            "telemetry": ({"per_step": tele_by_step, "totals": totals}
                          if cfg.agent_telemetry else None),
            "nodes": [{k: v for k, v in n.items() if k != "content"} for n in view.nodes],
            "luna_run_stdout_tail": out.decode(errors="replace")[-400:],
        }
        return WorkflowResult(workflow_id=workflow_id,
                              workload_id={"forkjoin": "fork_join_v1",
                                           "serial": "fork_join_serial_v1"}
                              .get(scenario, "seq_chain_v1"),
                              status="completed", stages=stages)


async def run_seq_dds_active(wf: WorkflowInput, client: DdsActiveClient,
                             prompts_dir: str, entry: str) -> WorkflowResult:
    return await client.run_workflow(wf.workflow_id, "seq", prompts_dir, entry)


async def run_forkjoin_dds_active(wf: WorkflowInput, client: DdsActiveClient,
                                  prompts_dir: str, entry: str,
                                  serial: bool = False) -> WorkflowResult:
    return await client.run_workflow(
        wf.workflow_id, "serial" if serial else "forkjoin", prompts_dir, entry)


async def run_concurrency_dds_active(wf: WorkflowInput, client: DdsActiveClient,
                                     prompts_dir: str, entry: str, c: int) -> dict:
    """c workflows simultâneos: um `luna-run` (e um journal) por workflow."""
    t0 = time.monotonic()

    async def one(i: int):
        s0 = time.monotonic()
        wfi = WorkflowInput(case_id=wf.case_id, workflow_id=f"{wf.workflow_id}-{i}",
                            workload_id="seq_chain_v1")
        r = await run_seq_dds_active(wfi, client, prompts_dir, entry)
        return r, time.monotonic() - s0

    results = await asyncio.gather(*[one(i) for i in range(c)], return_exceptions=True)
    completed = failed = 0
    per_wf: list[float] = []
    errors: list[str] = []
    for r in results:
        if isinstance(r, Exception):
            failed += 1
            errors.append(str(r)[:200])
            continue
        res, dt = r
        if res.status == "completed" and len(res.stages) == 3:
            completed += 1
            per_wf.append(dt)
        else:
            failed += 1
            errors.append(f"status={res.status}")
    return {"system": "dds", "concurrency": c, "completed": completed,
            "failed": failed, "makespan_s": time.monotonic() - t0,
            "per_workflow_s": per_wf, "errors": errors}
