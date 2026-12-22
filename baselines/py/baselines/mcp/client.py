"""Cliente MCP assincrono (stdio) para os bracos Python do harness.

O harness Python ainda nao faz tool calling: este cliente expoe as tools no
formato da API de chat (OpenAI/OpenRouter) e executa a chamada pelo protocolo
MCP de verdade (SDK oficial, transporte stdio).

Nomes: o barramento DDS usa ponto (filesystem.read_file); o MCP usa underscore
(filesystem_read_file). `bus_name_to_mcp` e `mcp_to_bus_name` mapeiam os dois
lados — o mesmo mapeamento do mcp-gateway Rust.
"""

from __future__ import annotations

import contextlib
import os
from typing import Any

try:
    from mcp import ClientSession, StdioServerParameters
    from mcp.client.stdio import stdio_client
    MCP_AVAILABLE = True
except ImportError:  # pragma: no cover - ambiente sem o SDK
    ClientSession = None  # type: ignore[assignment]
    StdioServerParameters = None  # type: ignore[assignment]
    stdio_client = None  # type: ignore[assignment]
    MCP_AVAILABLE = False


class McpToolError(Exception):
    """Erro da tool (isError=true do servidor) ou falha de transporte/protocolo."""

    def __init__(self, message: str, text: str = ""):
        super().__init__(message)
        self.text = text or message


def bus_name_to_mcp(bus_name: str) -> str:
    """Nome do barramento -> nome MCP: TODOS os "." viram "_".

    filesystem.read_file -> filesystem_read_file.
    """
    return str(bus_name).replace(".", "_")


def mcp_to_bus_name(mcp_name: str) -> str:
    """Nome MCP -> nome do barramento: o PRIMEIRO "_" vira ".".

    Regra unica do projeto (mesma do agente Rust e do gateway):
    filesystem_read_file -> filesystem.read_file, database_query ->
    database.query, redis_get -> redis.get. Nome sem "_" fica igual.
    """
    text = str(mcp_name)
    if "_" not in text:
        return text
    head, _, tail = text.partition("_")
    return f"{head}.{tail}"


def _default_env() -> dict[str, str]:
    """Sem `env` explicito: herda do processo apenas as variaveis MCP_*.

    A conexao do banco/Redis vem do ambiente e nunca de codigo; o resto do
    ambiente nao e repassado ao servidor.
    """
    return {key: value for key, value in os.environ.items()
            if key.startswith("MCP_")}


class McpToolClient:
    """Cliente MCP assincrono (stdio) reutilizavel pelos bracos Python.

    Uso:
        client = McpToolClient([sys.executable, "-m", "baselines.mcp.server",
                                "--root", str(root)])
        defs = await client.list_tool_defs()
        texto = await client.call("filesystem_read_file", {"path": "a.txt"})
        await client.aclose()
    """

    def __init__(self, server_cmd: list[str], env: dict | None = None,
                 *, cwd: str | None = None):
        if not server_cmd:
            raise ValueError("server_cmd vazio: informe o comando do servidor MCP")
        self.server_cmd = list(server_cmd)
        self.env = dict(env) if env is not None else _default_env()
        self.cwd = cwd
        self._stack: contextlib.AsyncExitStack | None = None
        self._session: Any = None

    async def _ensure_session(self):
        """Sobe o servidor (uma vez) e devolve a sessao MCP inicializada."""
        if self._session is not None:
            return self._session
        if not MCP_AVAILABLE:
            raise RuntimeError("SDK 'mcp' ausente: pip install 'mcp>=2,<3'")
        self._stack = contextlib.AsyncExitStack()
        try:
            read, write = await self._stack.enter_async_context(
                stdio_client(StdioServerParameters(
                    command=self.server_cmd[0],
                    args=self.server_cmd[1:],
                    env=self.env,
                    cwd=self.cwd,
                )))
            session = await self._stack.enter_async_context(
                ClientSession(read, write))
            await session.initialize()
        except BaseException:
            # nunca deixa o servidor MCP orfao: sem este cleanup o
            # interpretador espera o subprocesso e o processo nao termina.
            await self.aclose()
            raise
        self._session = session
        return session

    async def list_tool_defs(self) -> list[dict]:
        """Tools do servidor no formato da API de chat (OpenAI/OpenRouter).

        Cada item: {"type": "function", "function": {"name", "description",
        "parameters"}} — com o NOME MCP (underscore).
        """
        session = await self._ensure_session()
        result = await session.list_tools()
        definitions: list[dict] = []
        for tool in result.tools:
            # mcp 2.x expoe input_schema; mcp 1.x usava inputSchema.
            schema = (getattr(tool, "input_schema", None)
                      or getattr(tool, "inputSchema", None)
                      or {"type": "object", "properties": {}})
            definitions.append({
                "type": "function",
                "function": {
                    "name": tool.name,
                    "description": tool.description or "",
                    "parameters": schema,
                },
            })
        return definitions

    async def call(self, name: str, arguments: dict | None = None) -> str:
        """Chama uma tool pelo NOME MCP e devolve o texto do resultado.

        Levanta McpToolError se o servidor responder isError=true (ou se a
        chamada falhar) — um erro nao pode passar como conteudo.
        """
        session = await self._ensure_session()
        try:
            result = await session.call_tool(name, arguments or {})
        except Exception as exc:
            raise McpToolError(f"falha ao chamar a tool {name}: {exc}") from exc
        parts: list[str] = []
        for item in getattr(result, "content", None) or []:
            text = getattr(item, "text", None)
            parts.append(text if text is not None else str(item))
        output = "\n".join(part for part in parts if part)
        # mcp 2.x expoe is_error; mcp 1.x usava isError.
        is_error = getattr(result, "is_error", None)
        if is_error is None:
            is_error = getattr(result, "isError", False)
        if is_error:
            raise McpToolError(f"tool {name} reportou erro: {output}"[:1000],
                               text=output)
        return output

    async def aclose(self) -> None:
        """Encerra o servidor (idempotente)."""
        stack, self._stack, self._session = self._stack, None, None
        if stack is not None:
            await stack.aclose()

    async def __aenter__(self) -> "McpToolClient":
        return self

    async def __aexit__(self, *exc_info: object) -> None:
        await self.aclose()

