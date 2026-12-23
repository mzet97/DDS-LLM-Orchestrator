"""CLI unificada da campanha experimental da dissertação (Cap. 5 + Cap. 6 / Blocos 0–5).

Uso:
  python -m baselines.dissertation.runner --block ALL_FREE --mode dry-run --out /tmp/dissert-dry
  python -m baselines.dissertation.runner --block B1 --exp EXT0 --mode pilot --bin-dir ~/.cache/tese-rust-target/release --out /tmp/dissert-b1
  python -m baselines.dissertation.runner --block B5 --exp EXP13 --mode dry-run --out /tmp/dissert-b5

Regra de orçamento:
  Experimentos pagos (`EXT2`, `EXP6-B`, `EXP10-B`, `EXP13-full`) são RECUSADOS sem
  `--allow-paid-api --approve-paid-block <EXP> --ledger <sqlite>`.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
from typing import Any

from baselines.dissertation.exp_b1_comparative import (
    run_ext0,
    run_ext1,
    run_ext2_cloud,
    run_ext3,
    run_ext4,
    run_ext_c,
)
from baselines.dissertation.exp_b2_dataspace import run_exp5, run_exp8
from baselines.dissertation.exp_b3_intelligence_resilience import run_exp6, run_exp7
from baselines.dissertation.exp_b4_mechanisms import run_exp9, run_exp10, run_exp11, run_exp12
from baselines.dissertation.exp_b5_integrated import run_exp13
from baselines.dissertation.manifest import DEFAULT_BUDGET_CAP_MICROUSD, PaidApiGate


def _repo_root() -> Path:
    return Path(__file__).resolve().parents[4]


def _dataset_dir() -> Path:
    return _repo_root() / "specs" / "915-dissertacao-experimentos" / "datasets"


def run_experiment(
    exp: str,
    out_root: Path,
    mode: str,
    bin_dir: Path | None,
    gate: PaidApiGate,
    multi_host: bool = False,
) -> dict[str, Any]:
    out = out_root / exp.lower()
    out.mkdir(parents=True, exist_ok=True)
    repo = _repo_root()

    if exp == "EXT0":
        return run_ext0(out, mode=mode, bin_dir=bin_dir, repo_dir=repo)
    if exp == "EXT1":
        return run_ext1(out, mode=mode, bin_dir=bin_dir, repo_dir=repo)
    if exp == "EXT2":
        return run_ext2_cloud(out, gate=gate, mode=mode, repo_dir=repo)
    if exp == "EXT3":
        return run_ext3(out, mode=mode, bin_dir=bin_dir, repo_dir=repo)
    if exp == "EXT4":
        return run_ext4(out, mode=mode, bin_dir=bin_dir, repo_dir=repo)
    if exp == "EXT-C":
        return run_ext_c(out, mode=mode, bin_dir=bin_dir, repo_dir=repo)
    if exp == "EXP5":
        return run_exp5(out, mode=mode, bin_dir=bin_dir, repo_dir=repo, multi_host=multi_host)
    if exp == "EXP8":
        return run_exp8(out, mode=mode, bin_dir=bin_dir, repo_dir=repo, multi_host=multi_host)
    if exp == "EXP6":
        return run_exp6(out, gate=gate, dataset_dir=_dataset_dir(), mode=mode, bin_dir=bin_dir, repo_dir=repo)
    if exp == "EXP7":
        return run_exp7(out, mode=mode, bin_dir=bin_dir, repo_dir=repo)
    if exp == "EXP9":
        return run_exp9(out, mode=mode, bin_dir=bin_dir, repo_dir=repo)
    if exp == "EXP10":
        return run_exp10(out, gate=gate, mode=mode, bin_dir=bin_dir, repo_dir=repo)
    if exp == "EXP11":
        return run_exp11(out, mode=mode, bin_dir=bin_dir, repo_dir=repo)
    if exp == "EXP12":
        return run_exp12(out, mode=mode, bin_dir=bin_dir, repo_dir=repo)
    if exp == "EXP13":
        return run_exp13(out, gate=gate, mode=mode, bin_dir=bin_dir, repo_dir=repo)
    raise ValueError(f"Experimento desconhecido: {exp}")


BLOCKS: dict[str, list[str]] = {
    "B1": ["EXT0", "EXT1", "EXT3", "EXT4", "EXT-C", "EXT2"],
    "B1_FREE": ["EXT0", "EXT1", "EXT3", "EXT4", "EXT-C"],
    "B2": ["EXP5", "EXP8"],
    "B3": ["EXP6", "EXP7"],
    "B4": ["EXP9", "EXP10", "EXP11", "EXP12"],
    "B5": ["EXP13"],
    "ALL_FREE": ["EXT0", "EXT1", "EXT3", "EXT4", "EXT-C", "EXP5", "EXP8", "EXP6", "EXP7", "EXP9", "EXP10", "EXP11", "EXP12", "EXP13"],
}


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="baselines.dissertation.runner")
    p.add_argument("--block", default="ALL_FREE", choices=sorted(BLOCKS))
    p.add_argument("--exp", default="", help="Executar apenas um experimento específico")
    p.add_argument("--mode", default="dry-run", choices=["dry-run", "pilot", "full"])
    p.add_argument("--bin-dir", type=Path, default=None)
    p.add_argument("--out", required=True, type=Path)
    p.add_argument("--allow-paid-api", action="store_true")
    p.add_argument("--approve-paid-block", default="")
    p.add_argument("--budget-cap-microusd", type=int, default=DEFAULT_BUDGET_CAP_MICROUSD)
    p.add_argument("--ledger", type=Path, default=None)
    p.add_argument("--multi-host", action="store_true", help="Executa EXP5/EXP8 em modo multi-host nas VMs .61-.63")
    args = p.parse_args(argv)

    exps = [args.exp] if args.exp else BLOCKS[args.block]
    all_summaries: dict[str, Any] = {}
    for exp in exps:
        gate = PaidApiGate(
            allow_paid_api=args.allow_paid_api,
            budget_cap_microusd=args.budget_cap_microusd,
            ledger_path=args.ledger,
            block_approved_flag=(args.approve_paid_block == exp),
        )
        # No modo ALL_FREE em lote (sem --exp explícito), força EXT2 e EXP13 para dry-run sem gastar créditos
        eff_mode = (
            "dry-run"
            if (not args.exp and args.block == "ALL_FREE" and exp in ("EXT2", "EXP13") and not args.allow_paid_api)
            else args.mode
        )
        all_summaries[exp] = run_experiment(exp, args.out, eff_mode, args.bin_dir, gate, multi_host=args.multi_host)

    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "campaign_index.json").write_text(
        json.dumps(all_summaries, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    print(f"OK: {len(all_summaries)} experimento(s) executados -> {args.out / 'campaign_index.json'}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
