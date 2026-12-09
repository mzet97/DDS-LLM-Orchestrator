#!/usr/bin/env python3
"""Smoke shadow DDS real (CycloneDDS loopback) para questions_revision=2 (A3).

Valida que `laya-worker --questions-revision 2` recebe `Workflow.Intent` com
`questions_revision=2`, publica `Routing.Decision` DS_OK (rev=2) e mantém
`tasks_written=0`. Suporta `--mock` (smoke estrutural) ou `--backend unsloth`
com `--checkpoint-path` + `--checkpoint-sha256` após o treino no Colab.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
from pathlib import Path

WORKER_ROOT = Path(__file__).resolve().parents[1]
LOOPBACK_XML = (
    "<CycloneDDS><Domain><General>"
    "<Interfaces><NetworkInterface address='127.0.0.1'/></Interfaces>"
    "<AllowMulticast>false</AllowMulticast>"
    "</General><Discovery><Peers><Peer address='127.0.0.1'/></Peers></Discovery>"
    "</Domain></CycloneDDS>"
)


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Smoke shadow DDS real para questions_revision=2")
    ap.add_argument("--domain", type=int, default=229)
    ap.add_argument("--count", type=int, default=2)
    ap.add_argument("--mock", action="store_true", help="Usa FakeLayaAdapter rev=2 (sem pesos)")
    ap.add_argument("--checkpoint-path", default=None)
    ap.add_argument("--checkpoint-sha256", default=None)
    ap.add_argument("--calibration-path", default=None)
    args = ap.parse_args(argv)

    env = os.environ.copy()
    env["PYTHONPATH"] = str(WORKER_ROOT / "src") + os.pathsep + str(WORKER_ROOT)
    env["CYCLONEDDS_URI"] = LOOPBACK_XML

    w_cmd = [
        sys.executable,
        "-m",
        "laya_worker",
        "--domain",
        str(args.domain),
        "--questions-revision",
        "2",
        "--max-intents",
        str(args.count),
        "--idle-timeout",
        "10",
    ]
    if args.mock or not args.checkpoint_path:
        w_cmd.append("--mock")
    else:
        w_cmd.extend(
            [
                "--backend",
                "unsloth",
                "--checkpoint-path",
                args.checkpoint_path,
                "--checkpoint-sha256",
                args.checkpoint_sha256,
            ]
        )
        if args.calibration_path:
            w_cmd.extend(["--calibration-path", args.calibration_path])

    w = subprocess.Popen(
        w_cmd,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=env,
        cwd=str(WORKER_ROOT),
    )
    time.sleep(1.5)

    p = subprocess.run(
        [
            sys.executable,
            str(WORKER_ROOT / "harness" / "py_workflow_pub.py"),
            "--domain",
            str(args.domain),
            "--only-intent",
            "--questions-revision",
            "2",
            "--count",
            str(args.count),
            "--hold-s",
            "2.0",
        ],
        capture_output=True,
        text=True,
        env=env,
        cwd=str(WORKER_ROOT),
        timeout=20,
    )
    w_out, w_err = w.communicate(timeout=20)
    print("PUB_RC:", p.returncode)
    print("PUB_OUT:", p.stdout.strip())
    if p.stderr.strip():
        print("PUB_ERR:", p.stderr.strip()[:400])
    print("WORKER_RC:", w.returncode)
    print("WORKER_OUT:", w_out.strip())
    if w_err.strip():
        print("WORKER_ERR:", w_err.strip()[:400])

    if p.returncode != 0 or w.returncode != 0:
        return 1
    data = json.loads(w_out.strip().splitlines()[-1])
    assert data["tasks_written"] == 0, data
    assert data["shadow"]["intents_seen"] == args.count, data
    assert data["shadow"]["decisions_ok"] == args.count, data
    assert data["shadow"]["decisions_error"] == 0, data
    print("SHADOW_DDS_V2_SMOKE_PASS:", json.dumps(data))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
