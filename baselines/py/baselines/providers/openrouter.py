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
        ledger=None,
        campaign_id: str = "default",
        ledger_profile: str = "development",
        framework: str = "python",
        holder: str | None = None,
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
        self._reserved_local_microusd = 0
        self._transport = transport  # injetável para testes
        # Ledger global da campanha: quando presente, a reserva é AUTORITATIVA
        # e fail-closed (sem autorização/teto, a chamada não acontece).
        self._ledger = ledger
        self.campaign_id = campaign_id
        self.ledger_profile = ledger_profile
        self.framework = framework
        self._holder = holder or f"python-{os.getpid()}"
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

    def _payload(self, messages: list[dict], stream: bool,
                  tools: list[dict] | None = None,
                  tool_choice: str | None = None) -> dict:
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
        # function calling: as tools so entram quando existem (paridade de
        # wire com o cliente Rust — pedido sem tools nao emite a chave).
        if tools:
            payload["tools"] = tools
        if tool_choice is not None:
            payload["tool_choice"] = tool_choice
        return payload

    def _headers(self) -> dict:
        return {
            "Authorization": f"Bearer {self._key}",
            "Content-Type": "application/json",
            "X-Title": "dds-llm-orchestrator",
        }

    def _guard_budget(self) -> None:
        # Reserva por chamada (como no cliente Rust): bloqueia ANTES de abrir
        # conexão quando gasto + reservas ativas + nova reserva ultrapassa o teto.
        total_committed = (
            self.spent_microusd
            + self._reserved_local_microusd
            + self.reserve_microusd_per_call
        )
        if total_committed > self.budget_microusd:
            raise OpenRouterBudgetExceeded(
                f"orçamento insuficiente: gasto {self.spent_microusd} + reservado "
                f"{self._reserved_local_microusd} + reserva "
                f"{self.reserve_microusd_per_call} > teto {self.budget_microusd}"
            )

    def _reserve_local_budget(self) -> int:
        self._guard_budget()
        self._reserved_local_microusd += self.reserve_microusd_per_call
        return self.reserve_microusd_per_call

    def _release_local_budget(self, amount: int) -> None:
        self._reserved_local_microusd = max(0, self._reserved_local_microusd - amount)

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

    # ---------- ledger (teto global fail-closed) ----------

    def _ledger_reserve(self) -> str | None:
        """Reserva ANTES de qualquer chamada de rede; sem ledger, devolve None."""
        if self._ledger is None:
            return None
        return self._ledger.reserve(
            self.campaign_id,
            self.ledger_profile,
            process_id=f"python-{os.getpid()}",
            holder=self._holder,
            reserved_micro_usd=self.reserve_microusd_per_call,
        )

    def _ledger_settle(self, reservation_id, *, cost_micro_usd, status,
                       error_class=None, usage=None, started_ns=None,
                       ended_ns=None, retry_index=None) -> None:
        """Concilia a reserva com o custo real (None = desconhecido)."""
        if self._ledger is None or reservation_id is None:
            return
        u = usage or {}
        details = u.get("prompt_tokens_details") or {}
        self._ledger.reconcile(
            reservation_id,
            cost_micro_usd,
            {
                "framework": self.framework,
                "requested_model": self.model,
                "resolved_model": self.last_model_resolved,
                "provider": "openrouter",
                "endpoint": f"{self.base_url}/chat/completions",
                "input_tokens": u.get("prompt_tokens"),
                "output_tokens": u.get("completion_tokens"),
                "reasoning_tokens": u.get("reasoning_tokens"),
                "cached_tokens": details.get("cached_tokens"),
                "cost_status": "known" if cost_micro_usd is not None else "unknown",
                "retry_index": retry_index,
                "started_at_ns": started_ns,
                "ended_at_ns": ended_ns,
                "status": status,
                "error_class": error_class,
            },
        )

    # ---------- chamadas ----------

    @staticmethod
    def _parse_tool_calls(body: dict) -> list[dict]:
        """`message.tool_calls` no formato estruturado da API de chat.

        Tolerante a variacao de provedor (como o cliente Rust): `id`/`type`
        ausentes viram "" e "function"; argumentos ja desserializados (objeto)
        viram string JSON.
        """
        try:
            message = body["choices"][0]["message"]
        except (KeyError, IndexError, TypeError):
            return []
        raw = message.get("tool_calls") if isinstance(message, dict) else None
        if not isinstance(raw, list):
            return []
        calls: list[dict] = []
        for item in raw:
            if not isinstance(item, dict):
                continue
            fn = item.get("function")
            if not isinstance(fn, dict):
                continue
            name = fn.get("name")
            if not isinstance(name, str) or not name:
                continue
            args = fn.get("arguments")
            if isinstance(args, str):
                arguments = args
            elif args is None:
                arguments = ""
            else:
                arguments = json.dumps(args, ensure_ascii=False,
                                       separators=(",", ":"))
            kind = item.get("type")
            calls.append({
                "id": item.get("id") if isinstance(item.get("id"), str) else "",
                "type": kind if isinstance(kind, str) and kind else "function",
                "function": {"name": name, "arguments": arguments},
            })
        return calls

    async def achat(self, messages: list[dict], tools: list[dict] | None = None,
                    tool_choice: str | None = None) -> tuple[str, dict, list[dict]]:
        """Uma chamada nao-streaming ao modelo, com tools opcionais.

        Devolve `(content, usage, tool_calls)`: `usage` traz o
        custo/generation id/modelo resolvido POR CHAMADA (custo ausente
        continua `None`, nunca zero) e `tool_calls` vem no formato
        estruturado da API de chat (id, type, function.name,
        function.arguments como string).

        Com ledger, a reserva acontece ANTES da rede e a conciliação depois:
        custo desconhecido vira reserva `unknown` (nunca zero).
        """
        local_res = self._reserve_local_budget()
        started_ns = time.time_ns()
        try:
            reservation = self._ledger_reserve()
        except BaseException:
            self._release_local_budget(local_res)
            raise
        try:
            return await self._achat_inner(messages, tools, tool_choice,
                                           started_ns, reservation)
        except BaseException as e:
            self._ledger_settle(reservation, cost_micro_usd=None, status="error",
                                error_class=type(e).__name__,
                                started_ns=started_ns, ended_ns=time.time_ns())
            raise
        finally:
            self._release_local_budget(local_res)

    async def _achat_inner(self, messages: list[dict], tools: list[dict] | None,
                           tool_choice: str | None, started_ns: int,
                           reservation: str | None):
        last: Exception | None = None
        for attempt in range(self.max_retries + 1):
            try:
                async with httpx.AsyncClient(
                    timeout=self.timeout_s, transport=self._transport
                ) as c:
                    r = await c.post(
                        f"{self.base_url}/chat/completions",
                        json=self._payload(messages, stream=False, tools=tools,
                                           tool_choice=tool_choice),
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
            tool_calls = self._parse_tool_calls(body)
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
            self._ledger_settle(reservation,
                                cost_micro_usd=self.last_cost_microusd,
                                status="ok", usage=usage, started_ns=started_ns,
                                ended_ns=time.time_ns(), retry_index=attempt)
            return content, usage, tool_calls
        raise last or OpenRouterServerError(0, "sem tentativa")

    async def acomplete(self, messages: list[dict]) -> tuple[str, dict]:
        """Uma chamada sem tools (caminho atual, inalterado)."""
        content, usage, _tool_calls = await self.achat(messages)
        return content, usage

    async def astream(self, messages: list[dict]) -> AsyncIterator[tuple[str, float]]:
        """Yield (delta, t) — t é o TTFC no 1º delta e o instante nos demais."""
        local_res = self._reserve_local_budget()
        started = time.monotonic()
        ttfc_sent = False
        try:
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
        finally:
            self._release_local_budget(local_res)
