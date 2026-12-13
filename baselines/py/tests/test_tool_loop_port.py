"""Testes do laço de turnos com ferramentas (ToolLoopPort) — sem rede e sem gasto.

O laço roda DENTRO da porta: os braços LangGraph e MAF continuam chamando
port.acomplete e nao mudam de topologia. Os clientes de chat e de tools sao
dobles roteirizados — nenhuma chamada de rede, nenhuma inferencia paga.

Rodar: python -m pytest a partir de src/rust/baselines/py
(também coletável pelo unittest discover).
"""

from __future__ import annotations

import json
import pathlib
import sys
import tempfile
import unittest
from pathlib import Path

from baselines.ports import ToolClient, ToolLoopPort, ToolLoopTurnsExceeded

PY_ROOT = pathlib.Path(__file__).resolve().parents[1]
PROMPTS = str(PY_ROOT / "baselines" / "prompts")

DEFS = [
    {"type": "function",
     "function": {"name": "filesystem_read_file",
                  "description": "le um arquivo",
                  "parameters": {"type": "object",
                                 "properties": {"path": {"type": "string"}}}}},
    {"type": "function",
     "function": {"name": "redis_get",
                  "description": "le uma chave",
                  "parameters": {"type": "object",
                                 "properties": {"key": {"type": "string"}}}}},
]


def tc(cid: str, name: str, args: str = "{}") -> dict:
    """Tool call no formato estruturado da API de chat."""
    return {"id": cid, "type": "function",
            "function": {"name": name, "arguments": args}}


def _usage(prompt: int = 10, completion: int = 5, cost: int | None = 500,
           gen: str = "gen-1", model: str = "m/x") -> dict:
    return {"prompt_tokens": prompt, "completion_tokens": completion,
            "cost_microusd": cost, "generation_id": gen,
            "model_resolved": model}


class NudgeTest(unittest.IsolatedAsyncioTestCase):
    """Turno final vazio dispara UM turno extra sem tools (paridade Rust)."""

    async def test_turno_final_vazio_dispara_turno_extra_sem_tools(self):
        chat = FakeChat([
            ("", _usage(), []),                      # turno final vazio
            ("resposta consolidada", _usage(), []),  # turno extra (nudge)
        ])
        port = ToolLoopPort(chat, None, max_turns=4)
        content, usage = await port.acomplete(
            [{"role": "user", "content": "oi"}], "A")
        self.assertEqual(content, "resposta consolidada")
        self.assertEqual(len(chat.calls), 2)
        self.assertIsNone(chat.calls[1]["tools"], "o turno extra nao leva tools")
        last = chat.calls[1]["messages"][-1]
        self.assertEqual(last["role"], "user")
        self.assertIn("SEM chamar ferramentas", last["content"])
        self.assertEqual(usage["turns"], 2)

    async def test_turno_final_com_conteudo_nao_dispara_nudge(self):
        chat = FakeChat([("resposta", _usage(), [])])
        port = ToolLoopPort(chat, None, max_turns=4)
        content, usage = await port.acomplete(
            [{"role": "user", "content": "oi"}], "A")
        self.assertEqual(content, "resposta")
        self.assertEqual(len(chat.calls), 1)
        self.assertEqual(usage["turns"], 1)


class FakeChat:
    """Cliente de chat roteirizado: cada chamada devolve a proxima resposta.

    Respostas no formato (content, usage, tool_calls).
    """

    def __init__(self, responses: list):
        self.responses = list(responses)
        self.calls: list[dict] = []

    async def achat(self, messages, tools=None, tool_choice=None):
        self.calls.append({
            "messages": [dict(m) for m in messages],
            "tools": tools,
            "tool_choice": tool_choice,
        })
        if not self.responses:
            raise AssertionError("chat chamado alem do roteiro")
        item = self.responses.pop(0)
        if isinstance(item, Exception):
            raise item
        content, usage, tool_calls = item
        return content, usage, tool_calls

    def messages(self, index: int) -> list[dict]:
        return self.calls[index]["messages"]


