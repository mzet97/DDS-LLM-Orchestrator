"""Testes do provider OpenRouter dos baselines (M6) — sem rede e sem gasto.

Rodar: `python -m unittest discover -s src/rust/baselines/py -t src/rust/baselines/py`
(também coletável pelo pytest).
"""

from __future__ import annotations

import json
import unittest

import httpx

from baselines.providers.openrouter import (
    OpenRouterAuthError,
    OpenRouterBudgetExceeded,
    OpenRouterClient,
    OpenRouterFallbackForbidden,
    OpenRouterLiveDisabled,
    OpenRouterPaymentError,
)

MODEL = "z-ai/glm-5.3"


def _client(handler, **kw) -> OpenRouterClient:
    return OpenRouterClient(
        MODEL,
        api_key="k",
        allow_paid=True,
        budget_microusd=kw.pop("budget_microusd", 1_000_000),
        transport=httpx.MockTransport(handler),
        **kw,
    )


def _ok_body(model: str = MODEL, cost: float | None = 0.0005) -> dict:
    usage = {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}
    if cost is not None:
        usage["cost"] = cost
    return {
        "id": "gen-1",
        "model": model,
        "choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}],
        "usage": usage,
    }


class OpenRouterProviderTest(unittest.IsolatedAsyncioTestCase):
    def test_refuses_without_opt_in_and_without_budget(self):
        with self.assertRaises(OpenRouterLiveDisabled):
            OpenRouterClient(MODEL, api_key="k", allow_paid=False, budget_microusd=1000)
        with self.assertRaises(OpenRouterLiveDisabled):
            OpenRouterClient(MODEL, api_key="k", allow_paid=True, budget_microusd=0)

    def test_refuses_without_key(self):
        import os

        old = os.environ.pop("OPENROUTER_API_KEY", None)
        try:
            with self.assertRaises(OpenRouterAuthError):
                OpenRouterClient(MODEL, allow_paid=True, budget_microusd=1000)
        finally:
            if old is not None:
                os.environ["OPENROUTER_API_KEY"] = old

    async def test_completion_reports_usage_cost_and_generation_id(self):
        async def handler(request: httpx.Request) -> httpx.Response:
            body = json.loads(request.content)
            assert body["provider"]["allow_fallbacks"] is False
            assert body["provider"]["require_parameters"] is True
            assert body["stream"] is False
            return httpx.Response(200, json=_ok_body())

        c = _client(handler)
        content, usage = await c.acomplete([{"role": "user", "content": "oi"}])
        self.assertEqual(content, "ok")
        self.assertEqual(usage["prompt_tokens"], 10)
        self.assertEqual(c.last_generation_id, "gen-1")
        self.assertEqual(c.last_model_resolved, MODEL)
        self.assertEqual(c.last_cost_microusd, 500)
        self.assertEqual(c.spent_microusd, 500)
        # o uso devolvido carrega custo/generation id/modelo por chamada
        self.assertEqual(usage["cost_microusd"], 500)
        self.assertEqual(usage["generation_id"], "gen-1")
        self.assertEqual(usage["model_resolved"], MODEL)

    async def test_absent_cost_is_unknown_and_charges_the_reservation(self):
        async def handler(request: httpx.Request) -> httpx.Response:
            return httpx.Response(200, json=_ok_body(cost=None))

        c = _client(handler, reserve_microusd_per_call=1_000)
        await c.acomplete([{"role": "user", "content": "oi"}])
        self.assertIsNone(c.last_cost_microusd, "custo ausente = desconhecido, nunca zero")
        self.assertEqual(c.spent_microusd, 1_000, "cobra a reserva integral")

    async def test_fallback_to_another_model_is_forbidden(self):
        async def handler(request: httpx.Request) -> httpx.Response:
            return httpx.Response(200, json=_ok_body(model="outro/modelo-x"))

        c = _client(handler)
        with self.assertRaises(OpenRouterFallbackForbidden):
            await c.acomplete([{"role": "user", "content": "oi"}])

    async def test_moving_alias_may_resolve_to_concrete_model(self):
        async def handler(request: httpx.Request) -> httpx.Response:
            return httpx.Response(200, json=_ok_body(model="google/gemini-4-carbon"))

        c = OpenRouterClient(
            "~google/gemini-carbon-latest",
            api_key="k",
            allow_paid=True,
            budget_microusd=1_000_000,
            transport=httpx.MockTransport(handler),
        )
        content, _ = await c.acomplete([{"role": "user", "content": "oi"}])
        self.assertEqual(content, "ok")
        self.assertEqual(c.last_model_resolved, "google/gemini-4-carbon")

    async def test_429_retries_then_succeeds(self):
        calls = {"n": 0}

        async def handler(request: httpx.Request) -> httpx.Response:
            calls["n"] += 1
            if calls["n"] == 1:
                return httpx.Response(429, json={"error": {"code": "rate_limit"}})
            return httpx.Response(200, json=_ok_body())

        c = _client(handler, max_retries=2)
        content, _ = await c.acomplete([{"role": "user", "content": "oi"}])
        self.assertEqual(content, "ok")
        self.assertEqual(calls["n"], 2)

    async def test_402_does_not_retry(self):
        calls = {"n": 0}

        async def handler(request: httpx.Request) -> httpx.Response:
            calls["n"] += 1
            return httpx.Response(402, json={"error": {"code": "insufficient_credits"}})

        c = _client(handler, max_retries=3)
        with self.assertRaises(OpenRouterPaymentError):
            await c.acomplete([{"role": "user", "content": "oi"}])
        self.assertEqual(calls["n"], 1, "crédito não retenta")

    async def test_budget_blocks_before_the_call(self):
        calls = {"n": 0}

        async def handler(request: httpx.Request) -> httpx.Response:
            calls["n"] += 1
            return httpx.Response(200, json=_ok_body())

        c = _client(handler, budget_microusd=100, reserve_microusd_per_call=1_000)
        with self.assertRaises(OpenRouterBudgetExceeded):
            await c.acomplete([{"role": "user", "content": "oi"}])
        self.assertEqual(calls["n"], 0, "bloqueia antes de abrir conexão")

    async def test_stream_yields_deltas_ttfc_and_usage(self):
        sse = (
            'data: {"id":"gen-s","model":"z-ai/glm-5.3","choices":[{"delta":{"content":"a"}}]}\n\n'
            'data: {"id":"gen-s","model":"z-ai/glm-5.3","choices":[{"delta":{"content":"b"},"finish_reason":"stop"}],'
            '"usage":{"prompt_tokens":11,"completion_tokens":7,"total_tokens":18,"cost":0.0005}}\n\n'
            "data: [DONE]\n\n"
        )

        async def handler(request: httpx.Request) -> httpx.Response:
            body = json.loads(request.content)
            assert body["stream"] is True
            assert body["stream_options"]["include_usage"] is True
            return httpx.Response(
                200,
                content=sse.encode(),
                headers={"content-type": "text/event-stream"},
            )

        c = _client(handler)
        deltas = []
        async for delta, _t in c.astream([{"role": "user", "content": "oi"}]):
            deltas.append(delta)
        self.assertEqual("".join(deltas), "ab")
        self.assertEqual(c.last_generation_id, "gen-s")
        self.assertEqual(c.last_cost_microusd, 500)


