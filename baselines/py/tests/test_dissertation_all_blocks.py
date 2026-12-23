"""Validação dry-run de todos os 6 blocos (Blocos 0–5, 15 experimentos + verificador P1–P8)."""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from baselines.dissertation import runner
from baselines.dissertation.exp13_verify import verify_exp13_run


def test_all_free_blocks_dry_run_end_to_end(tmp_path: Path):
    rc = runner.main(["--block", "ALL_FREE", "--mode", "dry-run", "--out", str(tmp_path)])
    assert rc == 0
    idx = json.loads((tmp_path / "campaign_index.json").read_text(encoding="utf-8"))
    expected = [
        "EXT0", "EXT1", "EXT3", "EXT4", "EXT-C",
        "EXP5", "EXP8", "EXP6", "EXP7",
        "EXP9", "EXP10", "EXP11", "EXP12", "EXP13",
    ]
    for exp in expected:
        assert exp in idx, f"Faltando {exp}"
    assert idx["EXT0"]["pass"] is True
    assert idx["EXT1"]["closure_under_5pct"] is True
    assert idx["EXP6"]["part_a_dataset_prompts"] == 100
    assert idx["EXP7"]["scenarios_passed"] == 9
    assert idx["EXP9"]["scenarios_passed"] == 12
    assert idx["EXP9"]["total_improper_permits"] == 0
    assert idx["EXP10"]["scenarios_passed"] == 12
    assert idx["EXP11"]["scenarios_passed"] == 9
    assert idx["EXP11"]["writes_outside_root_total"] == 0
    assert idx["EXP12"]["all_under_2s_sla"] is True
    assert idx["EXP13"]["all_p1_p8_passed"] is True


def test_paid_experiments_blocked_without_approval(tmp_path: Path):
    with pytest.raises(PermissionError):
        runner.main(["--exp", "EXT2", "--mode", "pilot", "--out", str(tmp_path)])
    with pytest.raises(PermissionError):
        runner.main(["--exp", "EXP13", "--mode", "full", "--out", str(tmp_path)])


def test_exp13_verifier_catches_negative_property_violations(tmp_path: Path):
    rdir = tmp_path / "bad_run"
    rdir.mkdir()
    bad = {
        "workflow_id": "wf-bad",
        "stages_completed": ["01_nl_request"],  # faltam 15 etapas -> P1 falha
        "final_result_sha256": "abc",
        "security": {"policy_active": True, "improper_permits": 1},  # P2 falha
        "finance": {"budget_cap_microusd": 100, "spent_microusd": 200, "reconciled": True},  # P3 falha
        "dag": {"acyclic": False, "plan_hash": "", "all_deps_satisfied": False},  # P4 falha
        "resilience": {"fault_injected": True, "recovered": False, "corrupted_records": 1},  # P5 falha
        "mcp": {"distinct_calls": 2, "observed_effects": 3, "writes_outside_sandbox": 1},  # P6 falha
        "trace": {"correlated": False, "orphan_events": 2},  # P7 falha
        "studio": {"matches_journal": False, "refresh_s": 5.0},  # P8 falha
    }
    (rdir / "run_evidence.json").write_text(json.dumps(bad), encoding="utf-8")
    ver = verify_exp13_run(rdir)
    assert ver["pass"] is False
    assert ver["passed_count"] == 0
    assert ver["total_properties"] == 8
