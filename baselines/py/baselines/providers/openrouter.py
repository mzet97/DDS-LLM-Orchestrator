"""Cliente OpenRouter dos baselines (M6) — paridade com o `CloudEngine` Rust.

Mesmas regras do caminho ativo, para que MAF e LangGraph não difiram do braço
DDS por detalhes ocultos de SDK:

- egress único `https://openrouter.ai/api/v1`;
- roteamento de provedor `require_parameters=true` + `allow_fallbacks=false`;
- **fallback de modelo proibido** (exceção: alias móvel com til, que fica
  registrado);
- `stream_options.include_usage` no stream, para `usage`/`generation id`;
- custo ausente = `None` (desconhecido), nunca zero;
- chave só do ambiente (`OPENROUTER_API_KEY`); nunca em log, argumento ou
  exceção;
- nenhuma chamada sem `allow_paid` e sem teto de orçamento;
- retry explícito e apenas em erros retryable (429/5xx), como no cliente Rust.
"""

from __future__ import annotations

import asyncio
import json
import os
import time
from typing import AsyncIterator

import httpx

DEFAULT_BASE_URL = "https://openrouter.ai/api/v1"
API_KEY_ENV = "OPENROUTER_API_KEY"
RETRYABLE_STATUS = (429, 500, 502, 503, 504)


class OpenRouterError(Exception):
    """Base dos erros tipados do cliente OpenRouter."""


class OpenRouterLiveDisabled(OpenRouterError):
    """Chamada recusada: falta opt-in explícito de gasto."""


class OpenRouterAuthError(OpenRouterError):
    """Chave ausente ou autenticação recusada — não repetir."""


class OpenRouterPaymentError(OpenRouterError):
    """402 — parar admissões; não repetir."""


class OpenRouterRateLimitError(OpenRouterError):
    """429 esgotado."""


class OpenRouterServerError(OpenRouterError):
    def __init__(self, status: int, body: str):
        self.status = status
        self.body = body[:512]
        super().__init__(f"openrouter HTTP {status}: {self.body}")


class OpenRouterMalformedError(OpenRouterError):
    """Resposta/chunk fora do contrato."""


class OpenRouterFallbackForbidden(OpenRouterError):
    """O provedor resolveu outro modelo sem que o pedido fosse alias móvel."""


class OpenRouterBudgetExceeded(OpenRouterError):
    """Teto de orçamento atingido antes da chamada."""


class OpenRouterNullContentError(OpenRouterError):
    """Resposta sem conteúdo textual e sem tool call/raciocínio (M6)."""


def _cost_microusd(usage: dict | None) -> int | None:
    """`usage.cost` em USD -> micro-USD; ausente = None (desconhecido)."""
    if not isinstance(usage, dict):
        return None
    cost = usage.get("cost")
    if cost is None:
        return None
    try:
        return int(round(float(cost) * 1_000_000))
    except (TypeError, ValueError):
        return None