class TimingPortRecordsTest(unittest.IsolatedAsyncioTestCase):
    async def test_records_tokens_cost_and_generation_per_stage(self):
        from baselines.ports import TimingPort

        class Inner:
            async def acomplete(self, messages, stage, expects=()):
                return "ok", {"prompt_tokens": 10, "completion_tokens": 5,
                              "cost_microusd": 500, "generation_id": "gen-1",
                              "model_resolved": MODEL}

        port = TimingPort(Inner())
        content, _ = await port.acomplete([{"role": "user", "content": "oi"}], "A")
        self.assertEqual(content, "ok")
        rec = port.records[0]
        self.assertEqual(rec["stage"], "A")
        self.assertEqual(rec["tokens_prompt"], 10)
        self.assertEqual(rec["tokens_completion"], 5)
        self.assertEqual(rec["cost_microusd"], 500)
        self.assertEqual(rec["generation_id"], "gen-1")
        self.assertEqual(rec["model_resolved"], MODEL)
        self.assertIn("dur_s", rec)

    async def test_missing_usage_keeps_zero_tokens_and_unknown_cost(self):
        from baselines.ports import TimingPort

        class Inner:
            async def acomplete(self, messages, stage, expects=()):
                return "ok", {}

        port = TimingPort(Inner())
        await port.acomplete([], "B")
        rec = port.records[0]
        self.assertEqual(rec["tokens_prompt"], 0)
        self.assertEqual(rec["tokens_completion"], 0)
        self.assertIsNone(rec["cost_microusd"], "custo ausente = desconhecido")
        self.assertIsNone(rec["generation_id"])


class NullContentTest(unittest.TestCase):
    """M6: semântica comum de content nulo (igual à do cliente Rust)."""

    def test_tool_call_without_text_is_valid(self):
        body = {"choices": [{"message": {"content": None, "tool_calls": [{"id": "1"}]}}]}
        text, _ = OpenRouterClient._parse_completion(body)
        self.assertEqual(text, "")

    def test_reasoning_without_final_answer_is_valid(self):
        body = {"choices": [{"message": {"content": None, "reasoning": "pensei"}}]}
        text, _ = OpenRouterClient._parse_completion(body)
        self.assertEqual(text, "")

    def test_null_content_without_anything_is_typed_error(self):
        from baselines.providers.openrouter import OpenRouterNullContentError

        body = {"choices": [{"message": {"content": None}}]}
        with self.assertRaises(OpenRouterNullContentError):
            OpenRouterClient._parse_completion(body)


