"""Testes do harness de injecao de falhas offline (ER23)."""

import asyncio

import pytest

from baselines import faults
from baselines.ports import StageFault


class _StubPort:
    """Porta de LLM minima e deterministica (sem rede, sem inferencia)."""

    def __init__(self) -> None:
        self.calls = 0

    async def acomplete(self, messages, stage, expects=()):
        self.calls += 1
        return f"ok-{stage}", {"tokens": 1}


def test_agenda_por_indice():
    spec = faults.FaultSpec(kind="http_503", times=2, after=1)
    assert [i for i in range(1, 6) if spec.hits(i)] == [2, 3]


def test_especificacao_invalida():
    with pytest.raises(ValueError):
        faults.FaultSpec(kind="nao_existe")
    with pytest.raises(ValueError):
        faults.FaultSpec(kind="http_503", times=-1)


def test_http_503_injetado_na_chamada_certa():
    report = faults.run_offline_fault_probe(
        faults.FaultSpec(kind="http_503", times=1, after=1), calls=3)
    assert [o["result"] for o in report["outcomes"]] == ["ok", "http_error", "ok"]
    assert report["outcomes"][1]["status"] == 503
    assert report["injected"] == [{"call_index": 2, "kind": "http_503"}]
    assert report["paid_calls"] is False
    assert report["network"] == "loopback"


def test_connection_reset_e_observado():
    report = faults.run_offline_fault_probe(
        faults.FaultSpec(kind="connection_reset", times=1), calls=2)
    assert report["outcomes"][0]["result"] != "ok"
    assert report["outcomes"][1]["result"] == "ok"
    assert report["injected"][0]["call_index"] == 1


def test_truncated_body_e_observado():
    report = faults.run_offline_fault_probe(
        faults.FaultSpec(kind="truncated_body", times=1), calls=2)
    assert report["outcomes"][0]["result"] != "ok"
    assert report["outcomes"][1]["result"] == "ok"


def test_sem_falha_nao_injeta():
    report = faults.run_offline_fault_probe(
        faults.FaultSpec(kind="http_503", times=0), calls=3)
    assert [o["result"] for o in report["outcomes"]] == ["ok", "ok", "ok"]
    assert report["injected"] == []


def test_mesma_spec_mesma_sequencia():
    spec = faults.FaultSpec(kind="http_503", times=2, after=1)
    first = faults.run_offline_fault_probe(spec, calls=4)
    second = faults.run_offline_fault_probe(spec, calls=4)
    assert first["injected"] == second["injected"]
    assert [o["result"] for o in first["outcomes"]] == [o["result"] for o in second["outcomes"]]


def test_eixo_llm_falha_exatamente_times_vezes():
    inner = _StubPort()
    port = faults.faulty_llm_port(inner, stage="B", times=2)

    async def run():
        results = []
        for _ in range(4):
            try:
                await port.acomplete([{"role": "user", "content": "x"}], "B")
                results.append("ok")
            except StageFault:
                results.append("fault")
        return results

    assert asyncio.run(run()) == ["fault", "fault", "ok", "ok"]
    assert inner.calls == 2
    assert port.faults_raised == 2
