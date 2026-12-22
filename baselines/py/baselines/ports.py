"""Porta uniforme de inferência (REQ-907-008/014): adapters recebem isto, não um client concreto.

Assinatura: `acomplete(messages, stage, expects=()) -> (content, usage)`.
`stage`/`expects` só são significativos para o backend determinístico (fora de banda,
campo `bench`); o LlamaPort ignora.
"""

from __future__ import annotations

import json
from typing import Protocol, runtime_checkable

from baselines.providers.deterministic import DeterministicClient
from baselines.providers.llama import LlamaClient
from baselines.providers.openrouter import OpenRouterClient


@runtime_checkable
class LLMPort(Protocol):
    async def acomplete(self, messages: list[dict], stage: str,
                        expects: tuple[str, ...] = ()) -> tuple[str, dict]: ...


class LlamaPort:
    """Adapta LlamaClient (LLM real) à porta; stage/expects ignorados."""

    def __init__(self, client: LlamaClient):
        self._client = client

    async def acomplete(self, messages: list[dict], stage: str,
                        expects: tuple[str, ...] = ()) -> tuple[str, dict]:
        return await self._client.acomplete(messages)


class OpenRouterPort:
    """Adapta OpenRouterClient (M6) à porta; stage/expects ignorados."""

    def __init__(self, client: OpenRouterClient):
        self._client = client

    async def acomplete(self, messages: list[dict], stage: str,
                        expects: tuple[str, ...] = ()) -> tuple[str, dict]:
        return await self._client.acomplete(messages)

    async def achat(self, messages: list[dict], tools: list[dict] | None = None,
                    tool_choice: str | None = None
                    ) -> tuple[str, dict, list[dict]]:
        """Chamada com function calling (usada pelo `ToolLoopPort`)."""
        return await self._client.achat(messages, tools=tools,
                                        tool_choice=tool_choice)


class DeterministicPort:
    """Adapta DeterministicClient (backend fixture) à porta; mantém fora-de-banda."""

    def __init__(self, client: DeterministicClient):
        self._client = client

    async def acomplete(self, messages: list[dict], stage: str,
                        expects: tuple[str, ...] = ()) -> tuple[str, dict]:
        return await self._client.acomplete(messages, stage, list(expects))


class ToolLoopError(RuntimeError):
    """Erro do laço de turnos com ferramentas."""


class ToolLoopTurnsExceeded(ToolLoopError):
    """Teto de turnos do laço de tools excedido (mesma frase do agente Rust)."""

    def __init__(self, max_turns: int):
        self.max_turns = max_turns
        super().__init__(f"limite de {max_turns} turnos de tools excedido")


@runtime_checkable
class ChatClient(Protocol):
    """Cliente de chat com function calling (`achat`).

    Devolve `(content, usage, tool_calls)` — `tool_calls` no formato
    estruturado da API de chat (id, type, function.name, function.arguments).
    """

    async def achat(self, messages: list[dict], tools: list[dict] | None = None,
                    tool_choice: str | None = None
                    ) -> tuple[str, dict, list[dict]]: ...


@runtime_checkable
class ToolClient(Protocol):
    """Cliente de tools (MCP): anuncia e executa. `McpToolClient` satisfaz."""

    async def list_tool_defs(self) -> list[dict]: ...

    async def call(self, name: str, arguments: dict) -> str: ...

    async def aclose(self) -> None: ...


FINAL_NUDGE = (
    "Voce ja fez as leituras necessarias. Escreva AGORA a resposta final no "
    "formato pedido, com as evidencias que voce ja tem, SEM chamar "
    "ferramentas. Se algo nao foi verificado, declare que nao foi."
)