class ToolCallingTest(unittest.IsolatedAsyncioTestCase):
    """Function calling: payload com tools e resposta com tool_calls estruturadas."""

    def _tool_body(self, tool_calls, content=None, cost=0.0005, model=MODEL):
        return {
            "id": "gen-t",
            "model": model,
            "choices": [{"message": {"content": content, "tool_calls": tool_calls},
                         "finish_reason": "tool_calls"}],
            "usage": {"prompt_tokens": 11, "completion_tokens": 3,
                      "total_tokens": 14, "cost": cost},
        }

    async def test_payload_carrega_tools_e_tool_choice(self):
        captured: dict = {}

        async def handler(request: httpx.Request) -> httpx.Response:
            captured.update(json.loads(request.content))
            return httpx.Response(200, json=self._tool_body([], content="ok"))

        c = _client(handler)
        tools = [{"type": "function",
                  "function": {"name": "filesystem_read_file",
                               "description": "le um arquivo",
                               "parameters": {"type": "object",
                                              "properties": {}}}}]
        await c.achat([{"role": "user", "content": "oi"}], tools=tools,
                       tool_choice="auto")
        self.assertEqual(captured["tools"][0]["type"], "function")
        self.assertEqual(captured["tools"][0]["function"]["name"],
                         "filesystem_read_file")
        self.assertEqual(captured["tool_choice"], "auto")

    async def test_sem_tools_o_payload_nao_muda(self):
        captured: dict = {}

        async def handler(request: httpx.Request) -> httpx.Response:
            captured.update(json.loads(request.content))
            return httpx.Response(200, json=_ok_body())

        c = _client(handler)
        content, usage = await c.acomplete([{"role": "user", "content": "oi"}])
        self.assertEqual(content, "ok")
        self.assertEqual(usage["prompt_tokens"], 10)
        self.assertNotIn("tools", captured)
        self.assertNotIn("tool_choice", captured)

    async def test_achat_devolve_tool_calls_estruturadas(self):
        calls = [{"id": "call_1", "type": "function",
                  "function": {"name": "filesystem_read_file",
                               "arguments": '{"path": "a.txt"}'}}]

        async def handler(request: httpx.Request) -> httpx.Response:
            return httpx.Response(200, json=self._tool_body(calls))

        c = _client(handler)
        content, usage, tool_calls = await c.achat(
            [{"role": "user", "content": "oi"}], tools=[{"type": "function"}])
        self.assertEqual(content, "")
        self.assertEqual(len(tool_calls), 1)
        self.assertEqual(tool_calls[0]["id"], "call_1")
        self.assertEqual(tool_calls[0]["type"], "function")
        self.assertEqual(tool_calls[0]["function"]["name"], "filesystem_read_file")
        self.assertEqual(tool_calls[0]["function"]["arguments"], '{"path": "a.txt"}')
        self.assertEqual(usage["prompt_tokens"], 11)
        self.assertEqual(usage["cost_microusd"], 500)

    async def test_argumentos_em_objeto_viram_string_json(self):
        calls = [{"id": "call_1", "type": "function",
                  "function": {"name": "redis_get",
                               "arguments": {"key": "k1"}}}]

        async def handler(request: httpx.Request) -> httpx.Response:
            return httpx.Response(200, json=self._tool_body(calls))

        c = _client(handler)
        _content, _usage, tool_calls = await c.achat(
            [{"role": "user", "content": "oi"}], tools=[{"type": "function"}])
        self.assertEqual(tool_calls[0]["function"]["arguments"], '{"key":"k1"}')

    async def test_tool_call_sem_texto_nao_e_erro_de_content_nulo(self):
        calls = [{"id": "call_1", "type": "function",
                  "function": {"name": "redis_get", "arguments": "{}"}}]

        async def handler(request: httpx.Request) -> httpx.Response:
            return httpx.Response(200, json=self._tool_body(calls))

        c = _client(handler)
        content, _usage, tool_calls = await c.achat(
            [{"role": "user", "content": "oi"}], tools=[{"type": "function"}])
        self.assertEqual(content, "")
        self.assertEqual(len(tool_calls), 1)

    async def test_concurrent_calls_reserve_local_budget_before_yielding(self):
        import asyncio

        started = asyncio.Event()
        release = asyncio.Event()
        calls_sent = 0

        async def handler(request: httpx.Request) -> httpx.Response:
            nonlocal calls_sent
            calls_sent += 1
            started.set()
            await release.wait()
            return httpx.Response(200, json=_ok_body(cost=0.0001))

        c = _client(handler, budget_microusd=100, reserve_microusd_per_call=100)
        t1 = asyncio.create_task(c.acomplete([{"role": "user", "content": "a"}]))
        await started.wait()
        with self.assertRaises(OpenRouterBudgetExceeded):
            await c.acomplete([{"role": "user", "content": "b"}])
        release.set()
        await t1
        self.assertEqual(calls_sent, 1)
        self.assertEqual(c.spent_microusd, 100)


if __name__ == "__main__":
    unittest.main()
