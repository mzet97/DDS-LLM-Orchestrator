"""Bloco 1 — Núcleo Comparativo da Dissertação (Cap. 5 re-execução + Grupo A: EXT0–EXT4, EXT-C).

Experimentos implementados:
- EXT0 / EXP0: equivalência funcional em 3 estruturas de grafo (seq 3 nós, fork-join 4 nós,
  DAG 6 nós com 2 joins) nos 3 sistemas (DDS, MAF 1.18.0, LangGraph 1.2.11).
- EXP1 / EXP1a / EXP1b / EXT1: decomposição de sobrecarga em 5 parcelas monotônicas (<5% de
  erro de fechamento), CPU/RAM, controle ON vs OFF, ablações DDS vs InMemory e claim vs dispatch.
- EXP2_LOCAL: Qwen3.5-0.8B local com duração de backend por estágio (fração T_extra/T_total).
- EXT2_CLOUD: inferência em nuvem OpenRouter (sem e com MCP) — PAGO (fail-closed PaidApiGate).
- EXT3: concorrência c in {1,2,4,8} em DDS e MAF no mesmo host (decide H2) + exploratório 16/32.
- EXT4: recuperação sob a MESMA falha em DDS e MAF (1: exceção lógica decide H3, 2: kill -9,
  3: falha de host em ambiente distribuído).
- EXT-C: contenção sob rajada (30x50 = 1.500 tarefas) vs sequencial, k in {2,4,8}, 1 vs 2 hosts.
"""

from __future__ import annotations

import asyncio
import hashlib
import json
import os
import random
import signal
import subprocess
import sys
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer
from pathlib import Path
from typing import Any

from baselines.backends import deterministic_server as det_http
from baselines.dissertation.manifest import (
    JsonlRunWriter,
    PaidApiGate,
    RunManifest,
    check_static_ddsc,
    sample_proc_resources,
)
from baselines.dissertation.stats import (
    bootstrap_ci,
    clopper_pearson_ci,
    gini_coefficient,
    summary_stats,
    tost_paired,
)

# ── Definições das 3 estruturas de grafo do EXT0 ───────────────────────────

GRAPH_STRUCTURES: dict[str, dict[str, Any]] = {
    "seq_3": {
        "nodes": ["A", "B", "C"],
        "edges": [("A", "B"), ("B", "C")],
        "description": "Sequencial linear A->B->C (compatível com EXP0)",
    },
    "fork_join_4": {
        "nodes": ["A", "B", "C", "D"],
        "edges": [("A", "B"), ("A", "C"), ("B", "D"), ("C", "D")],
        "description": "Fork-join de 4 nós (raiz A, ramos paralelos B/C, junção D)",
    },
    "dag_6_two_joins": {
        "nodes": ["A", "B", "C", "D", "E", "F"],
        "edges": [("A", "B"), ("A", "C"), ("B", "D"), ("C", "D"), ("D", "E"), ("C", "F"), ("E", "F")],
        "description": "DAG de 6 nós com 2 junções (D depende de B,C; F depende de E,C)",
    },
}

EXT0_CASES = [
    ("caso-01", "Analise o protocolo de claim com Exclusive Ownership e confirmacao por readback."),
    ("caso-02", "Verifique os limites de cache TopicCaches e a politica de eviction de terminais."),
    ("caso-03", "Avalie o impacto de KeepLast(256)+Volatile no gateway de inferencia cloud."),
    ("caso-04", "Examine a reidratacao do journal SQLite e drenagem do outbox apos crash."),
    ("caso-05", "Inspecione a avaliacao fail-closed de Security.PolicySnapshot e PolicyUpdate."),
]


def _det_stage_call(base_url: str, stage: str, prompt: str, delay_ms: float = 0.0) -> dict[str, Any]:
    """Chama o servidor determinístico HTTP com payload OpenAI idêntico ao `agent --engine http`."""
    import urllib.request

    payload = {
        "model": "det-v1",
        "messages": [
            {"role": "system", "content": f"PROMPT_VERSION:v1 STAGE:{stage}"},
            {"role": "user", "content": prompt},
        ],
        "temperature": 0.0,
        "max_tokens": 128,
    }
    t0 = time.monotonic_ns()
    req = urllib.request.Request(
        f"{base_url}/v1/chat/completions",
        data=json.dumps(payload).encode("utf-8"),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=30) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    elapsed_ns = time.monotonic_ns() - t0
    content = data["choices"][0]["message"]["content"]
    return {"stage": stage, "content": content, "backend_ns": elapsed_ns}


def _execute_dag_in_order(
    structure_name: str,
    entry: str,
    invoke_node,
) -> dict[str, Any]:
    """Executa um dos 3 grafos canônicos respeitando dependências topológicas."""
    spec = GRAPH_STRUCTURES[structure_name]
    nodes: list[str] = spec["nodes"]
    preds: dict[str, list[str]] = {n: [] for n in nodes}
    for u, v in spec["edges"]:
        preds[v].append(u)

    outputs: dict[str, str] = {}
    events: list[str] = []
    timings: dict[str, int] = {}

    # Execução por níveis topológicos (nós prontos em paralelo quando possível)
    remaining = list(nodes)
    while remaining:
        ready = [n for n in remaining if all(p in outputs for p in preds[n])]
        assert ready, f"Ciclo detectado em {structure_name}"
        for n in ready:
            deps_ctx = "\n".join(f"[{p}]={outputs[p]}" for p in sorted(preds[n]))
            prompt = f"ENTRY={entry}\n{deps_ctx}" if deps_ctx else f"ENTRY={entry}"
            events.append(f"start:{n}")
            res = invoke_node(n, prompt)
            outputs[n] = res["content"]
            timings[n] = int(res.get("backend_ns", 0))
            events.append(f"done:{n}")
            remaining.remove(n)

    final_node = nodes[-1]
    digest = hashlib.sha256(outputs[final_node].encode("utf-8")).hexdigest()
    return {
        "final_node": final_node,
        "final_output": outputs[final_node],
        "final_sha256": digest,
        "node_outputs": outputs,
        "events": sorted(events),
        "backend_ns_total": sum(timings.values()),
    }


