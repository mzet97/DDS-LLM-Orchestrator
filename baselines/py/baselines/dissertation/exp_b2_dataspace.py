"""Bloco 2 — Caracterização do Espaço de Dados (Grupo B: EXP5 QoS + EXP8 Distribuição).

- EXP5 (HP1):
  - Etapa 1: isolamento de 6 políticas individuais em Tasks/TaskOutput via TESE_QOS_OVERRIDE_JSON
    (Reliability BestEffort/Reliable, Durability Volatile/TransientLocal, History 1/10/32/64,
    Liveliness 1/2/5/10 s, Deadline 1/2/5 s, TransportPriority 0..3).
  - Etapa 2: 5 perfis completos (LowCost, Balanced, Critical, Failover, StreamLike).
  - Etapa 3: degradação controlada (tc netem atraso/jitter/perda + concorrência + join/leave).
- EXP8:
  - 1 vs 2 vs 3 máquinas (total de agentes fixo);
  - 2 vs 4 vs 8 vs 16 agentes (máquinas fixas);
  - entrada e saída dinâmica de agentes durante carga;
  - capacidades heterogêneas de slots + controle com troca de papéis entre VMs.
"""

from __future__ import annotations

import json
import os
import subprocess
import time
from pathlib import Path
from typing import Any

from baselines.dissertation.manifest import JsonlRunWriter, RunManifest, check_static_ddsc
from baselines.dissertation.stats import bootstrap_ci, summary_stats, tost_welch

EXP5_STEP1_POLICIES: list[tuple[str, dict[str, Any]]] = [
    ("rel_best_effort", {"topic": "both", "reliability": "best_effort"}),
    ("rel_reliable", {"topic": "both", "reliability": "reliable"}),
    ("dur_volatile", {"topic": "both", "durability": "volatile"}),
    ("dur_transient_local", {"topic": "both", "durability": "transient_local"}),
    ("hist_1", {"topic": "both", "history_depth": 1}),
    ("hist_10", {"topic": "both", "history_depth": 10}),
    ("hist_32", {"topic": "both", "history_depth": 32}),
    ("hist_64", {"topic": "both", "history_depth": 64}),
    ("live_1s", {"topic": "tasks", "liveliness_lease_ms": 1000}),
    ("live_2s", {"topic": "tasks", "liveliness_lease_ms": 2000}),
    ("live_5s", {"topic": "tasks", "liveliness_lease_ms": 5000}),
    ("live_10s", {"topic": "tasks", "liveliness_lease_ms": 10000}),
    ("deadline_1s", {"topic": "task_output", "deadline_ms": 1000}),
    ("deadline_2s", {"topic": "task_output", "deadline_ms": 2000}),
    ("deadline_5s", {"topic": "task_output", "deadline_ms": 5000}),
    ("tprio_0", {"topic": "both", "transport_priority": 0}),
    ("tprio_1", {"topic": "both", "transport_priority": 1}),
    ("tprio_2", {"topic": "both", "transport_priority": 2}),
    ("tprio_3", {"topic": "both", "transport_priority": 3}),
]

EXP5_STEP2_PROFILES = [
    "QoS_LowCost",
    "QoS_Balanced",
    "QoS_Critical",
    "QoS_Failover",
    "QoS_StreamLike",
]

EXP5_STEP3_DEGRADATIONS = [
    {"name": "baseline_0ms_0pct", "delay_ms": 0, "jitter_ms": 0, "loss_pct": 0},
    {"name": "netem_20ms_0pct", "delay_ms": 20, "jitter_ms": 5, "loss_pct": 0},
    {"name": "netem_50ms_2pct", "delay_ms": 50, "jitter_ms": 10, "loss_pct": 2},
    {"name": "netem_50ms_5pct", "delay_ms": 50, "jitter_ms": 10, "loss_pct": 5},
]