class FakeTools:
    """Cliente de tools duplo: results mapeia nome -> texto ou excecao."""

    def __init__(self, defs=None, results=None):
        self.defs = list(defs if defs is not None else DEFS)
        self.results = dict(results or {})
        self.calls: list[dict] = []
        self.closed = False
        self.list_calls = 0

    async def list_tool_defs(self) -> list[dict]:
        self.list_calls += 1
        return list(self.defs)

    async def call(self, name: str, arguments: dict) -> str:
        self.calls.append({"name": name, "arguments": arguments})
        res = self.results.get(name)
        if isinstance(res, Exception):
            raise res
        return res if res is not None else f"ok:{name}"

    async def aclose(self) -> None:
        self.closed = True


class ToolLoopPortTest(unittest.IsolatedAsyncioTestCase):
    """Laço de turnos: 0, 1 e 2 tool calls, erro de tool, teto de turnos e uso."""

    # ---------- 0 tool calls ----------

    async def test_sem_tool_calls_faz_uma_chamada_so(self):
        chat = FakeChat([("resposta final", _usage(), [])])
        tools = FakeTools()
        port = ToolLoopPort(chat, tools)

        content, usage = await port.acomplete([{"role": "user", "content": "oi"}], "A")

        self.assertEqual(content, "resposta final")
        self.assertEqual(len(chat.calls), 1)
        self.assertEqual(tools.calls, [], "nenhuma tool executada")
        self.assertEqual(usage["turns"], 1)
        self.assertEqual(usage["tool_calls"], 0)
        self.assertEqual(usage["prompt_tokens"], 10)
        self.assertEqual(usage["completion_tokens"], 5)
        self.assertEqual(usage["cost_microusd"], 500)

    # ---------- 1 tool call ----------

    async def test_uma_tool_call_executa_e_correlaciona(self):
        chat = FakeChat([
            ("", _usage(), [tc("call_1", "filesystem_read_file",
                               json.dumps({"path": "a.txt"}))]),
            ("resposta final", _usage(), []),
        ])
        tools = FakeTools(results={"filesystem_read_file": "conteudo de a.txt"})
        port = ToolLoopPort(chat, tools)

        content, usage = await port.acomplete([{"role": "user", "content": "oi"}], "A")

        self.assertEqual(content, "resposta final")
        self.assertEqual(len(chat.calls), 2)
        self.assertEqual(len(tools.calls), 1)
        self.assertEqual(tools.calls[0]["name"], "filesystem_read_file")
        self.assertEqual(tools.calls[0]["arguments"], {"path": "a.txt"})

        # a 2a chamada ao modelo carrega assistant(tool_calls) + tool(resultado)
        msgs = chat.messages(1)
        assistant = [m for m in msgs if m.get("role") == "assistant"]
        tool_msgs = [m for m in msgs if m.get("role") == "tool"]
        self.assertEqual(len(assistant), 1)
        self.assertEqual(assistant[0]["tool_calls"][0]["id"], "call_1")
        self.assertEqual(assistant[0]["tool_calls"][0]["function"]["name"],
                         "filesystem_read_file")
        self.assertEqual(len(tool_msgs), 1)
        self.assertEqual(tool_msgs[0]["tool_call_id"], "call_1")
        self.assertEqual(tool_msgs[0]["content"], "conteudo de a.txt")
        # a mensagem assistant vem ANTES da mensagem tool
        self.assertLess(msgs.index(assistant[0]), msgs.index(tool_msgs[0]))

        self.assertEqual(usage["turns"], 2)
        self.assertEqual(usage["tool_calls"], 1)

    # ---------- 2 tool calls ----------

    async def test_duas_tool_calls_executam_na_ordem_e_correlacionam(self):
        chat = FakeChat([
            ("", _usage(), [tc("call_a", "filesystem_read_file",
                               '{"path": "a.txt"}'),
                            tc("call_b", "redis_get", '{"key": "k1"}')]),
            ("resposta final", _usage(), []),
        ])
        tools = FakeTools(results={"filesystem_read_file": "conteudo-a",
                                   "redis_get": "valor-k1"})
        port = ToolLoopPort(chat, tools)

        content, usage = await port.acomplete([{"role": "user", "content": "oi"}], "A")

        self.assertEqual(content, "resposta final")
        self.assertEqual([c["name"] for c in tools.calls],
                         ["filesystem_read_file", "redis_get"])
        self.assertEqual(tools.calls[0]["arguments"], {"path": "a.txt"})
        self.assertEqual(tools.calls[1]["arguments"], {"key": "k1"})

        tool_msgs = [m for m in chat.messages(1) if m.get("role") == "tool"]
        self.assertEqual([m["tool_call_id"] for m in tool_msgs],
                         ["call_a", "call_b"])
        self.assertEqual([m["content"] for m in tool_msgs],
                         ["conteudo-a", "valor-k1"])
        self.assertEqual(usage["tool_calls"], 2)
        self.assertEqual(usage["turns"], 2)

    # ---------- erro de tool ----------

    async def test_erro_de_tool_vira_mensagem_tool_e_o_laco_continua(self):
        chat = FakeChat([
            ("", _usage(), [tc("call_1", "filesystem_read_file", "{}")]),
            ("resposta final", _usage(), []),
        ])
        tools = FakeTools(results={
            "filesystem_read_file": RuntimeError("arquivo inexistente")})
        port = ToolLoopPort(chat, tools)

        content, _usage_out = await port.acomplete(
            [{"role": "user", "content": "oi"}], "A")

        self.assertEqual(content, "resposta final", "erro da tool nao aborta o laco")
        tool_msgs = [m for m in chat.messages(1) if m.get("role") == "tool"]
        self.assertEqual(len(tool_msgs), 1)
        self.assertEqual(tool_msgs[0]["tool_call_id"], "call_1")
        self.assertTrue(tool_msgs[0]["content"].startswith("ERRO:"))
        self.assertIn("arquivo inexistente", tool_msgs[0]["content"])

    # ---------- teto de turnos ----------

    async def test_teto_de_turnos_encerra_com_turno_final_sem_tools(self):
        """Teto GRACEFUL: entrega o que ja foi lido em vez de falhar."""
        chat = FakeChat([
            ("", _usage(), [tc("call_1", "redis_get", "{}")]),
            ("", _usage(), [tc("call_2", "redis_get", "{}")]),
            ("resposta com o que li", _usage(), []),  # turno final (nudge)
        ])
        tools = FakeTools()
        port = ToolLoopPort(chat, tools, max_turns=2)

        content, usage = await port.acomplete(
            [{"role": "user", "content": "oi"}], "A")

        self.assertEqual(content, "resposta com o que li")
        self.assertTrue(usage["cap_hit"])
        self.assertEqual(len(chat.calls), 3, "uma chamada extra sem tools")
        self.assertIsNone(chat.calls[2]["tools"])
        self.assertIn("SEM chamar ferramentas",
                      chat.calls[2]["messages"][-1]["content"])

    # ---------- agregacao de uso ----------

    async def test_uso_agregado_soma_tokens_custo_e_guarda_o_ultimo_turno(self):
        chat = FakeChat([
            ("", _usage(prompt=10, completion=5, cost=500, gen="gen-1"),
             [tc("call_1", "redis_get", "{}")]),
            ("final", _usage(prompt=20, completion=7, cost=250, gen="gen-2"), []),
        ])
        tools = FakeTools()
        port = ToolLoopPort(chat, tools)

        _content, usage = await port.acomplete(
            [{"role": "user", "content": "oi"}], "A")

        self.assertEqual(usage["prompt_tokens"], 30)
        self.assertEqual(usage["completion_tokens"], 12)
        self.assertEqual(usage["cost_microusd"], 750)
        self.assertEqual(usage["generation_id"], "gen-2", "generation id do ultimo turno")
        self.assertEqual(usage["model_resolved"], "m/x")
        self.assertEqual(usage["turns"], 2)
        self.assertEqual(usage["tool_calls"], 1)

    async def test_custo_desconhecido_agregado_permanece_desconhecido(self):
        chat = FakeChat([
            ("", _usage(cost=None), [tc("call_1", "redis_get", "{}")]),
            ("final", _usage(cost=500), []),
        ])
        tools = FakeTools()
        port = ToolLoopPort(chat, tools)

        _content, usage = await port.acomplete(
            [{"role": "user", "content": "oi"}], "A")

        self.assertIsNone(usage["cost_microusd"], "custo desconhecido nunca vira zero")
        self.assertEqual(usage["prompt_tokens"], 20)

    # ---------- anuncio das tools ----------

    async def test_tools_sao_anunciadas_ao_modelo_com_o_nome_mcp(self):
        chat = FakeChat([("ok", _usage(), [])])
        tools = FakeTools()
        port = ToolLoopPort(chat, tools)

        await port.acomplete([{"role": "user", "content": "oi"}], "A")

        announced = chat.calls[0]["tools"]
        self.assertEqual([d["function"]["name"] for d in announced],
                         ["filesystem_read_file", "redis_get"])

    async def test_sem_tools_disponiveis_nao_anuncia_tools(self):
        chat = FakeChat([("ok", _usage(), [])])
        tools = FakeTools(defs=[])
        port = ToolLoopPort(chat, tools)

        await port.acomplete([{"role": "user", "content": "oi"}], "A")

        self.assertIn(chat.calls[0]["tools"], (None, []))

    async def test_timing_port_registra_os_contadores_do_laco(self):
        from baselines.ports import TimingPort

        chat = FakeChat([
            ("", _usage(), [tc("call_1", "redis_get", "{}")]),
            ("final", _usage(), []),
        ])
        tools = FakeTools()
        port = TimingPort(ToolLoopPort(chat, tools))

        await port.acomplete([{"role": "user", "content": "oi"}], "A")

        rec = port.records[0]
        self.assertEqual(rec["stage"], "A")
        self.assertEqual(rec["tool_calls"], 1)
        self.assertEqual(rec["turns"], 2)
        self.assertEqual(rec["tokens_prompt"], 20)
        self.assertEqual(rec["cost_microusd"], 1000)

    async def test_aclose_fecha_o_cliente_de_tools(self):
        chat = FakeChat([])
        tools = FakeTools()
        port = ToolLoopPort(chat, tools)

        await port.aclose()

        self.assertTrue(tools.closed)


