"""Testes offline do braço DDS no caminho ativo (sem binários, sem rede).

Cobrem o que é puro: as propostas (DAG congelado por cenário), o
workflow-request e a leitura do journal. A execução real (luna-run + agente)
é validada à parte, contra o provedor mock.
"""

from __future__ import annotations

import json
import sqlite3
import tempfile
import unittest
from pathlib import Path

from baselines.systems.assembly import load_prompt
from baselines.systems.dds_active import (ActiveConfig, attach_telemetry,
                                          build_proposal, build_request,
                                          read_agent_telemetry, read_journal)

PROMPTS = Path(__file__).resolve().parents[1] / "baselines" / "prompts"


def cfg() -> ActiveConfig:
    return ActiveConfig(luna_run_bin="luna-run", domain=79,
                        journal_root="/tmp/nao-usado", catalog="catalogo.toml")


class ProposalTest(unittest.TestCase):
    def _by_id(self, proposal: dict) -> dict:
        return {n["node_id"]: n for n in proposal["nodes"]}

    def test_seq_dag_is_a_chain_with_declared_inputs(self):
        p = build_proposal("seq", str(PROMPTS))
        self.assertEqual(p["schema_version"], "plan-proposal.v2")
        self.assertEqual(p["final_node_id"], "c")
        nodes = self._by_id(p)
        self.assertEqual(sorted(nodes), ["a", "b", "c"])
        # o compilador v2 exige node_id [a-z][a-z0-9_]{0,47}
        for node in p["nodes"]:
            self.assertRegex(node["node_id"], r"^[a-z][a-z0-9_]{0,47}$")
        self.assertEqual(nodes["a"]["depends_on"], [])
        self.assertEqual(nodes["b"]["depends_on"], ["a"])
        self.assertEqual(sorted(nodes["c"]["depends_on"]), ["a", "b"])
        # todo input de nó aponta para saída declarada de uma dependência
        for node in p["nodes"]:
            declared = {d: self._by_id(p)[d]["outputs"][0]["key"]
                        for d in node["depends_on"]}
            for ref in node["input_refs"]:
                if ref["source"] == "node":
                    self.assertIn(ref["node_id"], node["depends_on"])
                    self.assertEqual(ref["output_key"], declared[ref["node_id"]])
                else:
                    self.assertEqual(ref["source"], "user")
        # prompts são exatamente os arquivos congelados dos baselines
        self.assertEqual(nodes["a"]["instruction"],
                         load_prompt(str(PROMPTS), "seq_A_analyst_v1.txt"))
        self.assertEqual(nodes["c"]["instruction"],
                         load_prompt(str(PROMPTS), "seq_C_consolidator_v1.txt"))

    def test_forkjoin_has_independent_a_and_b(self):
        nodes = self._by_id(build_proposal("forkjoin", str(PROMPTS)))
        self.assertEqual(nodes["a"]["depends_on"], [])
        self.assertEqual(nodes["b"]["depends_on"], [])
        self.assertEqual(sorted(nodes["c"]["depends_on"]), ["a", "b"])
        self.assertEqual(nodes["a"]["instruction"],
                         load_prompt(str(PROMPTS), "fork_A_correctness_v1.txt"))
        self.assertEqual(nodes["b"]["instruction"],
                         load_prompt(str(PROMPTS), "fork_B_security_v1.txt"))

    def test_serial_orders_b_after_a_without_consuming_it(self):
        nodes = self._by_id(build_proposal("serial", str(PROMPTS)))
        self.assertEqual(nodes["b"]["depends_on"], ["a"])
        self.assertTrue(all(r["source"] == "user" for r in nodes["b"]["input_refs"]))

    def test_unknown_scenario_is_rejected(self):
        with self.assertRaises(ValueError):
            build_proposal("stream", str(PROMPTS))


class RequestTest(unittest.TestCase):
    def test_request_carries_the_directives(self):
        r = build_request("wf-1", "entrada fixa", cfg())
        self.assertEqual(r["schema_version"], "workflow-request.v1")
        self.assertEqual(r["request_id"], "wf-1")
        self.assertEqual(r["intent"], "entrada fixa")
        self.assertEqual(r["directives"]["qos_profile"], "balanced")
        self.assertEqual(r["directives"]["privacy"], "remote_allowed")
        self.assertEqual(r["attachments"], [])


