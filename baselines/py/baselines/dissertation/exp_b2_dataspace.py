"""Bloco 2 — Caracterização do Espaço de Dados (Grupo B: EXP5 QoS + EXP8 Distribuição).

Suporta modo `dry-run` (offline), `pilot` (single-host ou multi-host) e `full`
(30 runs/condição multi-host nas VMs `.61`–`.63` com `tc netem` na interface
de rede real, preservando SSH e com rollback/watchdog automático).

- EXP5 (HP1):
  - Etapa 1: isolamento de 6 políticas individuais em Tasks/TaskOutput via TESE_QOS_OVERRIDE_JSON
    (Reliability BestEffort/Reliable, Durability Volatile/TransientLocal, History 1/10/32/64,
    Liveliness 1/2/5/10 s, Deadline 1/2/5 s, TransportPriority 0..3).
  - Etapa 2: 5 perfis completos (QoS_LowCost, QoS_Balanced, QoS_Critical, QoS_Failover, QoS_StreamLike).
  - Etapa 3: degradação controlada na NIC real (`tc netem`: atraso/jitter/perda, incluindo
    BestEffort vs Reliable sob 5% de perda) com contadores do kernel (`tc -s qdisc`).
- EXP8:
  - 8.1: 1 vs 2 vs 3 máquinas (total de 6 agentes fixo) + controles com troca de papéis entre VMs;
  - 8.2: 2 vs 4 vs 8 vs 16 agentes (3 máquinas fixas);
  - 8.3: entrada e saída dinâmica de agentes durante carga (join + kill -9 com monitor);
  - 8.4: capacidades heterogêneas de slots (2:4:8 nas 3 máquinas).
"""

from __future__ import annotations

import json
import os
import re
import shlex
import subprocess
import time
from collections import Counter
from pathlib import Path
from typing import Any

from baselines.dissertation.manifest import JsonlRunWriter, RunManifest, check_static_ddsc
from baselines.dissertation.stats import bootstrap_ci, gini_coefficient, summary_stats, tost_welch

EXP5_STEP1_POLICIES: list[tuple[str, str, dict[str, Any]]] = [
    ("reliability", "rel_best_effort", {"topic": "both", "reliability": "best_effort"}),
    ("reliability", "rel_reliable", {"topic": "both", "reliability": "reliable"}),
    ("durability", "dur_volatile", {"topic": "both", "durability": "volatile"}),
    ("durability", "dur_transient_local", {"topic": "both", "durability": "transient_local"}),
    ("history", "hist_1", {"topic": "both", "history_depth": 1}),
    ("history", "hist_10", {"topic": "both", "history_depth": 10}),
    ("history", "hist_32", {"topic": "both", "history_depth": 32}),
    ("history", "hist_64", {"topic": "both", "history_depth": 64}),
    ("liveliness", "live_1s", {"topic": "tasks", "liveliness_lease_ms": 1000}),
    ("liveliness", "live_2s", {"topic": "tasks", "liveliness_lease_ms": 2000}),
    ("liveliness", "live_5s", {"topic": "tasks", "liveliness_lease_ms": 5000}),
    ("liveliness", "live_10s", {"topic": "tasks", "liveliness_lease_ms": 10000}),
    ("deadline", "deadline_1s", {"topic": "task_output", "deadline_ms": 1000}),
    ("deadline", "deadline_2s", {"topic": "task_output", "deadline_ms": 2000}),
    ("deadline", "deadline_5s", {"topic": "task_output", "deadline_ms": 5000}),
    ("transport_priority", "tprio_0", {"topic": "both", "transport_priority": 0}),
    ("transport_priority", "tprio_1", {"topic": "both", "transport_priority": 1}),
    ("transport_priority", "tprio_2", {"topic": "both", "transport_priority": 2}),
    ("transport_priority", "tprio_3", {"topic": "both", "transport_priority": 3}),
]

EXP5_STEP1_REFERENCE: dict[str, str] = {
    "reliability": "rel_reliable",
    "durability": "dur_transient_local",
    "history": "hist_10",
    "liveliness": "live_5s",
    "deadline": "deadline_5s",
    "transport_priority": "tprio_0",
}

EXP5_STEP2_PROFILES = [
    "QoS_LowCost",
    "QoS_Balanced",
    "QoS_Critical",
    "QoS_Failover",
    "QoS_StreamLike",
]

EXP5_STEP3_DEGRADATIONS: list[dict[str, Any]] = [
    {"name": "baseline_0ms_0pct", "delay_ms": 0, "jitter_ms": 0, "loss_pct": 0, "override": None},
    {"name": "netem_20ms_5ms_0pct", "delay_ms": 20, "jitter_ms": 5, "loss_pct": 0, "override": None},
    {"name": "netem_50ms_10ms_2pct", "delay_ms": 50, "jitter_ms": 10, "loss_pct": 2, "override": None},
    {"name": "netem_50ms_10ms_5pct", "delay_ms": 50, "jitter_ms": 10, "loss_pct": 5, "override": None},
    {"name": "netem_50ms_10ms_5pct_best_effort", "delay_ms": 50, "jitter_ms": 10, "loss_pct": 5, "override": {"topic": "both", "reliability": "best_effort", "durability": "transient_local"}},
]

# Mapeamento padrão das interfaces físicas do cluster (.61–.63)
CLUSTER_IFACES = {
    "vm61": "enp6s18",
    "vm62": "ens18",
    "vm63": "ens18",
}