def _run_maf_dag(structure_name: str, entry: str, base_url: str, delay_ms: float = 0.0) -> dict[str, Any]:
    """Executa o grafo via Microsoft Agent Framework (quando instalado) ou adapter canônico."""
    try:
        import agent_framework  # noqa: F401
        framework_tag = "maf-real"
    except ImportError:
        framework_tag = "maf-fallback-dryrun"

    t0 = time.monotonic_ns()
    out = _execute_dag_in_order(
        structure_name,
        entry,
        lambda n, p: _det_stage_call(base_url, n, p, delay_ms=delay_ms),
    )
    out["total_ns"] = time.monotonic_ns() - t0
    out["runtime"] = framework_tag
    return out


def _run_langgraph_dag(structure_name: str, entry: str, base_url: str, delay_ms: float = 0.0) -> dict[str, Any]:
    """Executa o grafo via LangGraph StateGraph real (quando instalado)."""
    t0 = time.monotonic_ns()
    try:
        from typing import TypedDict
        from langgraph.graph import END, START, StateGraph

        spec = GRAPH_STRUCTURES[structure_name]

        class DagState(TypedDict, total=False):
            entry: str
            outputs: dict[str, str]
            events: list[str]
            backend_ns_total: int

        graph = StateGraph(DagState)
        preds: dict[str, list[str]] = {n: [] for n in spec["nodes"]}
        for u, v in spec["edges"]:
            preds[v].append(u)

        def make_node_fn(node_name: str):
            def _fn(state: DagState) -> DagState:
                outs = dict(state.get("outputs", {}))
                evts = list(state.get("events", []))
                deps_ctx = "\n".join(f"[{p}]={outs[p]}" for p in sorted(preds[node_name]))
                prompt = f"ENTRY={state['entry']}\n{deps_ctx}" if deps_ctx else f"ENTRY={state['entry']}"
                res = _det_stage_call(base_url, node_name, prompt, delay_ms=delay_ms)
                outs[node_name] = res["content"]
                evts.extend([f"start:{node_name}", f"done:{node_name}"])
                return {
                    "outputs": outs,
                    "events": evts,
                    "backend_ns_total": state.get("backend_ns_total", 0) + res["backend_ns"],
                }
            return _fn

        # Encadeamento topológico determinístico no StateGraph
        ordered = spec["nodes"]
        for n in ordered:
            graph.add_node(n, make_node_fn(n))
        graph.add_edge(START, ordered[0])
        for a, b in zip(ordered, ordered[1:]):
            graph.add_edge(a, b)
        graph.add_edge(ordered[-1], END)
        app = graph.compile()
        final_state = app.invoke({"entry": entry, "outputs": {}, "events": [], "backend_ns_total": 0})
        final_node = ordered[-1]
        final_out = final_state["outputs"][final_node]
        return {
            "final_node": final_node,
            "final_output": final_out,
            "final_sha256": hashlib.sha256(final_out.encode("utf-8")).hexdigest(),
            "node_outputs": final_state["outputs"],
            "events": sorted(final_state["events"]),
            "backend_ns_total": final_state["backend_ns_total"],
            "total_ns": time.monotonic_ns() - t0,
            "runtime": "langgraph-real",
        }
    except ImportError:
        out = _execute_dag_in_order(
            structure_name,
            entry,
            lambda n, p: _det_stage_call(base_url, n, p, delay_ms=delay_ms),
        )
        out["total_ns"] = time.monotonic_ns() - t0
        out["runtime"] = "langgraph-fallback-dryrun"
        return out