class JournalTest(unittest.TestCase):
    def _db(self, dirpath: str) -> Path:
        db = Path(dirpath) / "engine.db"
        con = sqlite3.connect(db)
        con.executescript(
            """
            CREATE TABLE workflows (workflow_id TEXT PRIMARY KEY);
            CREATE TABLE plans (workflow_id TEXT, plan_revision INTEGER,
                                plan_hash TEXT, plan_json TEXT, created_ns INTEGER);
            CREATE TABLE planner_calls (workflow_id TEXT, plan_revision INTEGER,
                                        planner_id TEXT, planner_revision TEXT,
                                        planner_tokens INTEGER,
                                        microunits_reserved INTEGER,
                                        latency_ms INTEGER, cost_microusd INTEGER,
                                        generation_id TEXT, created_ns INTEGER);
            CREATE TABLE attempts (workflow_id TEXT, node_id TEXT, attempt INTEGER,
                                   task_id TEXT UNIQUE, state TEXT);
            CREATE TABLE artifacts (workflow_id TEXT, node_id TEXT, output_name TEXT,
                                    content_hash TEXT, content TEXT);
            """
        )
        con.execute("INSERT INTO workflows VALUES ('wf-1')")
        con.execute("INSERT INTO plans VALUES ('wf-1', 1, 'hash-abc', '{}', 1)")
        con.execute("INSERT INTO planner_calls VALUES ('wf-1', 1, 'mock', 'r2', 0, 1, 7, NULL, '', 1)")
        con.execute("INSERT INTO attempts VALUES ('wf-1', 'a', 1, 'laya1-a', 'done')")
        con.execute("INSERT INTO attempts VALUES ('wf-1', 'b', 1, 'laya1-b', 'done')")
        # schema real: artifacts NAO tem task_id (vem de attempts)
        con.execute("INSERT INTO artifacts VALUES ('wf-1', 'a', 'analysis', 'h-a', 'conteudo A')")
        con.execute("INSERT INTO artifacts VALUES ('wf-1', 'b', 'review', 'h-b', 'conteudo B')")
        con.commit()
        con.close()
        return db

    def test_reads_artifacts_attempts_plan_and_planner_call(self):
        with tempfile.TemporaryDirectory() as d:
            view = read_journal(self._db(d))
        self.assertEqual(view.workflow_id, "wf-1")
        self.assertEqual(view.plan_hash, "hash-abc")
        self.assertEqual(view.planner_call["latency_ms"], 7)
        self.assertIsNone(view.planner_call["cost_microusd"])
        self.assertEqual([n["step_id"] for n in view.nodes], ["A", "B"])
        self.assertEqual([n["node_id"] for n in view.nodes], ["a", "b"])
        self.assertEqual(view.nodes[0]["content"], "conteudo A")
        self.assertEqual(view.nodes[0]["content_hash"], "h-a")
        self.assertEqual(view.nodes[0]["task_id"], "laya1-a")
        self.assertEqual(view.nodes[0]["state"], "done")


class TelemetryTest(unittest.TestCase):
    def test_reads_incrementally_by_offset(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / 'tele.jsonl'
            path.write_text(
                json.dumps({'request_id': 'laya1-a#0', 'prompt_tokens': 3}) + '\n',
                encoding='utf-8')
            first, off1 = read_agent_telemetry(path, 0)
            self.assertEqual(list(first), ['laya1-a#0'])
            self.assertGreater(off1, 0)
            with open(path, 'a', encoding='utf-8') as fh:
                fh.write('lixo nao-json\n')
                fh.write(json.dumps({'request_id': 'laya1-b#1',
                                     'prompt_tokens': 5}) + '\n')
            second, off2 = read_agent_telemetry(path, off1)
            self.assertEqual(list(second), ['laya1-b#1'], 'leitura incremental')
            self.assertGreater(off2, off1)
            # arquivo ausente nao quebra
            self.assertEqual(
                read_agent_telemetry(Path(d) / 'nao-existe.jsonl', 0), ({}, 0))

    def test_correlates_node_to_telemetry_and_sums_totals(self):
        nodes = [{'step_id': 'A', 'task_id': 'laya1-a'},
                 {'step_id': 'B', 'task_id': 'laya1-b'},
                 {'step_id': 'C', 'task_id': 'laya1-c'}]
        telemetry = {
            'laya1-a#0': {'generation_id': 'gen-1', 'model_resolved': 'm',
                          'prompt_tokens': 11, 'completion_tokens': 7,
                          'cost_microusd': 500, 'ttft_ms': 4, 'total_ms': 9,
                          'itl_max_us': 1000, 'chunks': 2},
            # retry 1 do no B, custo desconhecido
            'laya1-b#1': {'generation_id': 'gen-2', 'model_resolved': 'm',
                          'prompt_tokens': 5, 'completion_tokens': 2,
                          'cost_microusd': None, 'chunks': 1},
        }
        out = attach_telemetry(nodes, telemetry)
        self.assertEqual(sorted(out['per_step']), ['A', 'B'])
        self.assertEqual(out['per_step']['A']['generation_id'], 'gen-1')
        self.assertEqual(out['per_step']['A']['tokens_prompt'], 11)
        self.assertIsNone(out['per_step']['B']['cost_microusd'])
        self.assertEqual(out['totals']['matched'], 2)
        self.assertEqual(out['totals']['tokens_prompt'], 16)
        self.assertEqual(out['totals']['tokens_completion'], 9)
        self.assertEqual(out['totals']['cost_microusd'], 500)
        self.assertFalse(out['totals']['cost_known'], 'custo ausente nao vira zero')
        # no sem telemetria fica de fora (nao inventa zero)
        self.assertNotIn('C', out['per_step'])


if __name__ == '__main__':
    unittest.main()
