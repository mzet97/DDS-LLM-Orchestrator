"""Regressão do relatório de concurrency (dict no braço DDS, dataclass nos Python)."""

from baselines.driver import _rep_field
from baselines.scenarios.concurrency import ConcurrencyReport


def test_rep_field_aceita_dataclass_e_dict():
    rep = ConcurrencyReport(
        system="langgraph",
        concurrency=4,
        completed=4,
        failed=0,
        makespan_s=0.5,
        per_workflow_s=[0.1],
        errors=[],
    )
    assert _rep_field(rep, "completed") == 4
    assert _rep_field(rep, "failed") == 0
    assert _rep_field(rep, "makespan_s") == 0.5
    assert _rep_field(rep, "per_workflow_s") == [0.1]
    assert _rep_field(rep, "errors") == []
    assert _rep_field({"completed": 2, "failed": 1}, "completed") == 2
    assert _rep_field({"completed": 2}, "failed") is None
    assert _rep_field(rep, "nao_existe") is None
