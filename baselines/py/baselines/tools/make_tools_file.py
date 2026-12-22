"""Gera o --tools-file do agente Rust a partir de um servidor MCP de verdade.

Faz tools/list no servidor (transporte stdio, SDK oficial) e escreve o JSON
que o agente consome em crates/agent/src/tool_loop.rs::load_tool_specs:

    [{"name": ..., "bus_name": ..., "description": ..., "parameters": {...}}]

Regra de nomes:
- "name"     = nome MCP (com sublinhado) que o MODELO ve;
- "bus_name" = nome no barramento DDS (ToolCall.Request.tool_name), com o
               PRIMEIRO sublinhado trocado por ponto:
               filesystem_read_file -> filesystem.read_file
               (o resto do nome NAO muda: a_b_c -> a.b_c).

Sem rede e sem chave: o servidor roda como subprocesso local e o ambiente
repassado a ele contem apenas as variaveis MCP_* (a conexao do banco/Redis
vem do ambiente do operador) mais o minimo de sistema para subir o processo.
Nenhuma credencial entra no arquivo gerado.

Uso:
    python -m baselines.tools.make_tools_file \
        --server "python -m baselines.mcp.server --root /caminho/sandbox" \
        --out /caminho/sandbox/tools.json
"""

from __future__ import annotations

import argparse
import asyncio
import json
import os
import shlex
import sys
from pathlib import Path

#: Variaveis de ambiente repassadas ao servidor MCP (além do mínimo de
#: sistema): e por elas que o servidor recebe a conexao do banco/Redis.
MCP_ENV_PREFIX = "MCP_"

#: Variaveis de sistema sem as quais um subprocesso nao sobe no Windows.
_SYSTEM_ENV = ("PATH", "PATHEXT", "SYSTEMROOT", "WINDIR", "TEMP", "TMP",
               "HOME", "USERPROFILE", "HOMEDRIVE", "HOMEPATH", "PYTHONPATH")


class ToolsFileError(RuntimeError):
    """Erro do gerador (servidor caiu, tools/list invalido, etc.)."""


def mcp_name_to_bus_name(name: str) -> str:
    """Nome MCP -> nome de barramento: so o PRIMEIRO sublinhado vira ponto."""
    text = str(name)
    index = text.find("_")
    if index < 0:
        return text
    return text[:index] + "." + text[index + 1:]


def _server_env() -> dict[str, str]:
    """Ambiente do servidor MCP: MCP_* + minimo de sistema. Sem credencial."""
    env = {key: value for key, value in os.environ.items()
           if key.startswith(MCP_ENV_PREFIX)}
    for key in _SYSTEM_ENV:
        value = os.environ.get(key)
        if value is not None:
            env.setdefault(key, value)
    return env


def _iter_tools(payload) -> list[dict]:
    """Normaliza a resposta de tools/list para a lista de tools crua."""
    if isinstance(payload, dict):
        tools = payload.get("tools")
    elif isinstance(payload, list):
        tools = payload
    else:
        raise ToolsFileError(f"tools/list invalido: {type(payload).__name__}")
    if not isinstance(tools, list):
        raise ToolsFileError("tools/list sem a lista 'tools'")
    return [t for t in tools if isinstance(t, dict)]


def build_tool_specs(payload) -> list[dict]:
    """Converte a resposta de tools/list no --tools-file do agente Rust.

    Cada item: {"name", "bus_name", "description", "parameters"}.
    """
    specs: list[dict] = []
    for tool in _iter_tools(payload):
        name = tool.get("name")
        if not name:
            continue
        parameters = tool.get("inputSchema")
        if not isinstance(parameters, dict):
            parameters = {"type": "object", "properties": {}}
        if "type" not in parameters:
            parameters = {"type": "object", **parameters}
        specs.append({
            "name": str(name),
            "bus_name": mcp_name_to_bus_name(str(name)),
            "description": str(tool.get("description") or ""),
            "parameters": parameters,
        })
    if not specs:
        raise ToolsFileError("o servidor MCP nao devolveu nenhuma tool")
    return specs


async def _fetch(command: list[str], cwd: str | None) -> dict:
    from baselines.mcp.client import McpToolClient

    client = McpToolClient(command, env=_server_env(), cwd=cwd)
    try:
        definitions = await client.list_tool_defs()
    finally:
        await client.aclose()
    return {"tools": [
        {"name": d["function"]["name"],
         "description": d["function"]["description"],
         "inputSchema": d["function"]["parameters"]}
        for d in definitions
    ]}


def fetch_tools(command: list[str], cwd: str | None = None) -> dict:
    """Faz tools/list no servidor MCP (stdio) e devolve a resposta crua."""
    if not command:
        raise ToolsFileError("comando do servidor MCP vazio")
    try:
        return asyncio.run(_fetch(list(command), cwd))
    except ToolsFileError:
        raise
    except Exception as exc:  # transporte/protocolo falhou
        raise ToolsFileError(f"falha no tools/list: {exc}") from None


def write_tools_file(command: list[str], output: Path,
                     cwd: str | None = None) -> int:
    """Escreve o --tools-file do agente e devolve o codigo de saida."""
    payload = fetch_tools(command, cwd=cwd)
    specs = build_tool_specs(payload)
    output = Path(output)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(specs, ensure_ascii=False, indent=2) + "\n",
                      encoding="utf-8")
    return 0


def split_command(command: str) -> list[str]:
    """Split de linha de comando que respeita o SO.

    No Windows o backslash e separador de caminho, nao escape de quoting:
    shlex em modo posix comeria o "C:\\dir\\file" e o comando do servidor
    deixaria de existir.
    """
    if os.name == "nt":
        parts = shlex.split(command, posix=False)
        return [p[1:-1] if len(p) >= 2 and p[0] == p[-1] == '"' else p
                for p in parts]
    return shlex.split(command)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="baselines.tools.make_tools_file",
        description="Escreve o --tools-file do agente Rust a partir de um "
                    "servidor MCP.",
    )
    parser.add_argument("--server", required=True,
                        help="comando do servidor MCP (comando + args)")
    parser.add_argument("--out", required=True,
                        help="arquivo JSON a escrever (--tools-file do agente)")
    parser.add_argument("--cwd", default=None,
                        help="diretorio de trabalho do servidor MCP")
    args = parser.parse_args(argv)

    command = split_command(args.server)
    try:
        code = write_tools_file(command, Path(args.out), cwd=args.cwd)
    except ToolsFileError as exc:
        print(f"erro: {exc}", file=sys.stderr)
        return 2
    specs = json.loads(Path(args.out).read_text(encoding="utf-8"))
    print(f"tools-file: {args.out} ({len(specs)} tools)")
    for spec in specs:
        print(f"  {spec['name']} -> {spec['bus_name']}")
    return code


if __name__ == "__main__":
    raise SystemExit(main())
