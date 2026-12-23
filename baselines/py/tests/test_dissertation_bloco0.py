"""Testes unitários do Bloco 0 da suíte experimental da dissertação."""

from __future__ import annotations

import json
import urllib.request
from pathlib import Path

import pytest

from baselines.dissertation.manifest import (
    DEFAULT_BUDGET_CAP_MICROUSD,
    JsonlRunWriter,
    PaidApiGate,
    RunManifest,
    sanitize_host_label,
)
from baselines.dissertation.mock_openrouter import MockOpenRouterServer, MockOpenRouterState
from baselines.dissertation.stats import (
    bootstrap_ci,
    clopper_pearson_ci,
    cohens_kappa,
    format_latex_table,
    format_markdown_table,
    gini_coefficient,
    holm_bonferroni,
    summary_stats,
    tost_paired,
    tost_welch,
)


def test_tost_paired_and_welch_equivalence():
    a = [100.0 + (i % 3) * 0.5 for i in range(30)]
    b = [100.2 + (i % 3) * 0.5 for i in range(30)]
    res_p = tost_paired(a, b, mei=20.0)
    assert res_p["verdict"] == "equivalente"
    assert res_p["p_tost"] < 0.05

    c = [200.0 + i * 0.1 for i in range(30)]
    res_ne = tost_welch(c, b, mei=20.0)
    assert res_ne["verdict"] == "NAO-equivalente"


def test_bootstrap_clopper_holm_kappa_gini():
    xs = [10.0, 12.0, 11.0, 13.0, 10.5, 11.5, 12.5, 11.0, 10.8, 12.2]
    b = bootstrap_ci(xs, stat="median", n_resamples=1000, seed=42)
    assert b["ci_low"] <= b["estimate"] <= b["ci_high"]

    cp0 = clopper_pearson_ci(0, 1000)
    assert cp0["rate"] == 0.0
    assert 0.0 < cp0["ci_high"] < 0.004

    hb = holm_bonferroni([0.001, 0.04, 0.20])
    assert hb[0]["reject_h0"] is True
    assert hb[2]["reject_h0"] is False

    assert cohens_kappa(["a", "b", "a", "b"], ["a", "b", "a", "b"]) == pytest.approx(1.0)
    assert gini_coefficient([10, 10, 10, 10]) == pytest.approx(0.0)
    assert gini_coefficient([0, 0, 0, 100]) > 0.7

    s = summary_stats(xs)
    assert s["n"] == 10
    assert "| a | b |" in format_markdown_table(["a", "b"], [[1, 2]])
    assert r"\begin{table}" in format_latex_table(["a", "b"], [[1, 2]], "Cap", "tab:x")


def test_paid_api_gate_is_fail_closed(tmp_path: Path):
    with pytest.raises(PermissionError):
        PaidApiGate().assert_authorized("EXT2")
    with pytest.raises(PermissionError):
        PaidApiGate(allow_paid_api=True).assert_authorized("EXT2")
    with pytest.raises(PermissionError):
        PaidApiGate(
            allow_paid_api=True,
            block_approved_flag=True,
            budget_cap_microusd=DEFAULT_BUDGET_CAP_MICROUSD + 1,
            ledger_path=tmp_path / "ledger.db",
        ).assert_authorized("EXT2")
    # Autorizado dentro do teto
    PaidApiGate(
        allow_paid_api=True,
        block_approved_flag=True,
        budget_cap_microusd=DEFAULT_BUDGET_CAP_MICROUSD,
        ledger_path=tmp_path / "ledger.db",
    ).assert_authorized("EXT2")


def test_manifest_and_jsonl_writer(tmp_path: Path):
    assert sanitize_host_label("192.168.1.62") == "<LAN>.62"
    m = RunManifest("EXP5", "B2", "pilot", 180, 1000, 5)
    p = m.save(tmp_path)
    data = json.loads(p.read_text(encoding="utf-8"))
    assert data["experiment_id"] == "EXP5"
    with JsonlRunWriter(tmp_path / "runs.jsonl") as w:
        w.write({"run_idx": 0, "status": "ok"})
    lines = (tmp_path / "runs.jsonl").read_text(encoding="utf-8").splitlines()
    assert len(lines) == 1


def test_mock_openrouter_server_sync_and_stream():
    state = MockOpenRouterState(delay_ms=0.0, cost_usd=0.0005, stream_chunks=2)
    with MockOpenRouterServer(state) as srv:
        req = urllib.request.Request(
            f"{srv.base_url}/chat/completions",
            data=json.dumps({"model": "z-ai/glm-5.3", "messages": [{"role": "user", "content": "hi"}]}).encode(),
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=5) as resp:
            body = json.loads(resp.read().decode())
            assert body["usage"]["cost"] == pytest.approx(0.0005)

        req_s = urllib.request.Request(
            f"{srv.base_url}/chat/completions",
            data=json.dumps({"model": "z-ai/glm-5.3", "stream": True, "messages": []}).encode(),
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        with urllib.request.urlopen(req_s, timeout=5) as resp:
            raw = resp.read().decode()
            assert "[DONE]" in raw
    assert state.requests_ok == 2