class ClusterSession:
    """Sessões SSH persistentes para orquestração multi-host limpa e rápida (.61–.63)."""

    def __init__(self, bin_dir_remote: str = "$HOME/bin-915") -> None:
        import paramiko

        self._prefix = os.environ.get("TESE_VM_PREFIX", "").strip()
        self._user = os.environ.get("TESE_VM_USER", "agent").strip()
        self._pass = os.environ.get("TESE_VM_PASS", "")
        if not self._prefix or not self._pass:
            raise RuntimeError("Defina TESE_VM_PREFIX e TESE_VM_PASS no ambiente transitório para modo multi-host")
        self.bin_dir = bin_dir_remote
        self._octets = {"vm61": "61", "vm62": "62", "vm63": "63"}
        self._clients: dict[str, Any] = {}
        for label, oct_s in self._octets.items():
            c = paramiko.SSHClient()
            c.set_missing_host_key_policy(paramiko.AutoAddPolicy())
            c.connect(f"{self._prefix}.{oct_s}", username=self._user, password=self._pass, timeout=15)
            self._clients[label] = c

    def close(self) -> None:
        for c in self._clients.values():
            try:
                c.close()
            except Exception:
                pass
        self._clients.clear()

    def exec(self, node: str, cmd: str, timeout: int = 90) -> tuple[int, str, str]:
        _, out, err = self._clients[node].exec_command(cmd, timeout=timeout)
        rc = out.channel.recv_exit_status()
        return rc, out.read().decode("utf-8", "replace"), err.read().decode("utf-8", "replace")

    def exec_sudo(self, node: str, cmd: str, timeout: int = 30) -> tuple[int, str, str]:
        """Executa comando com sudo passando a senha apenas via stdin (nunca em argv/log)."""
        c = self._clients[node]
        stdin, out, err = c.exec_command(f"sudo -S -p '' {cmd}", timeout=timeout)
        stdin.write(self._pass + "\n")
        stdin.flush()
        rc = out.channel.recv_exit_status()
        return rc, out.read().decode("utf-8", "replace"), err.read().decode("utf-8", "replace")

    def cleanup_all(self) -> None:
        pat = "bin-915/(agent|dds-bench|orchestrator)"
        for n in self._clients:
            self.exec(n, f"pkill -9 -f '{pat}' 2>/dev/null || true", timeout=15)
        time.sleep(0.15)

    def start_agents(
        self,
        specs: list[tuple[str, str, int]],
        domain: int,
        qos_override: dict[str, Any] | None = None,
        dispose_ms: int = 3000,
    ) -> None:
        """Inicia agentes em lote por nó. specs = [(node, agent_id, slots), ...]."""
        by_node: dict[str, list[tuple[str, int]]] = {}
        for node, ag_id, slots in specs:
            by_node.setdefault(node, []).append((ag_id, slots))
        env_prefix = f"TESE_TASK_DISPOSE_AFTER_MS={dispose_ms}"
        if qos_override is not None:
            env_prefix += f" TESE_QOS_OVERRIDE_JSON={shlex.quote(json.dumps(qos_override))}"
        for node, items in by_node.items():
            lines = []
            for ag_id, slots in items:
                lines.append(
                    f"nohup env {env_prefix} {self.bin_dir}/agent "
                    f"--agent-id {shlex.quote(ag_id)} --dds-domain {domain} "
                    f"--engine mock --slots {slots} >/dev/null 2>&1 </dev/null &"
                )
            lines.append("true")
            self.exec(node, "\n".join(lines), timeout=20)

    def stop_agents(self, nodes: list[str] | None = None) -> None:
        targets = nodes or list(self._clients.keys())
        for n in targets:
            self.exec(n, "pkill -TERM -f 'bin-915/agent' 2>/dev/null || true", timeout=15)
        time.sleep(0.15)
        for n in targets:
            self.exec(n, "pkill -9 -f 'bin-915/agent' 2>/dev/null || true", timeout=15)

    def apply_netem(self, node: str, delay_ms: int, jitter_ms: int, loss_pct: int, timeout_s: int = 180) -> tuple[bool, str]:
        iface = CLUSTER_IFACES[node]
        cmd = (
            f"bash /home/{self._user}/bin-915/netem_guard.sh apply "
            f"--iface {iface} --delay-ms {delay_ms} --jitter-ms {jitter_ms} "
            f"--loss-pct {loss_pct} --timeout-s {timeout_s}"
        )
        rc, o, e = self.exec_sudo(node, cmd, timeout=20)
        return rc == 0, (o + " " + e).strip()

    def clear_netem(self, node: str) -> None:
        iface = CLUSTER_IFACES[node]
        self.exec_sudo(node, f"bash /home/{self._user}/bin-915/netem_guard.sh clear --iface {iface}", timeout=20)

    def netem_stats(self, node: str) -> dict[str, int]:
        """Lê contadores do kernel na banda netem 30: (bytes, pkts, dropped)."""
        iface = CLUSTER_IFACES[node]
        _, o, _ = self.exec(node, f"tc -s qdisc show dev {iface}", timeout=15)
        # Busca bloco da qdisc netem 30:
        m = re.search(
            r"qdisc netem 30:.*?Sent\s+(\d+)\s+bytes\s+(\d+)\s+pkt\s+\(dropped\s+(\d+)",
            o,
            flags=re.S,
        )
        if not m:
            return {"netem_bytes": 0, "netem_pkts": 0, "netem_dropped": 0}
        return {
            "netem_bytes": int(m.group(1)),
            "netem_pkts": int(m.group(2)),
            "netem_dropped": int(m.group(3)),
        }

    def run_dds_bench(
        self,
        client_node: str,
        domain: int,
        duration_s: float,
        workers: int,
        qos_override: dict[str, Any] | None,
        timeout_ms: int = 10000,
    ) -> dict[str, Any]:
        """Executa dds-bench em `client_node`, extrai latências p50/p95 e distribuição por agente."""
        env_prefix = "TESE_TASK_DISPOSE_AFTER_MS=3000"
        if qos_override is not None:
            env_prefix += f" TESE_QOS_OVERRIDE_JSON={shlex.quote(json.dumps(qos_override))}"
        run_tag = f"/tmp/dds_bench_915_{os.getpid()}_{int(time.time()*1000)}"
        cmd = (
            f"mkdir -p {run_tag} && "
            f"env {env_prefix} {self.bin_dir}/dds-bench "
            f"--scenario E2 --domain {domain} --duration {duration_s} "
            f"--workers {workers} --tasks-reader shared --timeout-ms {timeout_ms} "
            f"--out {run_tag} ; RC=$? ; "
            f"echo '===JSONL_SUMMARY===' ; "
            f"python3 {self.bin_dir}/parse_bench.py {run_tag} ; "
            f"rm -rf {run_tag} ; exit $RC"
        )
        t0 = time.monotonic()
        rc, o, e = self.exec(client_node, cmd, timeout=int(duration_s) + 60)
        elapsed = time.monotonic() - t0
        return _parse_bench_output(rc, o, elapsed)