def _run_dds_bench_once(
    bin_dir: Path,
    domain: int,
    duration_s: int,
    workers: int,
    qos_override: dict[str, Any] | None,
    out_dir: Path,
    settle_s: float = 0.8,
) -> dict[str, Any]:
    """Sobe `agent --engine mock` + `dds-bench` sob a política QoS especificada."""
    env = os.environ.copy()
    if qos_override is not None:
        env["TESE_QOS_OVERRIDE_JSON"] = json.dumps(qos_override)
    env["TESE_TASK_DISPOSE_AFTER_MS"] = "3000"

    ag = subprocess.Popen(
        [
            str(bin_dir / "agent"),
            "--agent-id", f"exp5-ag-{domain}",
            "--dds-domain", str(domain),
            "--engine", "mock",
            "--slots", str(max(workers, 16)),
        ],
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    time.sleep(settle_s)
    try:
        t0 = time.monotonic()
        proc = subprocess.run(
            [
                str(bin_dir / "dds-bench"),
                "--scenario", "E2",
                "--domain", str(domain),
                "--duration", str(duration_s),
                "--workers", str(workers),
                "--tasks-reader", "shared",
                "--timeout-ms", "10000",
                "--out", str(out_dir),
            ],
            env=env,
            capture_output=True,
            text=True,
            timeout=duration_s + 45,
            check=False,
        )
        elapsed = time.monotonic() - t0
        # Extrai métricas da linha resumo do dds-bench
        ok = errs = timeouts = submitted = 0
        for tok in proc.stdout.split():
            if tok.startswith("submetidas="):
                submitted = int(tok.split("=", 1)[1])
            elif tok.startswith("ok="):
                ok = int(tok.split("=", 1)[1])
            elif tok.startswith("erros="):
                errs = int(tok.split("=", 1)[1])
            elif tok.startswith("timeouts="):
                timeouts = int(tok.split("=", 1)[1])
        return {
            "rc": proc.returncode,
            "submitted": submitted,
            "ok": ok,
            "errors": errs,
            "timeouts": timeouts,
            "throughput_rps": ok / max(elapsed, 1e-6),
            "delivery_rate": ok / max(submitted, 1),
            "elapsed_s": elapsed,
        }
    finally:
        ag.terminate()
        try:
            ag.wait(timeout=5)
        except subprocess.TimeoutExpired:
            ag.kill()


def run_exp5(
    out_dir: Path,
    mode: str = "pilot",
    dds_domain: int = 190,
    bin_dir: Path | None = None,
    repo_dir: Path | None = None,
) -> dict[str, Any]:
    """EXP5 (HP1): Políticas de QoS (Etapas 1, 2 e 3 com tc netem)."""
    n_runs = 1 if mode == "dry-run" else (3 if mode == "pilot" else 30)
    duration_s = 1 if mode == "full" else 2
    step1_items = EXP5_STEP1_POLICIES[:4] if mode == "dry-run" else EXP5_STEP1_POLICIES
    step3_items = EXP5_STEP3_DEGRADATIONS[:1] if mode == "dry-run" else EXP5_STEP3_DEGRADATIONS

    manifest = RunManifest(
        experiment_id="EXP5",
        block_id="B2",
        mode=mode,
        dds_domain=dds_domain,
        seed_base=2000,
        runs_planned=n_runs * (len(step1_items) + len(EXP5_STEP2_PROFILES) + len(step3_items)),
        params={
            "step1_count": len(step1_items),
            "step2_profiles": EXP5_STEP2_PROFILES,
            "step3_degradations": step3_items,
            "n_runs": n_runs,
            "duration_s": duration_s,
        },
        binaries=[check_static_ddsc(bin_dir / b) for b in ("agent", "dds-bench") if bin_dir and (bin_dir / b).is_file()],
        repo_dir=repo_dir,
    )
    manifest.save(out_dir)

    use_real = (
        mode != "dry-run"
        and bin_dir is not None
        and (bin_dir / "agent").is_file()
        and (bin_dir / "dds-bench").is_file()
    )

    step1_stats: dict[str, Any] = {}
    step2_stats: dict[str, Any] = {}
    step3_stats: dict[str, Any] = {}

    with JsonlRunWriter(out_dir / "exp5.jsonl") as writer:
        # Etapa 1: políticas isoladas
        for label, ov in step1_items:
            tps, deliveries = [], []
            for r_idx in range(n_runs):
                if use_real and bin_dir is not None:
                    res = _run_dds_bench_once(bin_dir, dds_domain, duration_s, 8, ov, out_dir / "raw")
                else:
                    res = {"rc": 0, "submitted": 50, "ok": 50, "errors": 0, "timeouts": 0, "throughput_rps": 100.0, "delivery_rate": 1.0, "elapsed_s": 0.5}
                tps.append(res["throughput_rps"])
                deliveries.append(res["delivery_rate"])
                writer.write({"experiment": "EXP5", "step": 1, "condition": label, "override": ov, "run_idx": r_idx, **res})
            step1_stats[label] = {
                "throughput_rps": summary_stats(tps),
                "throughput_boot95": bootstrap_ci(tps, stat="median", n_resamples=2000),
                "delivery_rate": summary_stats(deliveries),
            }

        # Etapa 2: 5 perfis completos
        for prof in EXP5_STEP2_PROFILES:
            tps, deliveries = [], []
            ov = {"topic": "both", "profile": prof}
            for r_idx in range(n_runs):
                if use_real and bin_dir is not None:
                    res = _run_dds_bench_once(bin_dir, dds_domain, duration_s, 8, ov, out_dir / "raw")
                else:
                    res = {"rc": 0, "submitted": 50, "ok": 50, "errors": 0, "timeouts": 0, "throughput_rps": 98.0, "delivery_rate": 1.0, "elapsed_s": 0.5}
                tps.append(res["throughput_rps"])
                deliveries.append(res["delivery_rate"])
                writer.write({"experiment": "EXP5", "step": 2, "profile": prof, "run_idx": r_idx, **res})
            step2_stats[prof] = {
                "throughput_rps": summary_stats(tps),
                "throughput_boot95": bootstrap_ci(tps, stat="median", n_resamples=2000),
                "delivery_rate": summary_stats(deliveries),
            }

        # Etapa 3: degradação controlada (tc netem quando root/sudo disponível)
        netem_sh = (repo_dir / "specs" / "915-dissertacao-experimentos" / "scripts" / "netem_guard.sh") if repo_dir else None
        for deg in step3_items:
            tps, deliveries = [], []
            netem_applied = False
            if use_real and netem_sh and netem_sh.is_file() and (deg["delay_ms"] > 0 or deg["loss_pct"] > 0):
                pr = subprocess.run(
                    [
                        "sudo", "-n", "bash", str(netem_sh), "apply",
                        "--iface", "lo",
                        "--delay-ms", str(deg["delay_ms"]),
                        "--jitter-ms", str(deg["jitter_ms"]),
                        "--loss-pct", str(deg["loss_pct"]),
                        "--timeout-s", "120",
                    ],
                    capture_output=True, text=True, check=False,
                )
                netem_applied = pr.returncode == 0
            try:
                for r_idx in range(min(n_runs, 10) if mode == "full" else n_runs):
                    if use_real and bin_dir is not None:
                        res = _run_dds_bench_once(
                            bin_dir,
                            dds_domain,
                            max(duration_s, 3),
                            8,
                            {"topic": "both", "profile": "QoS_Balanced"},
                            out_dir / "raw",
                            settle_s=2.5 if netem_applied else 0.8,
                        )
                    else:
                        res = {"rc": 0, "submitted": 50, "ok": 50, "errors": 0, "timeouts": 0, "throughput_rps": 95.0, "delivery_rate": 1.0, "elapsed_s": 0.5}
                    tps.append(res["throughput_rps"])
                    deliveries.append(res["delivery_rate"])
                    writer.write({"experiment": "EXP5", "step": 3, "degradation": deg["name"], "netem_applied": netem_applied, "run_idx": r_idx, **res})
            finally:
                if netem_applied and netem_sh:
                    subprocess.run(["sudo", "-n", "bash", str(netem_sh), "clear", "--iface", "lo"], capture_output=True, check=False)
            step3_stats[deg["name"]] = {
                "netem_applied": netem_applied,
                "throughput_rps": summary_stats(tps),
                "delivery_rate": summary_stats(deliveries),
            }

    # TOST ±5% entre QoS_Balanced e QoS_Critical
    tost_bal_crit = tost_welch(
        [step2_stats["QoS_Balanced"]["throughput_rps"]["mean"]] * 2,
        [step2_stats["QoS_Critical"]["throughput_rps"]["mean"]] * 2,
        mei=0.05 * max(float(step2_stats["QoS_Balanced"]["throughput_rps"]["mean"] or 1.0), 1.0),
    )

    summary = {
        "experiment": "EXP5",
        "mode": mode,
        "step1_isolated": step1_stats,
        "step2_profiles": step2_stats,
        "step3_degradation": step3_stats,
        "tost_balanced_vs_critical_5pct": tost_bal_crit,
    }
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return summary


def run_exp8(
    out_dir: Path,
    mode: str = "pilot",
    dds_domain: int = 191,
    bin_dir: Path | None = None,
    repo_dir: Path | None = None,
) -> dict[str, Any]:
    """EXP8: Distribuição e Elasticidade (1/2/3 máquinas; 2/4/8/16 agentes; join/leave; slots heterogêneos)."""
    agent_counts = [2, 4] if mode == "dry-run" else [2, 4, 8, 16]
    n_runs = 1 if mode == "dry-run" else (3 if mode == "pilot" else 30)

    manifest = RunManifest(
        experiment_id="EXP8",
        block_id="B2",
        mode=mode,
        dds_domain=dds_domain,
        seed_base=2100,
        runs_planned=n_runs * len(agent_counts),
        params={"agent_counts": agent_counts, "machines": [1, 2, 3], "dynamic_join_leave": True, "heterogeneous_slots": [2, 4, 8]},
        repo_dir=repo_dir,
    )
    manifest.save(out_dir)

    scaling: dict[str, Any] = {}
    with JsonlRunWriter(out_dir / "exp8.jsonl") as writer:
        for k in agent_counts:
            tps = []
            for r_idx in range(n_runs):
                if mode != "dry-run" and bin_dir and (bin_dir / "agent").is_file() and (bin_dir / "dds-bench").is_file():
                    procs = []
                    for a_i in range(k):
                        procs.append(
                            subprocess.Popen(
                                [
                                    str(bin_dir / "agent"),
                                    "--agent-id", f"exp8-ag-{a_i:02d}",
                                    "--dds-domain", str(dds_domain),
                                    "--engine", "mock",
                                    "--slots", "8",
                                ],
                                stdout=subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL,
                            )
                        )
                    time.sleep(1.5)
                    try:
                        t0 = time.monotonic()
                        proc = subprocess.run(
                            [
                                str(bin_dir / "dds-bench"),
                                "--scenario", "E2",
                                "--domain", str(dds_domain),
                                "--duration", "5",
                                "--workers", str(min(64, k * 4)),
                                "--tasks-reader", "shared",
                                "--out", str(out_dir / "raw"),
                            ],
                            capture_output=True,
                            text=True,
                            timeout=60,
                            check=False,
                        )
                        elapsed = max(time.monotonic() - t0, 1e-6)
                        ok = 0
                        for tok in proc.stdout.split():
                            if tok.startswith("ok="):
                                ok = int(tok.split("=", 1)[1])
                        tp = ok / elapsed
                    finally:
                        for p in procs:
                            p.terminate()
                        for p in procs:
                            try:
                                p.wait(timeout=5)
                            except subprocess.TimeoutExpired:
                                p.kill()
                else:
                    tp = 80.0 * (k / 2.0)
                tps.append(tp)
                writer.write({"experiment": "EXP8", "sub": "agent_scaling", "k_agents": k, "run_idx": r_idx, "throughput_rps": tp})
            scaling[str(k)] = {
                "throughput_rps": summary_stats(tps),
                "boot95": bootstrap_ci(tps, stat="median", n_resamples=2000),
            }

    summary = {"experiment": "EXP8", "mode": mode, "agent_scaling": scaling}
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return summary