class ToolLoopPort:
    """Porta que roda o laço de turnos com ferramentas DENTRO da porta.

    Envolve um cliente de chat (com function calling) e um cliente de tools
    (MCP). A topologia dos braços NAO muda: LangGraph e MAF continuam
    chamando `port.acomplete(messages, stage, expects=())` — o laço acontece
    dentro da porta.

    Protocolo do laço (paridade com o agente Rust,
    `crates/agent/src/tool_loop.rs`):

    - um turno = uma chamada ao modelo com as tools anunciadas;
    - se vierem `tool_calls`, executa cada uma NA ORDEM do modelo e anexa a
      mensagem `assistant` com as `tool_calls` + uma mensagem `tool` por
      resultado (correlacionada por `tool_call_id`);
    - erro de tool vira mensagem `tool` com `ERRO: ...` — o laço continua;
    - termina quando o modelo responde sem pedir tool, ou no teto de turnos
      (erro tipado `ToolLoopTurnsExceeded`).

    O `usage` devolvido é AGREGADO: tokens e custo somam todos os turnos
    (turno que só pediu tool também consumiu); `generation_id` e
    `model_resolved` são os do último turno; `tool_calls` conta as
    chamadas executadas e `turns` os turnos gastos. Custo desconhecido
    (ausente em qualquer turno) permanece `None` — nunca zero.
    """

    def __init__(self, chat: ChatClient, tools_client: ToolClient | None = None,
                 *, max_turns: int = 6, tool_choice: str | None = None):
        if max_turns < 1:
            raise ValueError("max_turns precisa ser >= 1")
        if not hasattr(chat, "achat"):
            raise TypeError("cliente de chat sem function calling: precisa de achat()")
        self._chat = chat
        self._tools = tools_client
        self._max_turns = max_turns
        self._tool_choice = tool_choice
        self._tool_defs: list[dict] | None = None
        # Registro sanitizado das chamadas (sem argumentos nem resultado).
        self.calls: list[dict] = []

    async def _defs(self) -> list[dict]:
        """Defs das tools (cacheadas; `refresh_tools` relista)."""
        if self._tools is None:
            return []
        if self._tool_defs is None:
            self._tool_defs = await self._tools.list_tool_defs()
        return self._tool_defs

    async def refresh_tools(self) -> list[dict]:
        """Relista as tools do cliente MCP (o conjunto pode mudar)."""
        self._tool_defs = None
        return await self._defs()

    @staticmethod
    def _call_fields(call: dict, turn: int, index: int) -> tuple[str, str, str]:
        """(tool_call_id, nome, argumentos em string) de uma tool call."""
        call = call if isinstance(call, dict) else {}
        fn = call.get("function")
        fn = fn if isinstance(fn, dict) else {}
        name = fn.get("name")
        name = name if isinstance(name, str) else ""
        raw = fn.get("arguments")
        if isinstance(raw, str):
            arguments = raw
        elif raw is None:
            arguments = ""
        else:
            arguments = json.dumps(raw, ensure_ascii=False, separators=(",", ":"))
        cid = call.get("id")
        if not isinstance(cid, str) or not cid:
            cid = f"call_t{turn}_c{index}"
        return cid, name, arguments

    async def _run_tool(self, name: str, arguments: str) -> tuple[str, bool, str | None]:
        """Executa uma tool: (texto, ok, erro). Erro NAO aborta o laço."""
        if self._tools is None:
            msg = f"tool indisponivel: {name}"
            return f"ERRO: {msg}", False, msg
        try:
            parsed = json.loads(arguments) if arguments.strip() else {}
        except ValueError as e:
            msg = f"argumentos invalidos para {name}: {e}"
            return f"ERRO: {msg}", False, msg
        if not isinstance(parsed, dict):
            msg = f"argumentos invalidos para {name}: objeto JSON esperado"
            return f"ERRO: {msg}", False, msg
        try:
            result = await self._tools.call(name, parsed)
        except Exception as e:  # erro da tool vira mensagem, nao excecao
            msg = (str(e) or e.__class__.__name__)[:1000]
            return f"ERRO: {msg}", False, msg
        return (result if isinstance(result, str) else str(result)), True, None

    @staticmethod
    def _usage(prompt_tokens: int, completion_tokens: int, cost: int | None,
               generation_id: str | None, model_resolved: str | None,
               tool_calls: int, turns: int, cap_hit: bool = False) -> dict:
        return {
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "cost_microusd": cost,
            "generation_id": generation_id,
            "model_resolved": model_resolved,
            "tool_calls": tool_calls,
            "turns": turns,
            "cap_hit": cap_hit,
        }

    async def acomplete(self, messages: list[dict], stage: str,
                        expects: tuple[str, ...] = ()) -> tuple[str, dict]:
        """Roda o laço de turnos e devolve (content, usage agregado)."""
        defs = await self._defs()
        announced = defs or None
        convo = [dict(m) for m in messages]
        prompt_tokens = 0
        completion_tokens = 0
        cost_total = 0
        cost_known = True
        generation_id: str | None = None
        model_resolved: str | None = None
        tool_calls = 0
        for turn in range(self._max_turns):
            content, usage, requested = await self._chat.achat(
                convo, tools=announced, tool_choice=self._tool_choice)
            u = usage if isinstance(usage, dict) else {}
            prompt_tokens += int(u.get("prompt_tokens", 0) or 0)
            completion_tokens += int(u.get("completion_tokens", 0) or 0)
            turn_cost = u.get("cost_microusd")
            if turn_cost is None:
                cost_known = False
            else:
                cost_total += int(turn_cost)
            generation_id = u.get("generation_id")
            model_resolved = u.get("model_resolved")
            if not requested:
                if not (content or "").strip():
                    # Turno final VAZIO (o modelo so raciocinou, ou o
                    # conteudo veio truncado): UMA chamada extra SEM tools
                    # pedindo a resposta consolidada — paridade com o laco do
                    # agente Rust.
                    convo.append({"role": "assistant", "content": content or ""})
                    convo.append({"role": "user", "content": FINAL_NUDGE})
                    content, usage, _ = await self._chat.achat(convo, tools=None)
                    u = usage if isinstance(usage, dict) else {}
                    prompt_tokens += int(u.get("prompt_tokens", 0) or 0)
                    completion_tokens += int(u.get("completion_tokens", 0) or 0)
                    turn_cost = u.get("cost_microusd")
                    if turn_cost is None:
                        cost_known = False
                    else:
                        cost_total += int(turn_cost)
                    generation_id = u.get("generation_id")
                    model_resolved = u.get("model_resolved")
                    return content, self._usage(
                        prompt_tokens, completion_tokens,
                        cost_total if cost_known else None,
                        generation_id, model_resolved, tool_calls, turn + 2)
                return content, self._usage(
                    prompt_tokens, completion_tokens,
                    cost_total if cost_known else None,
                    generation_id, model_resolved, tool_calls, turn + 1)
            convo.append({"role": "assistant", "content": content,
                          "tool_calls": requested})
            for index, call in enumerate(requested):
                cid, name, arguments = self._call_fields(call, turn, index)
                text, ok, error = await self._run_tool(name, arguments)
                convo.append({"role": "tool", "content": text,
                              "tool_call_id": cid})
                tool_calls += 1
                self.calls.append({"tool_call_id": cid, "tool_name": name,
                                   "ok": ok, "error": error})
        # Teto de turnos: GRACEFUL — um turno final SEM tools entrega o que ja
        # foi lido, com `cap_hit` marcado (paridade com o laco do agente
        # Rust). Falhar a task aqui perderia o trabalho ja feito.
        convo.append({"role": "user", "content": FINAL_NUDGE})
        content, usage, _ = await self._chat.achat(convo, tools=None)
        u = usage if isinstance(usage, dict) else {}
        prompt_tokens += int(u.get("prompt_tokens", 0) or 0)
        completion_tokens += int(u.get("completion_tokens", 0) or 0)
        turn_cost = u.get("cost_microusd")
        if turn_cost is None:
            cost_known = False
        else:
            cost_total += int(turn_cost)
        return content, self._usage(
            prompt_tokens, completion_tokens,
            cost_total if cost_known else None,
            u.get("generation_id"), u.get("model_resolved"),
            tool_calls, self._max_turns + 1, cap_hit=True)

    async def aclose(self) -> None:
        """Fecha o cliente de tools (MCP)."""
        if self._tools is not None:
            close = getattr(self._tools, "aclose", None)
            if close is not None:
                await close()


