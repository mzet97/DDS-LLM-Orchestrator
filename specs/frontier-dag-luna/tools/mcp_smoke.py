#!/usr/bin/env python3
"""Smoke do servidor MCP real na VM de campanha.

Sobe o servidor (SDK oficial, stdio) com a raiz do sandbox e o ambiente
MCP_* do processo, lista as tools e exercita filesystem e banco. Nao imprime
credencial nem DSN.
"""
from __future__ import annotations

import asyncio
import sys

sys.path.insert(0, "/home/agent/frontier-verify/src/rust/baselines/py")

from baselines.mcp.client import McpToolClient  # noqa: E402

CWD = "/home/agent/frontier-verify/src/rust/baselines/py"


async def main() -> int:
    root = sys.argv[1] if len(sys.argv) > 1 else "/home/agent/.cache/tese-sandbox"
    # python do SERVIDOR (venv propria com mcp>=2); o cliente roda na venv do
    # harness (mcp 1.x, exigido pelo agent-framework)
    server_py = sys.argv[2] if len(sys.argv) > 2 else sys.executable
    cmd = [server_py, "-m", "baselines.mcp.server", "--root", root]
    client = McpToolClient(cmd, cwd=CWD)
    try:
        defs = await client.list_tool_defs()
        names = [d["function"]["name"] for d in defs]
        print("TOOLS:", names)
        print("FS_LIST:", (await client.call("filesystem_list_directory", {"path": "."}))[:200])
        if "database_list_tables" in names:
            print("DB_TABLES:", (await client.call("database_list_tables", {}))[:300])
        else:
            print("DB_TABLES: tool ausente (MCP_DATABASE_URL nao definida?)")
        if "database_query" in names:
            out = await client.call(
                "database_query",
                {"sql": "select current_user as usuario, current_database() as banco"},
            )
            print("DB_QUERY:", out[:200])
    finally:
        await client.aclose()
    return 0


if __name__ == "__main__":
    raise SystemExit(asyncio.run(main()))