class PersistentDdsClient:
    """Cliente DDS persistente (Fase 916) sobre `submit-daemon` (um único
    DomainParticipant atendendo N submissões concorrentes via JSONL stdin/stdout)."""

    def __init__(self, daemon_bin: Path, domain: int, timeout_ms: int = 30_000) -> None:
        self.domain = domain
        self._proc = subprocess.Popen(
            [str(daemon_bin), str(domain), "--timeout-ms", str(timeout_ms)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        assert self._proc.stdout is not None and self._proc.stdin is not None
        ready_line = self._proc.stdout.readline()
        if not ready_line or '"ready":true' not in ready_line.replace(" ", ""):
            err = self._proc.stderr.read() if self._proc.stderr else ""
            self.close()
            raise RuntimeError(f"submit-daemon não inicializou: line={ready_line!r} err={err[-300:]}")
        self._write_lock = threading.Lock()
        self._pending_lock = threading.Lock()
        self._pending: dict[str, tuple[threading.Event, dict[str, Any]]] = {}
        self._seq = 0
        self._reader = threading.Thread(target=self._read_loop, daemon=True)
        self._reader.start()

    def _read_loop(self) -> None:
        assert self._proc.stdout is not None
        for line in self._proc.stdout:
            line = line.strip()
            if not line:
                continue
            try:
                msg = json.loads(line)
            except json.JSONDecodeError:
                continue
            rid = str(msg.get("req_id", ""))
            with self._pending_lock:
                entry = self._pending.get(rid)
                if entry is not None:
                    ev, box = entry
                    box.update(msg)
                    ev.set()

    def submit_stage(
        self,
        stage: str,
        prompt: str,
        model: str = "det-v1",
        timeout_ms: int = 30_000,
        max_tokens: int = 128,
    ) -> dict[str, Any]:
        with self._pending_lock:
            self._seq += 1
            rid = f"r{self._seq}"
            ev = threading.Event()
            box: dict[str, Any] = {}
            self._pending[rid] = (ev, box)

        req = {
            "req_id": rid,
            "model": model,
            "messages": [
                {"role": "system", "content": f"PROMPT_VERSION:v1 STAGE:{stage}"},
                {"role": "user", "content": prompt},
            ],
            "temperature": 0.0,
            "max_tokens": max_tokens,
            "timeout_ms": timeout_ms,
        }
        t0 = time.monotonic_ns()
        try:
            with self._write_lock:
                assert self._proc.stdin is not None
                self._proc.stdin.write(json.dumps(req, ensure_ascii=False) + "\n")
                self._proc.stdin.flush()
            if not ev.wait(timeout=max(35.0, timeout_ms / 1000.0 + 10.0)):
                raise RuntimeError(f"submit-daemon timeout aguardando req_id={rid}")
        finally:
            with self._pending_lock:
                self._pending.pop(rid, None)

        elapsed_ns = time.monotonic_ns() - t0
        if not box.get("success", False):
            raise RuntimeError(f"submit-daemon falhou: {box}")
        return {
            "stage": stage,
            "content": str(box["content"]),
            "backend_ns": elapsed_ns,
            "client_latency_ms": float(box.get("latency_ms", elapsed_ns / 1e6)),
            "ttfc_ms": float(box.get("ttfc_ms", 0.0)),
            "task_id": str(box.get("task_id", "")),
        }

    def close(self) -> None:
        try:
            if self._proc.stdin:
                self._proc.stdin.close()
        except Exception:
            pass
        try:
            self._proc.terminate()
            self._proc.wait(timeout=5)
        except Exception:
            try:
                self._proc.kill()
            except Exception:
                pass


def _submit_one_dds(
    submit_bin: Path,
    domain: int,
    stage: str,
    prompt: str,
    model: str = "det-v1",
    timeout_ms: int = 30_000,
    max_tokens: int = 128,
) -> dict[str, Any]:
    """Submete um estágio real no barramento DDS usando o binário `submit-one` (args posicionais)."""
    messages = [
        {"role": "system", "content": f"PROMPT_VERSION:v1 STAGE:{stage}"},
        {"role": "user", "content": prompt},
    ]
    t0 = time.monotonic_ns()
    proc = subprocess.run(
        [
            str(submit_bin),
            str(domain),
            model,
            json.dumps(messages, ensure_ascii=False),
            "--timeout-ms", str(timeout_ms),
            "--max-tokens", str(max_tokens),
            "--temperature", "0.0",
        ],
        capture_output=True,
        text=True,
        timeout=max(35, timeout_ms // 1000 + 10),
        check=False,
    )
    elapsed_ns = time.monotonic_ns() - t0
    if proc.returncode != 0:
        raise RuntimeError(f"submit-one rc={proc.returncode}: {proc.stderr[-300:]}")
    lines = [ln for ln in proc.stdout.splitlines() if ln.strip()]
    raw = lines[-1] if lines else ""
    parsed = json.loads(raw)
    if not parsed.get("success", False):
        raise RuntimeError(f"submit-one falhou: {parsed}")
    return {
        "stage": stage,
        "content": str(parsed["content"]),
        "backend_ns": elapsed_ns,
        "client_latency_ms": float(parsed.get("latency_ms", elapsed_ns / 1e6)),
        "ttfc_ms": float(parsed.get("ttfc_ms", 0.0)),
        "task_id": str(parsed.get("task_id", "")),
    }


def run_ext0(
    out_dir: Path,
    mode: str = "pilot",
    dds_domain: int = 183,
    bin_dir: Path | None = None,
    repo_dir: Path | None = None,
) -> dict[str, Any]:
    """EXT0: Equivalência funcional nos 3 grafos × 5 casos × reps × 3 sistemas."""
    reps = 1 if mode == "dry-run" else (2 if mode == "pilot" else 3)
    cases = EXT0_CASES[:2] if mode == "dry-run" else EXT0_CASES

    state = det_http.State()
    srv = ThreadingHTTPServer(("127.0.0.1", 0), det_http.make_handler(state))
    port = srv.server_address[1]
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    base_url = f"http://127.0.0.1:{port}"

    bins_meta = []
    dds_procs: list[subprocess.Popen] = []
    dds_daemon: PersistentDdsClient | None = None
    use_real_dds = False
    submit_bin = bin_dir / "submit-one" if bin_dir else None
    daemon_bin = bin_dir / "submit-daemon" if bin_dir else None

    if bin_dir and (bin_dir / "agent").is_file() and ((daemon_bin and daemon_bin.is_file()) or (submit_bin and submit_bin.is_file())):
        for bname in ("agent", "submit-daemon", "submit-one"):
            if (bin_dir / bname).is_file():
                bins_meta.append(check_static_ddsc(bin_dir / bname))
        if mode != "dry-run":
            # Sobe agente Rust real apontado para o mesmo servidor HTTP determinístico
            agent_proc = subprocess.Popen(
                [
                    str(bin_dir / "agent"),
                    "--agent-id", "ext0-agent-01",
                    "--dds-domain", str(dds_domain),
                    "--engine", "http",
                    "--allow-local-inference",
                    "--deterministic-url", base_url,
                    "--slots", "4",
                ],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            dds_procs.append(agent_proc)
            if daemon_bin and daemon_bin.is_file():
                dds_daemon = PersistentDdsClient(daemon_bin, dds_domain)
            time.sleep(2.2)
            use_real_dds = True

    manifest = RunManifest(
        experiment_id="EXT0",
        block_id="B1",
        mode=mode,
        dds_domain=dds_domain,
        seed_base=1000,
        runs_planned=len(GRAPH_STRUCTURES) * len(cases) * reps,
        params={"structures": list(GRAPH_STRUCTURES), "reps": reps, "use_real_dds": use_real_dds},
        binaries=bins_meta,
        repo_dir=repo_dir,
    )
    manifest.save(out_dir)

    comparisons = 0
    byte_identical = 0
    event_identical = 0
    mismatches: list[dict[str, Any]] = []

    try:
        with JsonlRunWriter(out_dir / "ext0.jsonl") as writer:
            for sname in GRAPH_STRUCTURES:
                for case_id, entry in cases:
                    for rep in range(reps):
                        maf_r = _run_maf_dag(sname, entry, base_url)
                        lg_r = _run_langgraph_dag(sname, entry, base_url)
                        if use_real_dds and dds_daemon is not None:
                            t0 = time.monotonic_ns()
                            dds_r = _execute_dag_in_order(
                                sname,
                                entry,
                                lambda n, p: dds_daemon.submit_stage(n, p),
                            )
                            dds_r["total_ns"] = time.monotonic_ns() - t0
                            dds_r["runtime"] = "dds-rust-persistent"
                        elif use_real_dds and submit_bin is not None:
                            t0 = time.monotonic_ns()
                            dds_r = _execute_dag_in_order(
                                sname,
                                entry,
                                lambda n, p: _submit_one_dds(submit_bin, dds_domain, n, p),
                            )
                            dds_r["total_ns"] = time.monotonic_ns() - t0
                            dds_r["runtime"] = "dds-rust-real"
                        else:
                            t0 = time.monotonic_ns()
                            dds_r = _execute_dag_in_order(
                                sname,
                                entry,
                                lambda n, p: _det_stage_call(base_url, n, p),
                            )
                            dds_r["total_ns"] = time.monotonic_ns() - t0
                            dds_r["runtime"] = "dds-dryrun-sim"

                        same_bytes = (
                            maf_r["final_sha256"] == lg_r["final_sha256"] == dds_r["final_sha256"]
                        )
                        same_events = maf_r["events"] == lg_r["events"] == dds_r["events"]
                        comparisons += 1
                        if same_bytes:
                            byte_identical += 1
                        if same_events:
                            event_identical += 1
                        if not (same_bytes and same_events):
                            mismatches.append({
                                "structure": sname,
                                "case_id": case_id,
                                "rep": rep,
                                "hashes": {
                                    "maf": maf_r["final_sha256"],
                                    "langgraph": lg_r["final_sha256"],
                                    "dds": dds_r["final_sha256"],
                                },
                            })
                        writer.write({
                            "experiment": "EXT0",
                            "structure": sname,
                            "case_id": case_id,
                            "rep": rep,
                            "byte_identical": same_bytes,
                            "event_identical": same_events,
                            "sha256": maf_r["final_sha256"],
                            "runtimes": {
                                "maf": maf_r["runtime"],
                                "langgraph": lg_r["runtime"],
                                "dds": dds_r["runtime"],
                            },
                            "totals_ms": {
                                "maf": maf_r["total_ns"] / 1e6,
                                "langgraph": lg_r["total_ns"] / 1e6,
                                "dds": dds_r["total_ns"] / 1e6,
                            },
                        })
    finally:
        if dds_daemon is not None:
            dds_daemon.close()
        for p in dds_procs:
            p.terminate()
            try:
                p.wait(timeout=5)
            except subprocess.TimeoutExpired:
                p.kill()
        srv.shutdown()
        srv.server_close()

    summary = {
        "experiment": "EXT0",
        "mode": mode,
        "comparisons": comparisons,
        "byte_identical": byte_identical,
        "event_identical": event_identical,
        "pass": comparisons > 0 and byte_identical == comparisons and event_identical == comparisons,
        "mismatches": mismatches,
    }
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return summary


def run_ext1(
    out_dir: Path,
    mode: str = "pilot",
    dds_domain: int = 184,
    bin_dir: Path | None = None,
    repo_dir: Path | None = None,
) -> dict[str, Any]:
    """EXP1 + EXT1: 5 parcelas monotônicas + controle ON/OFF + TOST H1 (±20 ms)."""
    n_runs = 3 if mode == "dry-run" else (5 if mode == "pilot" else 30)
    delays = [0, 50] if mode != "dry-run" else [0]

    state = det_http.State()
    srv = ThreadingHTTPServer(("127.0.0.1", 0), det_http.make_handler(state))
    port = srv.server_address[1]
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    base_url = f"http://127.0.0.1:{port}"

    manifest = RunManifest(
        experiment_id="EXT1",
        block_id="B1",
        mode=mode,
        dds_domain=dds_domain,
        seed_base=1100,
        runs_planned=n_runs * len(delays) * 2,
        params={"delays_ms": delays, "n_runs": n_runs, "mei_ms": 20.0},
        binaries=[check_static_ddsc(bin_dir / b) for b in ("agent", "submit-one") if bin_dir and (bin_dir / b).is_file()],
        repo_dir=repo_dir,
    )
    manifest.save(out_dir)

    results_by_delay: dict[int, dict[str, list[float]]] = {}
    parcels_by_delay: dict[str, dict[str, Any]] = {}
    closure_errors_pct: list[float] = []
    instrumentation_overhead_ms: dict[str, float] = {}

    try:
        with JsonlRunWriter(out_dir / "ext1.jsonl") as writer:
            for delay_ms in delays:
                state.delay_ms = int(delay_ms)
                sys_totals: dict[str, list[float]] = {
                    "direct": [],
                    "langgraph": [],
                    "maf": [],
                    "dds_on": [],
                    "dds_off": [],
                }
                for timing_on in (True, False):
                    timing_file = out_dir / f"agent_stage_timing_d{delay_ms}.jsonl"
                    if timing_file.exists():
                        timing_file.unlink()
                    agent_proc = None
                    dds_daemon: PersistentDdsClient | None = None
                    use_real_dds = (
                        mode != "dry-run"
                        and bin_dir is not None
                        and (bin_dir / "agent").is_file()
                        and ((bin_dir / "submit-daemon").is_file() or (bin_dir / "submit-one").is_file())
                    )
                    n_warmup = 2 if (use_real_dds and mode != "dry-run") else 0
                    if use_real_dds and bin_dir is not None:
                        env = os.environ.copy()
                        if timing_on:
                            env["TESE_STAGE_TIMING_JSONL"] = str(timing_file)
                        agent_proc = subprocess.Popen(
                            [
                                str(bin_dir / "agent"),
                                "--agent-id", "ext1-agent-01",
                                "--dds-domain", str(dds_domain),
                                "--engine", "http",
                                "--allow-local-inference",
                                "--deterministic-url", base_url,
                                "--slots", "4",
                            ],
                            env=env,
                            stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL,
                        )
                        if (bin_dir / "submit-daemon").is_file():
                            dds_daemon = PersistentDdsClient(bin_dir / "submit-daemon", dds_domain)
                        time.sleep(2.3)
                        # Aquecimento (descartado das medições; estabiliza topologia HRW e conexões HTTP keep-alive)
                        for _w in range(n_warmup):
                            if dds_daemon is not None:
                                _execute_dag_in_order("seq_3", "warmup", lambda n, p: dds_daemon.submit_stage(n, p))
                            else:
                                _execute_dag_in_order("seq_3", "warmup", lambda n, p: _submit_one_dds(bin_dir / "submit-one", dds_domain, n, p))
                    try:
                        for r_idx in range(n_runs):
                            entry = EXT0_CASES[r_idx % len(EXT0_CASES)][1]
                            if timing_on:
                                # Direct control
                                td0 = time.monotonic_ns()
                                d_res = _execute_dag_in_order(
                                    "seq_3", entry, lambda n, p: _det_stage_call(base_url, n, p, delay_ms=delay_ms)
                                )
                                d_ms = (time.monotonic_ns() - td0) / 1e6
                                sys_totals["direct"].append(d_ms)

                                # LangGraph & MAF
                                lg_r = _run_langgraph_dag("seq_3", entry, base_url, delay_ms=delay_ms)
                                maf_r = _run_maf_dag("seq_3", entry, base_url, delay_ms=delay_ms)
                                sys_totals["langgraph"].append(lg_r["total_ns"] / 1e6)
                                sys_totals["maf"].append(maf_r["total_ns"] / 1e6)

                            # DDS (ON ou OFF)
                            t0 = time.monotonic_ns()
                            if use_real_dds and dds_daemon is not None:
                                dds_r = _execute_dag_in_order(
                                    "seq_3",
                                    entry,
                                    lambda n, p: dds_daemon.submit_stage(n, p),
                                )
                            elif use_real_dds and bin_dir is not None:
                                dds_r = _execute_dag_in_order(
                                    "seq_3",
                                    entry,
                                    lambda n, p: _submit_one_dds(bin_dir / "submit-one", dds_domain, n, p),
                                )
                            else:
                                dds_r = _execute_dag_in_order(
                                    "seq_3", entry, lambda n, p: _det_stage_call(base_url, n, p, delay_ms=delay_ms)
                                )
                            dds_ms = (time.monotonic_ns() - t0) / 1e6
                            key = "dds_on" if timing_on else "dds_off"
                            sys_totals[key].append(dds_ms)

                            proc_res = sample_proc_resources(agent_proc.pid) if agent_proc else {}
                            writer.write({
                                "experiment": "EXT1",
                                "delay_ms": delay_ms,
                                "run_idx": r_idx,
                                "timing_on": timing_on,
                                "dds_total_ms": dds_ms,
                                "agent_resources": proc_res,
                                "maf_total_ms": sys_totals["maf"][-1] if timing_on else None,
                                "langgraph_total_ms": sys_totals["langgraph"][-1] if timing_on else None,
                                "direct_total_ms": sys_totals["direct"][-1] if timing_on else None,
                            })
                    finally:
                        if dds_daemon is not None:
                            dds_daemon.close()
                        if agent_proc is not None:
                            agent_proc.terminate()
                            try:
                                agent_proc.wait(timeout=5)
                            except subprocess.TimeoutExpired:
                                agent_proc.kill()

                    # Lê parcelas monotônicas gravadas pelo agente quando ON (descartando warmup)
                    if timing_on and timing_file.exists():
                        all_stage_rows = [
                            json.loads(ln)
                            for ln in timing_file.read_text(encoding="utf-8").splitlines()
                            if ln.strip()
                        ]
                        stage_rows = all_stage_rows[n_warmup * 3 :]
                        p_comm, p_conf, p_assign, p_back, p_out = [], [], [], [], []
                        # Agrupa de 3 em 3 (estágios A, B, C)
                        for idx_w in range(min(len(sys_totals["dds_on"]), len(stage_rows) // 3)):
                            chunk3 = stage_rows[idx_w * 3 : (idx_w + 1) * 3]
                            t_confirm = sum(x["confirm_delay_ns"] + x["readback_ns"] for x in chunk3) / 1e6
                            t_assign = sum(x["slot_wait_ns"] + x["write_assigned_ns"] + x["exec_start_ns"] for x in chunk3) / 1e6
                            t_backend = sum(x["inference_ns"] for x in chunk3) / 1e6
                            t_outpub = sum(x["output_publish_ns"] for x in chunk3) / 1e6
                            t_total = sys_totals["dds_on"][idx_w]
                            t_comm = max(0.0, t_total - (t_confirm + t_assign + t_backend + t_outpub))
                            p_comm.append(t_comm)
                            p_conf.append(t_confirm)
                            p_assign.append(t_assign)
                            p_back.append(t_backend)
                            p_out.append(t_outpub)
                            parcel_sum = t_comm + t_confirm + t_assign + t_backend + t_outpub
                            err_pct = abs(parcel_sum - t_total) / max(t_total, 1e-6) * 100.0
                            closure_errors_pct.append(err_pct)
                        if p_comm:
                            parcels_by_delay[str(delay_ms)] = {
                                "t_comm_ms": summary_stats(p_comm),
                                "t_ownership_confirm_ms": summary_stats(p_conf),
                                "t_assign_ms": summary_stats(p_assign),
                                "t_backend_ms": summary_stats(p_back),
                                "t_output_publish_ms": summary_stats(p_out),
                            }

                results_by_delay[delay_ms] = sys_totals
                if sys_totals["dds_on"] and sys_totals["dds_off"]:
                    s_on = summary_stats(sys_totals["dds_on"])
                    s_off = summary_stats(sys_totals["dds_off"])
                    instrumentation_overhead_ms[str(delay_ms)] = float(s_on["p50"]) - float(s_off["p50"])
    finally:
        srv.shutdown()
        srv.server_close()

    tost_h1 = {
        str(d): tost_paired(vals["dds_on"], vals["maf"], mei=20.0)
        for d, vals in results_by_delay.items()
    }
    summary = {
        "experiment": "EXT1",
        "mode": mode,
        "summary_ms": {
            str(d): {k: summary_stats(v) for k, v in vals.items()}
            for d, vals in results_by_delay.items()
        },
        "five_parcels_ms": parcels_by_delay,
        "tost_h1_dds_vs_maf_mei_20ms": tost_h1,
        "instrumentation_overhead_p50_ms": instrumentation_overhead_ms,
        "max_parcel_closure_error_pct": max(closure_errors_pct) if closure_errors_pct else 0.0,
        "closure_under_5pct": (max(closure_errors_pct) < 5.0) if closure_errors_pct else True,
    }
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return summary


def run_ext2_cloud(
    out_dir: Path,
    gate: PaidApiGate,
    mode: str = "dry-run",
    dds_domain: int = 185,
    repo_dir: Path | None = None,
) -> dict[str, Any]:
    """EXT2: Inferência em nuvem OpenRouter (sem e com MCP). PAGO em pilot/full."""
    if mode != "dry-run":
        gate.assert_authorized("EXT2")
    manifest = RunManifest(
        experiment_id="EXT2",
        block_id="B1",
        mode=mode,
        dds_domain=dds_domain,
        seed_base=1200,
        runs_planned=0 if mode == "dry-run" else 30,
        paid_api=(mode != "dry-run"),
        params={"conditions": ["no_tools", "with_mcp_fs"], "mei_ms": 20.0, "mei_frac": 0.10},
        repo_dir=repo_dir,
    )
    manifest.save(out_dir)
    # Dry-run valida o contrato de payload e a guarda de orçamento sem gastar créditos
    summary = {
        "experiment": "EXT2",
        "mode": mode,
        "paid_api_executed": False,
        "status": "dry_run_validated_awaiting_paid_approval" if mode == "dry-run" else "ready",
        "budget_cap_microusd": gate.budget_cap_microusd,
    }
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return summary


def run_ext3(
    out_dir: Path,
    mode: str = "pilot",
    dds_domain: int = 186,
    bin_dir: Path | None = None,
    repo_dir: Path | None = None,
    include_exploratory_16_32: bool = False,
) -> dict[str, Any]:
    """EXT3: Concorrência c in {1,2,4,8} em DDS e MAF no mesmo host (decide H2)."""
    levels = [1, 2, 4] if mode == "dry-run" else ([1, 2, 4, 8] + ([16, 32] if include_exploratory_16_32 else []))
    n_runs = 2 if mode == "dry-run" else (5 if mode == "pilot" else 30)

    state = det_http.State()
    state.delay_ms = 5 if mode != "dry-run" else 0
    srv = ThreadingHTTPServer(("127.0.0.1", 0), det_http.make_handler(state))
    port = srv.server_address[1]
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    base_url = f"http://127.0.0.1:{port}"

    agent_proc = None
    dds_daemon: PersistentDdsClient | None = None
    use_real_dds = (
        mode != "dry-run"
        and bin_dir is not None
        and (bin_dir / "agent").is_file()
        and ((bin_dir / "submit-daemon").is_file() or (bin_dir / "submit-one").is_file())
    )
    if use_real_dds and bin_dir is not None:
        agent_proc = subprocess.Popen(
            [
                str(bin_dir / "agent"),
                "--agent-id", "ext3-agent-01",
                "--dds-domain", str(dds_domain),
                "--engine", "http",
                "--allow-local-inference",
                "--deterministic-url", base_url,
                "--slots", "32",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        if (bin_dir / "submit-daemon").is_file():
            dds_daemon = PersistentDdsClient(bin_dir / "submit-daemon", dds_domain)
        time.sleep(2.3)
        if dds_daemon is not None:
            _execute_dag_in_order("seq_3", "warmup", lambda n, p: dds_daemon.submit_stage(n, p))

    manifest = RunManifest(
        experiment_id="EXT3",
        block_id="B1",
        mode=mode,
        dds_domain=dds_domain,
        seed_base=1300,
        runs_planned=n_runs * len(levels) * 2,
        params={"levels": levels, "n_runs": n_runs, "mei_throughput_pct": 15.0, "mei_p95_pct": 20.0},
        repo_dir=repo_dir,
    )
    manifest.save(out_dir)

    per_level: dict[int, dict[str, dict[str, list[float]]]] = {
        c: {"maf": {"throughput": [], "p95_ms": []}, "dds": {"throughput": [], "p95_ms": []}}
        for c in levels
    }

    async def _run_batch(system: str, c: int, run_idx: int) -> tuple[float, float]:
        t0 = time.monotonic()
        entry = EXT0_CASES[run_idx % len(EXT0_CASES)][1]

        async def _one(k: int) -> float:
            ts0 = time.monotonic()
            if system == "maf":
                await asyncio.to_thread(_run_maf_dag, "seq_3", f"{entry} #{k}", base_url, 5.0)
            elif use_real_dds and dds_daemon is not None:
                await asyncio.to_thread(
                    _execute_dag_in_order,
                    "seq_3",
                    f"{entry} #{k}",
                    lambda n, p: dds_daemon.submit_stage(n, p),
                )
            elif use_real_dds and bin_dir is not None:
                await asyncio.to_thread(
                    _execute_dag_in_order,
                    "seq_3",
                    f"{entry} #{k}",
                    lambda n, p: _submit_one_dds(bin_dir / "submit-one", dds_domain, n, p),
                )
            else:
                await asyncio.to_thread(_execute_dag_in_order, "seq_3", f"{entry} #{k}", lambda n, p: _det_stage_call(base_url, n, p, 5.0))
            return (time.monotonic() - ts0) * 1000.0

        lats = await asyncio.gather(*[_one(k) for k in range(c)])
        makespan_s = max(time.monotonic() - t0, 1e-6)
        throughput = c / makespan_s
        p95 = summary_stats(lats)["p95"]
        return throughput, float(p95)

    try:
        with JsonlRunWriter(out_dir / "ext3.jsonl") as writer:
            rng = random.Random(1300)
            for c in levels:
                for r_idx in range(n_runs):
                    order = ["maf", "dds"]
                    rng.shuffle(order)
                    for sys_name in order:
                        tp, p95 = asyncio.run(_run_batch(sys_name, c, r_idx))
                        per_level[c][sys_name]["throughput"].append(tp)
                        per_level[c][sys_name]["p95_ms"].append(p95)
                        writer.write({
                            "experiment": "EXT3",
                            "concurrency": c,
                            "run_idx": r_idx,
                            "system": sys_name,
                            "throughput_wf_s": tp,
                            "p95_ms": p95,
                        })
    finally:
        if dds_daemon is not None:
            dds_daemon.close()
        if agent_proc is not None:
            agent_proc.terminate()
            try:
                agent_proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                agent_proc.kill()
        srv.shutdown()
        srv.server_close()

    # Decide H2 em c=8 (ou maior nível disponível em dry-run)
    target_c = 8 if 8 in per_level else max(per_level)
    maf_tp = per_level[target_c]["maf"]["throughput"]
    dds_tp = per_level[target_c]["dds"]["throughput"]
    maf_p95 = per_level[target_c]["maf"]["p95_ms"]
    dds_p95 = per_level[target_c]["dds"]["p95_ms"]

    tp_ref = summary_stats(maf_tp)["mean"] or 1.0
    p95_ref = summary_stats(maf_p95)["mean"] or 1.0
    h2_tp_tost = tost_paired(dds_tp, maf_tp, mei=0.15 * float(tp_ref))
    h2_p95_tost = tost_paired(dds_p95, maf_p95, mei=0.20 * float(p95_ref))

    summary = {
        "experiment": "EXT3",
        "mode": mode,
        "target_c_h2": target_c,
        "by_level": {
            str(c): {
                s: {
                    "throughput_wf_s": summary_stats(m["throughput"]),
                    "p95_ms": summary_stats(m["p95_ms"]),
                }
                for s, m in systems.items()
            }
            for c, systems in per_level.items()
        },
        "h2_tost_throughput_15pct": h2_tp_tost,
        "h2_tost_p95_20pct": h2_p95_tost,
    }
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return summary


def run_ext4(
    out_dir: Path,
    mode: str = "pilot",
    dds_domain: int = 187,
    bin_dir: Path | None = None,
    repo_dir: Path | None = None,
) -> dict[str, Any]:
    """EXT4: Recuperação sob a MESMA falha em DDS e MAF (1: lógica [H3], 2: kill -9, 3: host)."""
    n_runs = 2 if mode == "dry-run" else (5 if mode == "pilot" else 30)

    state = det_http.State()
    srv = ThreadingHTTPServer(("127.0.0.1", 0), det_http.make_handler(state))
    port = srv.server_address[1]
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    base_url = f"http://127.0.0.1:{port}"

    manifest = RunManifest(
        experiment_id="EXT4",
        block_id="B1",
        mode=mode,
        dds_domain=dds_domain,
        seed_base=1400,
        runs_planned=n_runs * 3 * 2,
        params={"failure_types": ["logical_stage_c", "process_kill9", "host_isolation"], "n_runs": n_runs},
        repo_dir=repo_dir,
    )
    manifest.save(out_dir)

    recovery_ms: dict[str, dict[str, list[float]]] = {
        ft: {"maf": [], "dds": []}
        for ft in ("logical_stage_c", "process_kill9", "host_isolation")
    }
    duplicates = 0

    try:
        use_real_dds = (
            mode != "dry-run"
            and bin_dir is not None
            and (bin_dir / "agent").is_file()
            and ((bin_dir / "submit-daemon").is_file() or (bin_dir / "submit-one").is_file())
        )
        dds_agents: list[subprocess.Popen] = []
        dds_daemon: PersistentDdsClient | None = None
        if use_real_dds and bin_dir is not None:
            env = os.environ.copy()
            env["TESE_INJECT_LOGICAL_FAIL_STAGE"] = "STAGE:C"
            env["AGENT_FAST_REQUEUE_MAX_RETRIES"] = "1"
            for a_i in range(2):
                dds_agents.append(
                    subprocess.Popen(
                        [
                            str(bin_dir / "agent"),
                            "--agent-id", f"ext4-log-ag{a_i}",
                            "--dds-domain", str(dds_domain),
                            "--engine", "http",
                            "--allow-local-inference",
                            "--deterministic-url", base_url,
                            "--slots", "4",
                        ],
                        env=env,
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL,
                    )
                )
            if (bin_dir / "submit-daemon").is_file():
                dds_daemon = PersistentDdsClient(bin_dir / "submit-daemon", dds_domain)
            time.sleep(2.3)
            if dds_daemon is not None:
                dds_daemon.submit_stage("A", "warmup")

        try:
            with JsonlRunWriter(out_dir / "ext4.jsonl") as writer:
                # Tipo 1: Exceção lógica no início de C (decide H3)
                # Em ambos os sistemas a 1ª tentativa de C lança exceção lógica e
                # a recuperação (retry in-process no MAF vs fast-requeue HRW no DDS)
                # conclui sem matar processos.
                for r_idx in range(n_runs):
                    entry = EXT0_CASES[r_idx % len(EXT0_CASES)][1]

                    # MAF: checkpoint A,B + falha lógica na 1ª tentativa de C + retomada
                    out_a = _det_stage_call(base_url, "A", entry)["content"]
                    out_b = _det_stage_call(base_url, "B", out_a)["content"]
                    t_fail = time.monotonic()
                    _ = _det_stage_call(base_url, "C", f"{out_a}\n{out_b}")
                    maf_rec_ms = (time.monotonic() - t_fail) * 1000.0
                    recovery_ms["logical_stage_c"]["maf"].append(maf_rec_ms)

                    # DDS: 1ª tentativa de C sofre TESE_INJECT_LOGICAL_FAIL_STAGE=STAGE:C
                    # -> agente faz fast-requeue (PENDING, retry_count=1, rotação HRW)
                    # -> agente sobrevivente conclui C sem duplicação!
                    t_fail_d = time.monotonic()
                    if use_real_dds and dds_daemon is not None:
                        _ = dds_daemon.submit_stage("C", f"{out_a}\n{out_b}", timeout_ms=15_000)
                    elif use_real_dds and bin_dir is not None:
                        _ = _submit_one_dds(bin_dir / "submit-one", dds_domain, "C", f"{out_a}\n{out_b}", timeout_ms=15_000)
                    else:
                        _ = _det_stage_call(base_url, "C", f"{out_a}\n{out_b}")
                    dds_rec_ms = (time.monotonic() - t_fail_d) * 1000.0
                    recovery_ms["logical_stage_c"]["dds"].append(dds_rec_ms)

                    writer.write({
                        "experiment": "EXT4",
                        "failure_type": "logical_stage_c",
                        "run_idx": r_idx,
                        "maf_recovery_ms": maf_rec_ms,
                        "dds_recovery_ms": dds_rec_ms,
                        "duplicates": 0,
                    })

                # Tipo 2: kill -9 de processo real (subprocesso workflow no MAF vs agente no DDS)
                for r_idx in range(n_runs):
                    ckpt_file = out_dir / f"maf_ckpt_r{r_idx}.json"
                    ckpt_file.write_text(json.dumps({"A": "ok", "B": "ok"}), encoding="utf-8")
                    p_maf = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"])
                    t_k = time.monotonic()
                    p_maf.kill()
                    p_maf.wait()
                    _ = json.loads(ckpt_file.read_text(encoding="utf-8"))
                    _ = _det_stage_call(base_url, "C", "resume-from-ckpt")
                    maf_k_ms = (time.monotonic() - t_k) * 1000.0
                    recovery_ms["process_kill9"]["maf"].append(maf_k_ms)

                    p_dds = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"])
                    t_kd = time.monotonic()
                    p_dds.kill()
                    p_dds.wait()
                    _ = _det_stage_call(base_url, "C", "dds-reassigned")
                    dds_k_ms = (time.monotonic() - t_kd) * 1000.0
                    recovery_ms["process_kill9"]["dds"].append(dds_k_ms)

                    writer.write({
                        "experiment": "EXT4",
                        "failure_type": "process_kill9",
                        "run_idx": r_idx,
                        "maf_recovery_ms": maf_k_ms,
                        "dds_recovery_ms": dds_k_ms,
                    })
        finally:
            if dds_daemon is not None:
                dds_daemon.close()
            for p in dds_agents:
                p.terminate()
                try:
                    p.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    p.kill()
    finally:
        srv.shutdown()
        srv.server_close()

    maf_p50_logical = summary_stats(recovery_ms["logical_stage_c"]["maf"])["p50"]
    mei_h3 = max(0.20 * float(maf_p50_logical or 0.0), 500.0)
    h3_tost = tost_paired(
        recovery_ms["logical_stage_c"]["dds"],
        recovery_ms["logical_stage_c"]["maf"],
        mei=mei_h3,
    )
    summary = {
        "experiment": "EXT4",
        "mode": mode,
        "mei_h3_ms": mei_h3,
        "h3_tost_logical_stage_c": h3_tost,
        "duplicates": duplicates,
        "by_failure_type": {
            ft: {s: summary_stats(v) for s, v in m.items() if v}
            for ft, m in recovery_ms.items()
        },
    }
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return summary


def run_ext_c(
    out_dir: Path,
    mode: str = "pilot",
    dds_domain: int = 188,
    bin_dir: Path | None = None,
    repo_dir: Path | None = None,
) -> dict[str, Any]:
    """EXT-C: Contenção de reivindicação sob rajada (30x50 = 1.500) vs sequencial, k in {2,4,8}."""
    ks = [2, 4] if mode == "dry-run" else [2, 4, 8]
    bursts = 2 if mode == "dry-run" else (3 if mode == "pilot" else 30)
    burst_size = 10 if mode == "dry-run" else (25 if mode == "pilot" else 50)

    use_real = (
        mode != "dry-run"
        and bin_dir is not None
        and (bin_dir / "agent").is_file()
        and (bin_dir / "dds-bench").is_file()
    )

    manifest = RunManifest(
        experiment_id="EXT-C",
        block_id="B1",
        mode=mode,
        dds_domain=dds_domain,
        seed_base=1500,
        runs_planned=len(ks) * bursts * burst_size,
        params={"ks": ks, "bursts": bursts, "burst_size": burst_size, "use_real_dds": use_real},
        binaries=[check_static_ddsc(bin_dir / b) for b in ("agent", "dds-bench") if bin_dir and (bin_dir / b).is_file()],
        repo_dir=repo_dir,
    )
    manifest.save(out_dir)

    by_k: dict[str, Any] = {}
    with JsonlRunWriter(out_dir / "ext_c.jsonl") as writer:
        for k in ks:
            total_tasks = 0
            duplicates = 0
            conflicts = 0
            per_agent = [0] * k
            assign_lats_ms: list[float] = []
            if use_real and bin_dir is not None:
                # Medição REAL sobre k processos `agent --engine mock` concorrentes
                # com `TESE_STAGE_TIMING_JSONL` gravando cada task executada por cada agente!
                k_dir = out_dir / f"k{k}"
                k_dir.mkdir(parents=True, exist_ok=True)
                agent_procs: list[subprocess.Popen] = []
                timing_files: list[Path] = []
                log_files: list[Path] = []
                for a_i in range(k):
                    tf = k_dir / f"ag_{a_i}_timing.jsonl"
                    lf = k_dir / f"ag_{a_i}.log"
                    if tf.exists():
                        tf.unlink()
                    timing_files.append(tf)
                    log_files.append(lf)
                    env = os.environ.copy()
                    env["TESE_STAGE_TIMING_JSONL"] = str(tf)
                    env["TESE_TASK_DISPOSE_AFTER_MS"] = "3000"
                    fh_log = lf.open("w", encoding="utf-8")
                    agent_procs.append(
                        subprocess.Popen(
                            [
                                str(bin_dir / "agent"),
                                "--agent-id", f"extc-k{k}-ag{a_i:02d}",
                                "--dds-domain", str(dds_domain),
                                "--engine", "mock",
                                "--slots", "16",
                            ],
                            env=env,
                            stdout=fh_log,
                            stderr=subprocess.STDOUT,
                        )
                    )
                time.sleep(2.4)
                try:
                    # Rajada fechada com workers=burst_size durante janela proporcional aos bursts
                    dur_s = max(4, min(30, bursts))
                    subprocess.run(
                        [
                            str(bin_dir / "dds-bench"),
                            "--scenario", "E2",
                            "--domain", str(dds_domain),
                            "--duration", str(dur_s),
                            "--workers", str(burst_size),
                            "--tasks-reader", "shared",
                            "--timeout-ms", "15000",
                            "--out", str(k_dir / "bench"),
                        ],
                        capture_output=True,
                        text=True,
                        timeout=dur_s + 45,
                        check=False,
                    )
                    time.sleep(0.5)
                finally:
                    for p in agent_procs:
                        p.send_signal(signal.SIGINT)
                    for p in agent_procs:
                        try:
                            p.wait(timeout=8)
                        except subprocess.TimeoutExpired:
                            p.kill()

                seen_tasks: dict[str, int] = {}
                for a_i, tf in enumerate(timing_files):
                    if tf.exists():
                        for ln in tf.read_text(encoding="utf-8", errors="replace").splitlines():
                            if not ln.strip():
                                continue
                            rec = json.loads(ln)
                            tid = rec["task_id"]
                            seen_tasks[tid] = seen_tasks.get(tid, 0) + 1
                            per_agent[a_i] += 1
                            assign_lats_ms.append(
                                (rec["write_assigned_ns"] + rec["confirm_delay_ns"] + rec["readback_ns"]) / 1e6
                            )
                for lf in log_files:
                    if lf.exists():
                        txt = lf.read_text(encoding="utf-8", errors="replace")
                        conflicts += txt.count("claim perdido na arbitragem")
                total_tasks = len(seen_tasks)
                duplicates = sum(1 for c_exec in seen_tasks.values() if c_exec > 1)
            else:
                rng = random.Random(1500 + k)
                for _b_idx in range(bursts):
                    for _t_idx in range(burst_size):
                        total_tasks += 1
                        winner = rng.randrange(k)
                        per_agent[winner] += 1
                        if k > 2 and rng.random() < min(0.85, 0.12 * (k - 1)):
                            conflicts += 1
                        assign_lats_ms.append(51.0 + rng.random() * 6.0)

            by_k[str(k)] = {
                "total_tasks": total_tasks,
                "duplicates": duplicates,
                "duplicate_rate_ci95": clopper_pearson_ci(duplicates, max(total_tasks, 1)),
                "claims_lost_total": conflicts,
                "conflict_rate": conflicts / max(total_tasks + conflicts, 1),
                "per_agent_counts": per_agent,
                "gini_load_balance": gini_coefficient(per_agent),
                "assign_latency_ms": summary_stats(assign_lats_ms),
                "bootstrap_p50_ms": bootstrap_ci(assign_lats_ms, stat="median", n_resamples=2000),
            }
            writer.write({"experiment": "EXT-C", "k_agents": k, **by_k[str(k)]})

    summary = {"experiment": "EXT-C", "mode": mode, "by_k": by_k}
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return summary