def _parse_bench_output(rc: int, stdout: str, elapsed: float) -> dict[str, Any]:
    parts = stdout.split("===JSONL_SUMMARY===")
    head = parts[0]
    detail: dict[str, Any] = {}
    if len(parts) > 1:
        for ln in parts[1].splitlines():
            ln = ln.strip()
            if ln.startswith("{"):
                try:
                    detail = json.loads(ln)
                except json.JSONDecodeError:
                    pass
    ok = errs = timeouts = submitted = 0
    for tok in head.split():
        if tok.startswith("submetidas="):
            submitted = int(tok.split("=", 1)[1])
        elif tok.startswith("ok="):
            ok = int(tok.split("=", 1)[1])
        elif tok.startswith("erros="):
            errs = int(tok.split("=", 1)[1])
        elif tok.startswith("timeouts="):
            timeouts = int(tok.split("=", 1)[1])
    by_agent: dict[str, int] = detail.get("by_agent", {})
    gini = gini_coefficient([float(v) for v in by_agent.values()]) if len(by_agent) >= 2 else 0.0
    return {
        "rc": rc,
        "submitted": submitted,
        "ok": ok,
        "errors": errs,
        "timeouts": timeouts,
        "throughput_rps": ok / max(elapsed, 1e-6),
        "delivery_rate": ok / max(submitted, 1),
        "elapsed_s": elapsed,
        "measured_n": detail.get("measured_n", submitted),
        "measured_ok": detail.get("measured_ok", ok),
        "p50_ms": float(detail.get("p50_ms", 0.0)),
        "p95_ms": float(detail.get("p95_ms", 0.0)),
        "p99_ms": float(detail.get("p99_ms", 0.0)),
        "queue_p50_ms": float(detail.get("queue_p50_ms", 0.0)),
        "retried": int(detail.get("retried", 0)),
        "by_agent": by_agent,
        "agent_gini": gini,
    }


def _run_dds_bench_once_local(
    bin_dir: Path,
    domain: int,
    duration_s: float,
    workers: int,
    qos_override: dict[str, Any] | None,
    out_dir: Path,
    settle_s: float = 0.8,
) -> dict[str, Any]:
    """Sobe `agent --engine mock` + `dds-bench` localmente (modo piloto single-host)."""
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
            timeout=int(duration_s) + 45,
            check=False,
        )
        elapsed = time.monotonic() - t0
        return _parse_bench_output(proc.returncode, proc.stdout, elapsed)
    finally:
        ag.terminate()
        try:
            ag.wait(timeout=5)
        except subprocess.TimeoutExpired:
            ag.kill()


def _hp1_classify(values: list[float], ref_values: list[float]) -> dict[str, Any]:
    """Classifica HP1 (§6.7.1): efeito observável (IC95 exclui 0) vs sem efeito (TOST ±5%)."""
    ref_mean = float(summary_stats(ref_values)["mean"] or 1.0)
    diffs = [a - b for a, b in zip(values, ref_values)]
    boot_diff = bootstrap_ci(diffs, stat="mean", n_resamples=4000, seed=915)
    tost = tost_welch(values, ref_values, mei=max(0.05 * abs(ref_mean), 1e-6))
    ci_lo, ci_hi = float(boot_diff["ci_low"]), float(boot_diff["ci_high"])
    if ci_lo > 0.0 or ci_hi < 0.0:
        verdict = "efeito_observavel"
    elif tost["verdict"] == "equivalente":
        verdict = "sem_efeito_observavel"
    else:
        verdict = "inconclusivo"
    return {
        "verdict": verdict,
        "diff_mean": float(boot_diff["estimate"]),
        "diff_ci95": [ci_lo, ci_hi],
        "tost_5pct": tost,
    }