class ToolLoopArmsTest(unittest.IsolatedAsyncioTestCase):
    """Topologia dos braços: inalterada (o laço acontece dentro da porta)."""

    async def test_langgraph_usa_a_porta_sem_mudar_a_topologia(self):
        try:
            from baselines.contracts import WorkflowInput
            from baselines.systems.langgraph.seq import run_seq_langgraph
        except ImportError:  # pragma: no cover - ambiente sem langgraph
            self.skipTest("langgraph ausente no ambiente")

        chat = FakeChat([
            ("", _usage(), [tc("call_1", "redis_get", '{"key": "k"}')]),
            ("analise final", _usage(), []),
        ])
        tools = FakeTools(results={"redis_get": "v"})
        port = ToolLoopPort(chat, tools)

        wf = WorkflowInput(case_id="caso-04", workflow_id="lg-tools",
                           workload_id="seq_chain_v1")
        result = await run_seq_langgraph(wf, port, PROMPTS, "ENTRADA: x")

        self.assertEqual(result.stages[0].content, "analise final")
        self.assertEqual(len(tools.calls), 1, "o laco acontece dentro da porta")


class McpToolClientTest(unittest.IsolatedAsyncioTestCase):
    """A porta funciona com o cliente MCP REAL (servidor local; sem rede)."""

    async def asyncSetUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name) / "root"
        self.root.mkdir()
        (self.root / "hello.txt").write_bytes(b"hello world\n")
        self.cmd = [sys.executable, "-m", "baselines.mcp.server", "--root",
                    str(self.root)]

    async def asyncTearDown(self) -> None:
        self._tmp.cleanup()

    def _client(self):
        try:
            from baselines.mcp.client import McpToolClient
        except ImportError:  # pragma: no cover - pacote em movimento
            self.skipTest("pacote mcp ausente")
        return McpToolClient(self.cmd, cwd=str(PY_ROOT))

    def test_cliente_mcp_real_satisfaz_o_protocol_de_tools(self):
        client = self._client()
        self.assertIsInstance(client, ToolClient)

    async def test_laco_com_a_tool_mcp_real(self):
        client = self._client()
        chat = FakeChat([
            ("", _usage(), [tc("call_1", "filesystem_read_file",
                               '{"path": "hello.txt"}')]),
            ("final", _usage(), []),
        ])
        port = ToolLoopPort(chat, client)
        try:
            content, usage = await port.acomplete(
                [{"role": "user", "content": "le o arquivo"}], "A")
        finally:
            await port.aclose()

        self.assertEqual(content, "final")
        tool_msgs = [m for m in chat.messages(1) if m.get("role") == "tool"]
        self.assertEqual(len(tool_msgs), 1)
        self.assertEqual(tool_msgs[0]["tool_call_id"], "call_1")
        self.assertIn("hello world", tool_msgs[0]["content"])
        self.assertEqual(usage["tool_calls"], 1)
        self.assertEqual(usage["turns"], 2)


if __name__ == "__main__":
    unittest.main()