class StageFault(RuntimeError):
    """Falha injetada 1× antes da chamada de inferência (aborta antes do backend)."""


class FaultyPort:
    """Envelope que falha `times` vezes no estágio `fail_on_stage` (recovery/retry)."""

    def __init__(self, inner: LLMPort, fail_on_stage: str, times: int = 1,
                 exc: Exception | None = None):
        self._inner = inner
        self._fail_on_stage = fail_on_stage
        self._remaining = times
        self._exc = exc
        self.faults_raised = 0

    async def acomplete(self, messages: list[dict], stage: str,
                        expects: tuple[str, ...] = ()) -> tuple[str, dict]:
        if stage == self._fail_on_stage and self._remaining > 0:
            self._remaining -= 1
            self.faults_raised += 1
            raise self._exc or StageFault(f"falta injetada em {stage}")
        return await self._inner.acomplete(messages, stage, expects)


class CallCounterPort:
    """Envelope que conta chamadas por estágio (aceite de recovery/retry)."""

    def __init__(self, inner: LLMPort):
        self._inner = inner
        self.counts: dict[str, int] = {}

    async def acomplete(self, messages: list[dict], stage: str,
                        expects: tuple[str, ...] = ()) -> tuple[str, dict]:
        self.counts[stage] = self.counts.get(stage, 0) + 1
        return await self._inner.acomplete(messages, stage, expects)


class TimingPort:
    """Envelope que registra (stage, t0, t1, ns) por chamada — métricas por estágio."""

    def __init__(self, inner: LLMPort):
        import time
        self._inner = inner
        self._time = time
        self.records: list[dict] = []

    async def acomplete(self, messages: list[dict], stage: str,
                        expects: tuple[str, ...] = ()) -> tuple[str, dict]:
        t0 = self._time.monotonic()
        content, usage = await self._inner.acomplete(messages, stage, expects)
        t1 = self._time.monotonic()
        u = usage if isinstance(usage, dict) else {}
        self.records.append({
            "stage": stage,
            "t0_monotonic": t0,
            "t1_monotonic": t1,
            "dur_s": t1 - t0,
            # tokens e custo por estágio (o braço DDS ativo traz o mesmo via
            # telemetria do agente); custo ausente = None, nunca zero
            "tokens_prompt": int(u.get("prompt_tokens", 0) or 0),
            "tokens_completion": int(u.get("completion_tokens", 0) or 0),
            "cost_microusd": u.get("cost_microusd"),
            "generation_id": u.get("generation_id"),
            "model_resolved": u.get("model_resolved"),
            # contadores do laço de tools (None quando a porta nao tem tools)
            "tool_calls": u.get("tool_calls"),
            "turns": u.get("turns"),
        })
        return content, usage