def run_exp5(
    out_dir: Path,
    mode: str = "pilot",
    dds_domain: int = 190,
    bin_dir: Path | None = None,
    repo_dir: Path | None = None,
    multi_host: bool = False,
) -> dict[str, Any]:
    """EXP5 (HP1): Políticas de QoS (Etapas 1, 2 e 3 com tc netem em NIC real quando multi_host=True)."""
    n_runs = 1 if mode == "dry-run" else (3 if mode == "pilot" else 30)
    duration_s = 1.0 if mode == "full" else 2.0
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
            "multi_host": multi_host,
            "hosts": ["vm61", "vm62", "vm63"] if multi_host else ["local"],
            "netem_iface": CLUSTER_IFACES["vm63"] if multi_host else "lo",
            "step1_count": len(step1_items),
            "step2_profiles": EXP5_STEP2_PROFILES,
            "step3_degradations": [d["name"] for d in step3_items],
            "n_runs": n_runs,
            "duration_s": duration_s,
        },
        binaries=[check_static_ddsc(bin_dir / b) for b in ("agent", "dds-bench") if bin_dir and (bin_dir / b).is_file()],
        repo_dir=repo_dir,
    )
    manifest.save(out_dir)

    use_real_local = (
        not multi_host
        and mode != "dry-run"
        and bin_dir is not None
        and (bin_dir / "agent").is_file()
        and (bin_dir / "dds-bench").is_file()
    )

    cluster: ClusterSession | None = ClusterSession() if (multi_host and mode != "dry-run") else None
    step1_raw: dict[str, dict[str, list[float]]] = {}
    step2_raw: dict[str, dict[str, list[float]]] = {}
    step1_stats: dict[str, Any] = {}
    step2_stats: dict[str, Any] = {}
    step3_stats: dict[str, Any] = {}

    try:
        if cluster is not None:
            cluster.cleanup_all()
            cluster.clear_netem("vm63")

        with JsonlRunWriter(out_dir / "exp5.jsonl") as writer:
            # Etapa 1: 6 famílias / 19 políticas isoladas
            for family, label, ov in step1_items:
                tps, delivs, p50s, p95s = [], [], [], []
                for r_idx in range(n_runs):
                    if cluster is not None:
                        cluster.start_agents(
                            [("vm61", f"exp5-61-{r_idx}", 16), ("vm62", f"exp5-62-{r_idx}", 16)],
                            dds_domain,
                            qos_override=ov,
                        )
                        time.sleep(0.85)
                        try:
                            res = cluster.run_dds_bench("vm63", dds_domain, duration_s, 8, ov)
                        finally:
                            cluster.stop_agents(["vm61", "vm62"])
                    elif use_real_local and bin_dir is not None:
                        res = _run_dds_bench_once_local(bin_dir, dds_domain, duration_s, 8, ov, out_dir / "raw")
                    else:
                        res = {
                            "rc": 0, "submitted": 50, "ok": 50, "errors": 0, "timeouts": 0,
                            "throughput_rps": 100.0, "delivery_rate": 1.0, "elapsed_s": 0.5,
                            "p50_ms": 50.0, "p95_ms": 60.0, "p99_ms": 65.0, "queue_p50_ms": 50.0,
                            "retried": 0, "by_agent": {}, "agent_gini": 0.0,
                        }
                    tps.append(res["throughput_rps"])
                    delivs.append(res["delivery_rate"])
                    p50s.append(res["p50_ms"])
                    p95s.append(res["p95_ms"])
                    writer.write({"experiment": "EXP5", "step": 1, "family": family, "condition": label, "override": ov, "run_idx": r_idx, **res})
                step1_raw[label] = {"tp": tps, "deliv": delivs, "p50": p50s, "p95": p95s}
                step1_stats[label] = {
                    "family": family,
                    "throughput_rps": summary_stats(tps),
                    "throughput_boot95": bootstrap_ci(tps, stat="median", n_resamples=4000, seed=915),
                    "p50_ms": summary_stats(p50s),
                    "p95_ms": summary_stats(p95s),
                    "delivery_rate": summary_stats(delivs),
                }
                if multi_host:
                    print(
                        f"[EXP5 step1] {label:22s} n={len(tps)} tp_p50={step1_stats[label]['throughput_rps']['p50']:.2f} rps "
                        f"p50={step1_stats[label]['p50_ms']['p50']:.1f}ms p95={step1_stats[label]['p95_ms']['p50']:.1f}ms "
                        f"deliv={step1_stats[label]['delivery_rate']['mean']:.4f}",
                        flush=True,
                    )

            # Etapa 2: 5 perfis completos
            for prof in EXP5_STEP2_PROFILES:
                tps, delivs, p50s, p95s = [], [], [], []
                ov = {"topic": "both", "profile": prof}
                for r_idx in range(n_runs):
                    if cluster is not None:
                        cluster.start_agents(
                            [("vm61", f"exp5p-61-{r_idx}", 16), ("vm62", f"exp5p-62-{r_idx}", 16)],
                            dds_domain,
                            qos_override=ov,
                        )
                        time.sleep(0.85)
                        try:
                            res = cluster.run_dds_bench("vm63", dds_domain, duration_s, 8, ov)
                        finally:
                            cluster.stop_agents(["vm61", "vm62"])
                    elif use_real_local and bin_dir is not None:
                        res = _run_dds_bench_once_local(bin_dir, dds_domain, duration_s, 8, ov, out_dir / "raw")
                    else:
                        res = {
                            "rc": 0, "submitted": 50, "ok": 50, "errors": 0, "timeouts": 0,
                            "throughput_rps": 98.0, "delivery_rate": 1.0, "elapsed_s": 0.5,
                            "p50_ms": 51.0, "p95_ms": 62.0, "p99_ms": 68.0, "queue_p50_ms": 50.0,
                            "retried": 0, "by_agent": {}, "agent_gini": 0.0,
                        }
                    tps.append(res["throughput_rps"])
                    delivs.append(res["delivery_rate"])
                    p50s.append(res["p50_ms"])
                    p95s.append(res["p95_ms"])
                    writer.write({"experiment": "EXP5", "step": 2, "profile": prof, "run_idx": r_idx, **res})
                step2_raw[prof] = {"tp": tps, "deliv": delivs, "p50": p50s, "p95": p95s}
                step2_stats[prof] = {
                    "throughput_rps": summary_stats(tps),
                    "throughput_boot95": bootstrap_ci(tps, stat="median", n_resamples=4000, seed=915),
                    "p50_ms": summary_stats(p50s),
                    "p95_ms": summary_stats(p95s),
                    "delivery_rate": summary_stats(delivs),
                }
                if multi_host:
                    print(
                        f"[EXP5 step2] {prof:22s} n={len(tps)} tp_p50={step2_stats[prof]['throughput_rps']['p50']:.2f} rps "
                        f"p50={step2_stats[prof]['p50_ms']['p50']:.1f}ms p95={step2_stats[prof]['p95_ms']['p50']:.1f}ms "
                        f"deliv={step2_stats[prof]['delivery_rate']['mean']:.4f}",
                        flush=True,
                    )

            # Etapa 3: degradação controlada de rede na NIC real (ens18 da .63)
            for deg in step3_items:
                tps, delivs, p50s, p95s = [], [], [], []
                netem_applied = False
                kernel_before: dict[str, int] = {}
                kernel_after: dict[str, int] = {}
                if cluster is not None and (deg["delay_ms"] > 0 or deg["loss_pct"] > 0):
                    # Watchdog de 240 s cobre toda a bateria de 30 runs com folga; limpeza imediata no finally
                    netem_applied, _msg = cluster.apply_netem(
                        "vm63", deg["delay_ms"], deg["jitter_ms"], deg["loss_pct"], timeout_s=240
                    )
                    kernel_before = cluster.netem_stats("vm63")
                try:
                    for r_idx in range(n_runs):
                        if cluster is not None:
                            # Renova watchdog a cada 15 runs para impedir expiração no meio de 30 runs longos
                            if netem_applied and r_idx > 0 and r_idx % 15 == 0:
                                cluster.apply_netem("vm63", deg["delay_ms"], deg["jitter_ms"], deg["loss_pct"], timeout_s=240)
                            cluster.start_agents(
                                [("vm61", f"exp5n-61-{r_idx}", 16), ("vm62", f"exp5n-62-{r_idx}", 16)],
                                dds_domain,
                                qos_override=deg["override"],
                            )
                            time.sleep(1.1 if netem_applied else 0.85)
                            try:
                                res = cluster.run_dds_bench(
                                    "vm63",
                                    dds_domain,
                                    max(duration_s, 1.5),
                                    8,
                                    deg["override"],
                                    timeout_ms=10000,
                                )
                            finally:
                                cluster.stop_agents(["vm61", "vm62"])
                        elif use_real_local and bin_dir is not None:
                            res = _run_dds_bench_once_local(
                                bin_dir, dds_domain, max(duration_s, 2.0), 8, deg["override"], out_dir / "raw"
                            )
                        else:
                            res = {
                                "rc": 0, "submitted": 50, "ok": 50, "errors": 0, "timeouts": 0,
                                "throughput_rps": 95.0, "delivery_rate": 1.0, "elapsed_s": 0.5,
                                "p50_ms": 55.0, "p95_ms": 70.0, "p99_ms": 75.0, "queue_p50_ms": 50.0,
                                "retried": 0, "by_agent": {}, "agent_gini": 0.0,
                            }
                        tps.append(res["throughput_rps"])
                        delivs.append(res["delivery_rate"])
                        p50s.append(res["p50_ms"])
                        p95s.append(res["p95_ms"])
                        writer.write({
                            "experiment": "EXP5",
                            "step": 3,
                            "degradation": deg["name"],
                            "netem_applied": netem_applied,
                            "run_idx": r_idx,
                            **res,
                        })
                    if cluster is not None and netem_applied:
                        kernel_after = cluster.netem_stats("vm63")
                finally:
                    if cluster is not None and netem_applied:
                        cluster.clear_netem("vm63")

                step3_stats[deg["name"]] = {
                    "netem_applied": netem_applied,
                    "iface": CLUSTER_IFACES["vm63"] if multi_host else "lo",
                    "kernel_netem_stats": kernel_after,
                    "kernel_netem_before": kernel_before,
                    "throughput_rps": summary_stats(tps),
                    "throughput_boot95": bootstrap_ci(tps, stat="median", n_resamples=4000, seed=915),
                    "p50_ms": summary_stats(p50s),
                    "p95_ms": summary_stats(p95s),
                    "delivery_rate": summary_stats(delivs),
                }
                if multi_host:
                    print(
                        f"[EXP5 step3] {deg['name']:32s} n={len(tps)} tp_p50={step3_stats[deg['name']]['throughput_rps']['p50']:.2f} rps "
                        f"p50={step3_stats[deg['name']]['p50_ms']['p50']:.1f}ms deliv={step3_stats[deg['name']]['delivery_rate']['mean']:.4f} "
                        f"kernel={kernel_after}",
                        flush=True,
                    )
    finally:
        if cluster is not None:
            try:
                cluster.clear_netem("vm63")
                cluster.cleanup_all()
            finally:
                cluster.close()

    # Declarações HP1 (Etapa 1 vs referência da família; Etapa 2 vs QoS_Balanced)
    hp1_step1: dict[str, Any] = {}
    for family, label, _ in step1_items:
        ref_label = EXP5_STEP1_REFERENCE.get(family, "")
        if ref_label in step1_raw and label != ref_label and len(step1_raw[label]["tp"]) >= 2:
            hp1_step1[label] = {
                "reference": ref_label,
                "throughput_rps": _hp1_classify(step1_raw[label]["tp"], step1_raw[ref_label]["tp"]),
                "p50_ms": _hp1_classify(step1_raw[label]["p50"], step1_raw[ref_label]["p50"]),
                "p95_ms": _hp1_classify(step1_raw[label]["p95"], step1_raw[ref_label]["p95"]),
            }

    hp1_step2: dict[str, Any] = {}
    if "QoS_Balanced" in step2_raw and len(step2_raw["QoS_Balanced"]["tp"]) >= 2:
        for prof in EXP5_STEP2_PROFILES:
            if prof != "QoS_Balanced":
                hp1_step2[prof] = {
                    "reference": "QoS_Balanced",
                    "throughput_rps": _hp1_classify(step2_raw[prof]["tp"], step2_raw["QoS_Balanced"]["tp"]),
                    "p50_ms": _hp1_classify(step2_raw[prof]["p50"], step2_raw["QoS_Balanced"]["p50"]),
                }

    bal_tp = step2_raw.get("QoS_Balanced", {}).get("tp", [1.0, 1.0])
    crit_tp = step2_raw.get("QoS_Critical", {}).get("tp", [1.0, 1.0])
    if len(bal_tp) < 2:
        bal_tp = bal_tp * 2
        crit_tp = crit_tp * 2
    tost_bal_crit = tost_welch(
        bal_tp,
        crit_tp,
        mei=0.05 * max(float(summary_stats(bal_tp)["mean"] or 1.0), 1.0),
    )

    summary = {
        "experiment": "EXP5",
        "mode": mode,
        "multi_host": multi_host,
        "n_runs": n_runs,
        "step1_isolated": step1_stats,
        "step2_profiles": step2_stats,
        "step3_degradation": step3_stats,
        "hp1_declarations_step1": hp1_step1,
        "hp1_declarations_step2": hp1_step2,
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
    multi_host: bool = False,
) -> dict[str, Any]:
    """EXP8: Distribuição e Elasticidade (1/2/3 máquinas + swap; 2/4/8/16 agentes; join/leave; slots 2/4/8)."""
    agent_counts = [2, 4] if mode == "dry-run" else [2, 4, 8, 16]
    n_runs = 1 if mode == "dry-run" else (3 if mode == "pilot" else 30)

    machine_configs: list[tuple[str, int, list[tuple[str, str, int]]]] = [
        ("m1_vm63", 1, [("vm63", f"m1-63-{i}", 8) for i in range(6)]),
        ("m1_vm61_swap", 1, [("vm61", f"m1-61-{i}", 8) for i in range(6)]),
        ("m2_vm63_vm62", 2, [("vm63", f"m2-63-{i}", 8) for i in range(3)] + [("vm62", f"m2-62-{i}", 8) for i in range(3)]),
        ("m2_vm61_vm62_swap", 2, [("vm61", f"m2s-61-{i}", 8) for i in range(3)] + [("vm62", f"m2s-62-{i}", 8) for i in range(3)]),
        (
            "m3_vm61_vm62_vm63",
            3,
            [("vm61", f"m3-61-{i}", 8) for i in range(2)]
            + [("vm62", f"m3-62-{i}", 8) for i in range(2)]
            + [("vm63", f"m3-63-{i}", 8) for i in range(2)],
        ),
    ]

    manifest = RunManifest(
        experiment_id="EXP8",
        block_id="B2",
        mode=mode,
        dds_domain=dds_domain,
        seed_base=2100,
        runs_planned=n_runs * (len(agent_counts) + (len(machine_configs) + 2 if multi_host else 0)),
        params={
            "multi_host": multi_host,
            "hosts": ["vm61", "vm62", "vm63"] if multi_host else ["local"],
            "agent_counts": agent_counts,
            "machine_configs": [c[0] for c in machine_configs],
            "dynamic_join_leave": True,
            "heterogeneous_slots": [2, 4, 8],
            "n_runs": n_runs,
        },
        repo_dir=repo_dir,
    )
    manifest.save(out_dir)

    cluster: ClusterSession | None = ClusterSession() if (multi_host and mode != "dry-run") else None
    machine_scaling: dict[str, Any] = {}
    agent_scaling: dict[str, Any] = {}
    dynamic_report: dict[str, Any] = {}
    hetero_report: dict[str, Any] = {}

    try:
        if cluster is not None:
            cluster.cleanup_all()

        with JsonlRunWriter(out_dir / "exp8.jsonl") as writer:
            # 8.1 Escala de máquinas (1 vs 2 vs 3 máquinas, total fixo = 6 agentes) + role-swap
            if cluster is not None:
                for cfg_name, n_mach, specs in machine_configs:
                    tps, p50s, p95s, delivs, ginis = [], [], [], [], []
                    host_totals: Counter[str] = Counter()
                    for r_idx in range(n_runs):
                        cluster.start_agents(specs, dds_domain)
                        time.sleep(1.0)
                        try:
                            res = cluster.run_dds_bench("vm63", dds_domain, 1.5, 16, None)
                        finally:
                            cluster.stop_agents()
                        tps.append(res["throughput_rps"])
                        p50s.append(res["p50_ms"])
                        p95s.append(res["p95_ms"])
                        delivs.append(res["delivery_rate"])
                        ginis.append(res["agent_gini"])
                        for ag_id, cnt in res["by_agent"].items():
                            for h in ("61", "62", "63"):
                                if f"-{h}-" in ag_id:
                                    host_totals[f"vm{h}"] += cnt
                        writer.write({"experiment": "EXP8", "sub": "machine_scaling", "config": cfg_name, "machines": n_mach, "run_idx": r_idx, **res})
                    machine_scaling[cfg_name] = {
                        "machines": n_mach,
                        "total_agents": len(specs),
                        "throughput_rps": summary_stats(tps),
                        "boot95": bootstrap_ci(tps, stat="median", n_resamples=4000, seed=915),
                        "p50_ms": summary_stats(p50s),
                        "p95_ms": summary_stats(p95s),
                        "delivery_rate": summary_stats(delivs),
                        "agent_gini": summary_stats(ginis),
                        "host_task_counts": dict(host_totals),
                    }
                    print(
                        f"[EXP8 8.1] {cfg_name:20s} n={len(tps)} tp_p50={machine_scaling[cfg_name]['throughput_rps']['p50']:.2f} rps "
                        f"p50={machine_scaling[cfg_name]['p50_ms']['p50']:.1f}ms gini={machine_scaling[cfg_name]['agent_gini']['mean']:.3f} "
                        f"hosts={dict(host_totals)}",
                        flush=True,
                    )

            # 8.2 Escala de agentes (2, 4, 8, 16 agentes — 3 máquinas fixas em multi_host)
            nodes_rr = ["vm61", "vm62", "vm63"]
            base_k2_tp = None
            for k in agent_counts:
                tps, p50s, p95s, delivs, ginis = [], [], [], [], []
                for r_idx in range(n_runs):
                    if cluster is not None:
                        specs = [(nodes_rr[i % 3], f"exp8-k{k}-{nodes_rr[i % 3][-2:]}-{i:02d}", 8) for i in range(k)]
                        cluster.start_agents(specs, dds_domain)
                        time.sleep(1.2 if k >= 8 else 0.9)
                        try:
                            res = cluster.run_dds_bench("vm63", dds_domain, 1.5, min(64, k * 4), None)
                        finally:
                            cluster.stop_agents()
                    elif mode != "dry-run" and bin_dir and (bin_dir / "agent").is_file() and (bin_dir / "dds-bench").is_file():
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
                                    "--duration", "3",
                                    "--workers", str(min(64, k * 4)),
                                    "--tasks-reader", "shared",
                                    "--out", str(out_dir / "raw"),
                                ],
                                capture_output=True, text=True, timeout=60, check=False,
                            )
                            res = _parse_bench_output(proc.returncode, proc.stdout, max(time.monotonic() - t0, 1e-6))
                        finally:
                            for p in procs:
                                p.terminate()
                            for p in procs:
                                try:
                                    p.wait(timeout=5)
                                except subprocess.TimeoutExpired:
                                    p.kill()
                    else:
                        res = {
                            "rc": 0, "submitted": k * 20, "ok": k * 20, "errors": 0, "timeouts": 0,
                            "throughput_rps": 80.0 * (k / 2.0), "delivery_rate": 1.0, "elapsed_s": 0.5,
                            "p50_ms": 50.0, "p95_ms": 60.0, "p99_ms": 65.0, "queue_p50_ms": 50.0,
                            "retried": 0, "by_agent": {}, "agent_gini": 0.0,
                        }
                    tps.append(res["throughput_rps"])
                    p50s.append(res["p50_ms"])
                    p95s.append(res["p95_ms"])
                    delivs.append(res["delivery_rate"])
                    ginis.append(res["agent_gini"])
                    writer.write({"experiment": "EXP8", "sub": "agent_scaling", "k_agents": k, "run_idx": r_idx, **res})
                tp_med = float(summary_stats(tps)["p50"] or 1.0)
                if k == 2:
                    base_k2_tp = tp_med
                eff = (tp_med / ((k / 2.0) * base_k2_tp)) if base_k2_tp else 1.0
                agent_scaling[str(k)] = {
                    "throughput_rps": summary_stats(tps),
                    "boot95": bootstrap_ci(tps, stat="median", n_resamples=4000, seed=915),
                    "scale_efficiency_vs_k2": eff,
                    "p50_ms": summary_stats(p50s),
                    "p95_ms": summary_stats(p95s),
                    "delivery_rate": summary_stats(delivs),
                    "agent_gini": summary_stats(ginis),
                }
                if multi_host:
                    print(
                        f"[EXP8 8.2] k={k:2d} agents n={len(tps)} tp_p50={agent_scaling[str(k)]['throughput_rps']['p50']:.2f} rps "
                        f"eff={eff:.3f} p50={agent_scaling[str(k)]['p50_ms']['p50']:.1f}ms gini={agent_scaling[str(k)]['agent_gini']['mean']:.3f}",
                        flush=True,
                    )

            # 8.3 Entrada e saída dinâmica de agentes durante carga (join em 1.2s + kill -9 em 2.4s)
            if cluster is not None:
                import threading

                dyn_tps, dyn_delivs, dyn_p50s, dyn_p95s, joiner_counts = [], [], [], [], []
                for r_idx in range(n_runs):
                    # Sobe monitor orchestrator em .63 + 2 agentes em .61 + 2 em .62
                    cluster.exec(
                        "vm63",
                        f"nohup env TESE_TASK_DISPOSE_AFTER_MS=3000 {cluster.bin_dir}/orchestrator "
                        f"--dds-domain {dds_domain} --agents-stale-after-ms 3000 --registry-interval-ms 500 "
                        f">/dev/null 2>&1 </dev/null &",
                        timeout=15,
                    )
                    cluster.start_agents(
                        [
                            ("vm61", "exp8-dyn-61-0", 8),
                            ("vm61", "exp8-dyn-61-1", 8),
                            ("vm62", "exp8-dyn-62-0", 8),
                            ("vm62", "exp8-dyn-62-1", 8),
                        ],
                        dds_domain,
                    )
                    time.sleep(1.0)

                    def _churn_events() -> None:
                        time.sleep(1.2)
                        try:
                            cluster.start_agents([("vm63", "exp8-dyn-join-63", 8)], dds_domain)
                        except Exception:
                            pass
                        time.sleep(1.2)
                        try:
                            cluster.exec("vm62", "pkill -9 -f 'exp8-dyn-62-0' 2>/dev/null || true", timeout=10)
                        except Exception:
                            pass

                    th = threading.Thread(target=_churn_events, daemon=True)
                    th.start()
                    try:
                        res = cluster.run_dds_bench("vm63", dds_domain, 4.5, 12, None, timeout_ms=15000)
                    finally:
                        th.join(timeout=10)
                        cluster.cleanup_all()
                    jc = int(res["by_agent"].get("exp8-dyn-join-63", 0))
                    dyn_tps.append(res["throughput_rps"])
                    dyn_delivs.append(res["delivery_rate"])
                    dyn_p50s.append(res["p50_ms"])
                    dyn_p95s.append(res["p95_ms"])
                    joiner_counts.append(float(jc))
                    writer.write({
                        "experiment": "EXP8",
                        "sub": "dynamic_join_leave",
                        "run_idx": r_idx,
                        "joiner_tasks": jc,
                        **res,
                    })
                dynamic_report = {
                    "runs": n_runs,
                    "throughput_rps": summary_stats(dyn_tps),
                    "delivery_rate": summary_stats(dyn_delivs),
                    "p50_ms": summary_stats(dyn_p50s),
                    "p95_ms": summary_stats(dyn_p95s),
                    "joiner_tasks": summary_stats(joiner_counts),
                    "joiner_participated_runs": sum(1 for x in joiner_counts if x > 0),
                }

            # 8.4 Capacidades heterogêneas de slots (2:4:8 em .61, .62, .63)
            if cluster is not None:
                het_tps, het_delivs, s2_shares, s4_shares, s8_shares = [], [], [], [], []
                for r_idx in range(n_runs):
                    cluster.start_agents(
                        [
                            ("vm61", "exp8-het-s2", 2),
                            ("vm62", "exp8-het-s4", 4),
                            ("vm63", "exp8-het-s8", 8),
                        ],
                        dds_domain,
                    )
                    time.sleep(1.0)
                    try:
                        res = cluster.run_dds_bench("vm63", dds_domain, 2.0, 14, None)
                    finally:
                        cluster.stop_agents()
                    ba = res["by_agent"]
                    tot = max(sum(ba.values()), 1)
                    sh2 = ba.get("exp8-het-s2", 0) / tot
                    sh4 = ba.get("exp8-het-s4", 0) / tot
                    sh8 = ba.get("exp8-het-s8", 0) / tot
                    het_tps.append(res["throughput_rps"])
                    het_delivs.append(res["delivery_rate"])
                    s2_shares.append(sh2)
                    s4_shares.append(sh4)
                    s8_shares.append(sh8)
                    writer.write({
                        "experiment": "EXP8",
                        "sub": "heterogeneous_slots",
                        "run_idx": r_idx,
                        "share_s2": sh2,
                        "share_s4": sh4,
                        "share_s8": sh8,
                        **res,
                    })
                hetero_report = {
                    "runs": n_runs,
                    "expected_shares": {"s2": 2 / 14, "s4": 4 / 14, "s8": 8 / 14},
                    "observed_shares": {
                        "s2": summary_stats(s2_shares),
                        "s4": summary_stats(s4_shares),
                        "s8": summary_stats(s8_shares),
                    },
                    "throughput_rps": summary_stats(het_tps),
                    "delivery_rate": summary_stats(het_delivs),
                }
    finally:
        if cluster is not None:
            try:
                cluster.cleanup_all()
            finally:
                cluster.close()

    summary = {
        "experiment": "EXP8",
        "mode": mode,
        "multi_host": multi_host,
        "n_runs": n_runs,
        "machine_scaling": machine_scaling,
        "agent_scaling": agent_scaling,
        "dynamic_join_leave": dynamic_report,
        "heterogeneous_slots": hetero_report,
    }
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return summary