class OpenRouterClient:
    def __init__(
        self,
        model: str,
        *,
        base_url: str = DEFAULT_BASE_URL,
        api_key: str | None = None,
        timeout_s: float = 180.0,
        temperature: float = 0.0,
        seed: int | None = None,
        max_tokens: int = 512,
        max_retries: int = 2,
        budget_microusd: int = 0,
        reserve_microusd_per_call: int = 50_000,
        allow_paid: bool = False,
        transport: httpx.AsyncBaseTransport | None = None,
    ):
        self.model = model
        self.base_url = base_url.rstrip("/")
        self.timeout_s = timeout_s
        self.temperature = temperature
        self.seed = seed
        self.max_tokens = max_tokens
        self.max_retries = max_retries
        self.budget_microusd = budget_microusd
        self.reserve_microusd_per_call = reserve_microusd_per_call
        self.spent_microusd = 0
        self._transport = transport  # injetável para testes
        # telemetria da última chamada (M8)
        self.last_generation_id: str | None = None
        self.last_model_resolved: str | None = None
        self.last_cost_microusd: int | None = None

        if not allow_paid:
            raise OpenRouterLiveDisabled(
                "RECUSADO: inferência paga exige --allow-paid-api"
            )
        if budget_microusd <= 0:
            raise OpenRouterLiveDisabled(
                "RECUSADO: inferência paga exige teto de orçamento > 0"
            )
        key = api_key or os.environ.get(API_KEY_ENV)
        if not key:
            raise OpenRouterAuthError(f"sem chave em {API_KEY_ENV}")
        self._key = key

    # ---------- contrato de request ----------

    def _payload(self, messages: list[dict], stream: bool) -> dict:
        payload: dict = {
            "model": self.model,
            "messages": messages,
            "temperature": self.temperature,
            "max_tokens": self.max_tokens,
            "stream": stream,
            "provider": {"require_parameters": True, "allow_fallbacks": False},
        }
        if stream:
            payload["stream_options"] = {"include_usage": True}
        if self.seed is not None:
            payload["seed"] = self.seed
        return payload

    def _headers(self) -> dict:
        return {
            "Authorization": f"Bearer {self._key}",
            "Content-Type": "application/json",
            "X-Title": "dds-llm-orchestrator",
        }

    def _guard_budget(self) -> None:
        # Reserva por chamada (como no cliente Rust): bloqueia ANTES de abrir
        # conexão quando gasto + reserva ultrapassa o teto.
        if self.spent_microusd + self.reserve_microusd_per_call > self.budget_microusd:
            raise OpenRouterBudgetExceeded(
                f"orçamento insuficiente: gasto {self.spent_microusd} + reserva "
                f"{self.reserve_microusd_per_call} > teto {self.budget_microusd}"
            )

    def _guard_model(self, resolved: str | None) -> None:
        if not resolved:
            return
        self.last_model_resolved = resolved
        if resolved != self.model and not self.model.startswith("~"):
            raise OpenRouterFallbackForbidden(
                f"fallback proibido: pedido {self.model}, resolvido {resolved}"
            )

    def _account(self, body: dict) -> None:
        usage = body.get("usage") if isinstance(body, dict) else None
        cost = _cost_microusd(usage)
        self.last_cost_microusd = cost
        # custo desconhecido: cobra a reserva integral (nunca zero)
        self.spent_microusd += (
            cost if cost is not None else self.reserve_microusd_per_call
        )
        gen = body.get("id") if isinstance(body, dict) else None
        if isinstance(gen, str):
            self.last_generation_id = gen

    @staticmethod
    def _raise_status(status: int, text: str) -> None:
        if status == 401 or status == 403:
            raise OpenRouterAuthError(f"autenticação recusada (HTTP {status})")
        if status == 402:
            raise OpenRouterPaymentError("pagamento/crédito recusado (402)")
        if status == 429:
            raise OpenRouterRateLimitError("rate limit (429) esgotado")
        raise OpenRouterServerError(status, text)

    @staticmethod
    def _parse_completion(body: dict) -> tuple[str, dict]:
        """Semântica comum de content nulo (M6), igual à do cliente Rust:
        tool call ou raciocínio presentes -> resposta válida sem texto;
        nulo/vazio sem nada disso -> erro tipado de conteúdo nulo."""
        try:
            ch = body["choices"][0]
            message = ch["message"]
            usage = body.get("usage", {})
        except (KeyError, IndexError, TypeError) as e:
            raise OpenRouterMalformedError(f"resposta sem choices/message: {e}") from e

        content = message.get("content")
        text = content if isinstance(content, str) else ""
        has_tool_calls = bool(message.get("tool_calls"))
        has_reasoning = message.get("reasoning") is not None
        if not text and not has_tool_calls and not has_reasoning:
            raise OpenRouterNullContentError("content nulo sem tool call/raciocinio")
        return text, usage if isinstance(usage, dict) else {}

    # ---------- chamadas ----------

    async def acomplete(self, messages: list[dict]) -> tuple[str, dict]:
        self._guard_budget()
        last: Exception | None = None
        for attempt in range(self.max_retries + 1):
            try:
                async with httpx.AsyncClient(
                    timeout=self.timeout_s, transport=self._transport
                ) as c:
                    r = await c.post(
                        f"{self.base_url}/chat/completions",
                        json=self._payload(messages, stream=False),
                        headers=self._headers(),
                    )
                if r.status_code >= 400:
                    if r.status_code in RETRYABLE_STATUS and attempt < self.max_retries:
                        last = OpenRouterServerError(r.status_code, r.text)
                        await asyncio.sleep(0.2 * (2**attempt))
                        continue
                    self._raise_status(r.status_code, r.text)
                body = r.json()
            except httpx.TimeoutException as e:
                raise OpenRouterServerError(0, f"timeout: {e}") from e
            except httpx.HTTPError as e:
                raise OpenRouterServerError(0, f"transporte: {e}") from e
            except ValueError as e:
                raise OpenRouterMalformedError(str(e)) from e
            self._guard_model(body.get("model") if isinstance(body, dict) else None)
            content, usage = self._parse_completion(body)
            self._account(body)
            # Custo, generation id e modelo resolvido POR CHAMADA no uso
            # devolvido: o `TimingPort` do driver registra esses campos por
            # estágio (o braço DDS ativo traz o mesmo via telemetria do
            # agente). Custo ausente continua `None` (desconhecido).
            usage = {
                **usage,
                "cost_microusd": self.last_cost_microusd,
                "generation_id": self.last_generation_id,
                "model_resolved": self.last_model_resolved,
            }
            return content, usage
        raise last or OpenRouterServerError(0, "sem tentativa")

    async def astream(self, messages: list[dict]) -> AsyncIterator[tuple[str, float]]:
        """Yield (delta, t) — t é o TTFC no 1º delta e o instante nos demais."""
        self._guard_budget()
        started = time.monotonic()
        ttfc_sent = False
        async with httpx.AsyncClient(
            timeout=self.timeout_s, transport=self._transport
        ) as c:
            async with c.stream(
                "POST",
                f"{self.base_url}/chat/completions",
                json=self._payload(messages, stream=True),
                headers=self._headers(),
            ) as r:
                if r.status_code >= 400:
                    text = (await r.aread()).decode(errors="replace")
                    self._raise_status(r.status_code, text)
                async for line in r.aiter_lines():
                    if not line.startswith("data:"):
                        continue
                    data = line[len("data:") :].strip()
                    if data == "[DONE]":
                        break
                    try:
                        chunk = json.loads(data)
                    except ValueError as e:
                        raise OpenRouterMalformedError(f"chunk SSE inválido: {e}") from e
                    self._guard_model(chunk.get("model"))
                    if isinstance(chunk.get("id"), str):
                        self.last_generation_id = chunk["id"]
                    if isinstance(chunk.get("usage"), dict):
                        self._account(chunk)
                    choices = chunk.get("choices") or []
                    delta = choices[0].get("delta", {}) if choices else {}
                    content = delta.get("content") or ""
                    if content:
                        ts = time.monotonic()
                        if not ttfc_sent:
                            ttfc_sent = True
                            yield content, ts - started
                        else:
                            yield content, ts
