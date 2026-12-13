"""Ledger global fail-closed no cliente OpenRouter dos baselines.

A reserva acontece ANTES de qualquer chamada de rede; sem autorizacao, sem
teto ou com incidente aberto, a chamada nao acontece. A conciliacao grava o
custo real (ou desconhecido) e os tokens da chamada.
"""

from __future__ import annotations

import os
import tempfile
import unittest

import httpx

from baselines.ledger import BudgetExceeded, Ledger, LedgerError
from baselines.providers.openrouter import OpenRouterClient

BODY_OK = {
    "id": "gen-1",
    "model": "z-ai/glm-5.3",
    "choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}],
    "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15,
              "cost": 0.0005},
}
BODY_SEM_CUSTO = {
    "id": "gen-2",
    "model": "z-ai/glm-5.3",
    "choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}],
    "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15},
}


class LedgerNoClienteTest(unittest.IsolatedAsyncioTestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.mkdtemp()
        self.path = os.path.join(self.tmp, "ledger.db")
        self.ledger = Ledger(self.path)
        self.ledger.create_campaign("camp", 10_000_000)
        self.requests: list[httpx.Request] = []

    def tearDown(self) -> None:
        self.ledger.close()

    def _client(self, body=None, status: int = 200, **kw) -> OpenRouterClient:
        def handler(request: httpx.Request) -> httpx.Response:
            self.requests.append(request)
            if status >= 400:
                return httpx.Response(status, json={"error": "falhou"})
            return httpx.Response(200, json=body or BODY_OK)

        params = dict(
            api_key="k",
            transport=httpx.MockTransport(handler),
            budget_microusd=1_000_000,
            allow_paid=True,
            max_retries=0,
            ledger=self.ledger,
            campaign_id="camp",
            ledger_profile="development",
            framework="python",
        )
        params.update(kw)
        return OpenRouterClient("z-ai/glm-5.3", **params)

    async def test_reserva_antes_e_concilia_depois_com_custo_real(self) -> None:
        self.ledger.authorize("camp", "development", 10_000_000, "teste")
        client = self._client()
        content, usage = await client.acomplete([{"role": "user", "content": "oi"}])
        self.assertEqual(content, "ok")
        self.assertEqual(usage["cost_microusd"], 500)
        st = self.ledger.status("camp")
        self.assertEqual(st["confirmed_micro_usd"], 500)
        self.assertEqual(st["outstanding_micro_usd"], 0)
        self.assertEqual(st["unknown_reservations"], 0)
        self.assertEqual(len(self.requests), 1)

    async def test_sem_autorizacao_a_chamada_nao_acontece(self) -> None:
        client = self._client()
        with self.assertRaises(LedgerError):
            await client.acomplete([{"role": "user", "content": "oi"}])
        self.assertEqual(self.requests, [], "nenhuma chamada de rede pode ter sido feita")
        st = self.ledger.status("camp")
        self.assertEqual(st["outstanding_micro_usd"], 0)

    async def test_teto_estourado_bloqueia_antes_da_rede(self) -> None:
        # teto de 100 micro-USD com reserva de 50_000 por chamada
        self.ledger.create_campaign("curta", 100)
        self.ledger.authorize("curta", "development", 100, "teste")
        client = self._client(campaign_id="curta")
        with self.assertRaises(BudgetExceeded):
            await client.acomplete([{"role": "user", "content": "oi"}])
        self.assertEqual(self.requests, [])

    async def test_custo_desconhecido_vira_reserva_unknown(self) -> None:
        self.ledger.authorize("camp", "development", 10_000_000, "teste")
        client = self._client(body=BODY_SEM_CUSTO)
        _content, usage = await client.acomplete([{"role": "user", "content": "oi"}])
        self.assertIsNone(usage["cost_microusd"])
        st = self.ledger.status("camp")
        self.assertEqual(st["unknown_reservations"], 1)
        self.assertEqual(st["confirmed_micro_usd"], 0)
        # reserva de custo desconhecido CONTINUA retendo o teto (conservador):
        # nunca e liberada nem contada como custo zero
        self.assertEqual(st["outstanding_micro_usd"], 50_000)

    async def test_erro_http_concilia_como_desconhecido(self) -> None:
        self.ledger.authorize("camp", "development", 10_000_000, "teste")
        client = self._client(status=500)
        with self.assertRaises(Exception):
            await client.acomplete([{"role": "user", "content": "oi"}])
        st = self.ledger.status("camp")
        self.assertEqual(st["unknown_reservations"], 1)
        self.assertEqual(st["outstanding_micro_usd"], 50_000,
                         "reserva unknown retem o teto, nao fica aberta nem some")

    async def test_sem_ledger_o_comportamento_atual_nao_muda(self) -> None:
        client = OpenRouterClient(
            "z-ai/glm-5.3",
            api_key="k",
            transport=httpx.MockTransport(lambda r: httpx.Response(200, json=BODY_OK)),
            budget_microusd=1_000_000,
            allow_paid=True,
            max_retries=0,
        )
        content, usage = await client.acomplete([{"role": "user", "content": "oi"}])
        self.assertEqual(content, "ok")
        self.assertEqual(usage["cost_microusd"], 500)


if __name__ == "__main__":
    unittest.main()
