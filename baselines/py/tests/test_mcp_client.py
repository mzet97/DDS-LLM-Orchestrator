"""Testes do cliente MCP assincrono dos baselines (MCP-*) — protocolo real via SDK.

O cliente sobe o servidor MCP como subprocesso (stdio) e fala o protocolo de
verdade pelo SDK oficial: nao e um duble.

Rodar: python -m unittest discover -s src/rust/baselines/py -t src/rust/baselines/py
"""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

from baselines.mcp.client import (McpToolClient, McpToolError,
                                  bus_name_to_mcp, mcp_to_bus_name)

PY_ROOT = Path(__file__).resolve().parents[1]


class McpNameMappingTest(unittest.TestCase):
    """O barramento DDS usa ponto (filesystem.read_file); o MCP usa underscore
    (filesystem_read_file). O cliente oferece os dois lados do mapeamento."""

    def test_bus_name_to_mcp(self):
        self.assertEqual(bus_name_to_mcp("filesystem.read_file"),
                         "filesystem_read_file")
        self.assertEqual(bus_name_to_mcp("filesystem.list_directory"),
                         "filesystem_list_directory")
        self.assertEqual(bus_name_to_mcp("filesystem.search_text"),
                         "filesystem_search_text")

    def test_mcp_to_bus_name(self):
        self.assertEqual(mcp_to_bus_name("filesystem_read_file"),
                         "filesystem.read_file")
        self.assertEqual(mcp_to_bus_name("database_query"), "database.query")

    def test_mcp_to_bus_name_replaces_only_the_first_underscore(self):
        # regra unica: o PRIMEIRO "_" vira "." (o resto continua "_")
        self.assertEqual(mcp_to_bus_name("filesystem_read_file"),
                         "filesystem.read_file")
        self.assertEqual(mcp_to_bus_name("database_query"), "database.query")
        self.assertEqual(mcp_to_bus_name("redis_get"), "redis.get")
        self.assertEqual(mcp_to_bus_name("a_b_c"), "a.b_c")

    def test_bus_name_to_mcp_replaces_every_dot(self):
        self.assertEqual(bus_name_to_mcp("filesystem.read_file"),
                         "filesystem_read_file")
        self.assertEqual(bus_name_to_mcp("a.b.c"), "a_b_c")

    def test_name_without_separator_is_unchanged(self):
        self.assertEqual(mcp_to_bus_name("ping"), "ping")
        self.assertEqual(bus_name_to_mcp("ping"), "ping")

    def test_round_trip_from_mcp_name(self):
        for mcp in ("filesystem_read_file", "filesystem_list_directory",
                    "filesystem_search_text", "database_list_tables",
                    "database_describe_table", "database_query",
                    "redis_get", "redis_scan", "redis_type", "redis_info"):
            self.assertEqual(bus_name_to_mcp(mcp_to_bus_name(mcp)), mcp)

    def test_round_trip_from_bus_name(self):
        for bus in ("filesystem.read_file", "filesystem.list_directory",
                    "filesystem.search_text", "database.list_tables",
                    "database.describe_table", "redis.get"):
            self.assertEqual(mcp_to_bus_name(bus_name_to_mcp(bus)), bus)


class McpClientTest(unittest.IsolatedAsyncioTestCase):

    async def asyncSetUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        root = Path(self._tmp.name) / "root"
        root.mkdir()
        (root / "hello.txt").write_bytes(b"hello world\n")
        self.root = root
        self.cmd = [sys.executable, "-m", "baselines.mcp.server", "--root",
                    str(root)]

    async def asyncTearDown(self) -> None:
        self._tmp.cleanup()

    async def test_list_tool_defs_returns_openai_chat_shape(self):
        client = McpToolClient(self.cmd, cwd=str(PY_ROOT))
        try:
            defs = await client.list_tool_defs()
        finally:
            await client.aclose()
        self.assertTrue(defs)
        names = {d["function"]["name"] for d in defs}
        self.assertIn("filesystem_read_file", names)
        for definition in defs:
            self.assertEqual(definition["type"], "function")
            function = definition["function"]
            self.assertIn("name", function)
            self.assertIn("description", function)
            self.assertEqual(function["parameters"]["type"], "object")

    async def test_call_returns_result_text(self):
        client = McpToolClient(self.cmd, cwd=str(PY_ROOT))
        try:
            text = await client.call("filesystem_read_file",
                                     {"path": "hello.txt"})
        finally:
            await client.aclose()
        self.assertEqual(text, "hello world\n")

    async def test_call_rejected_path_raises(self):
        client = McpToolClient(self.cmd, cwd=str(PY_ROOT))
        try:
            with self.assertRaises(McpToolError):
                await client.call("filesystem_read_file",
                                  {"path": "../fora.txt"})
        finally:
            await client.aclose()

    async def test_call_unknown_tool_raises(self):
        client = McpToolClient(self.cmd, cwd=str(PY_ROOT))
        try:
            with self.assertRaises(McpToolError):
                await client.call("nao_existe", {})
        finally:
            await client.aclose()

    async def test_database_tools_registered_only_when_env_present(self):
        # env isolado: sem MCP_DATABASE_URL nao ha tools de banco
        client = McpToolClient(self.cmd, env={}, cwd=str(PY_ROOT))
        try:
            names = {d["function"]["name"] for d in await client.list_tool_defs()}
        finally:
            await client.aclose()
        self.assertNotIn("database_query", names)
        self.assertNotIn("redis_get", names)

        # com a variavel de ambiente as tools de banco aparecem (sem conectar)
        client = McpToolClient(self.cmd,
                               env={"MCP_DATABASE_URL":
                                    "postgresql://localhost/test_db"},
                               cwd=str(PY_ROOT))
        try:
            names = {d["function"]["name"] for d in await client.list_tool_defs()}
        finally:
            await client.aclose()
        self.assertIn("database_query", names)
        self.assertIn("database_list_tables", names)
        self.assertIn("database_describe_table", names)
        self.assertNotIn("redis_get", names)

    async def test_redis_tools_registered_only_when_env_present(self):
        client = McpToolClient(self.cmd,
                               env={"MCP_REDIS_URL": "redis://localhost:6379/0"},
                               cwd=str(PY_ROOT))
        try:
            names = {d["function"]["name"] for d in await client.list_tool_defs()}
        finally:
            await client.aclose()
        self.assertIn("redis_get", names)
        self.assertIn("redis_scan", names)
        self.assertIn("redis_type", names)
        self.assertIn("redis_info", names)
        self.assertNotIn("database_query", names)

    async def test_aclose_is_idempotent(self):
        client = McpToolClient(self.cmd, cwd=str(PY_ROOT))
        await client.list_tool_defs()
        await client.aclose()
        await client.aclose()
