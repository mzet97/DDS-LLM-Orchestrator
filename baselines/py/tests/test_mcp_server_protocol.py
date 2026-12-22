"""Testes do servidor MCP dos baselines (MCP-*) — protocolo real sobre stdio.

O servidor sobe como SUBPROCESSO e o teste fala JSON-RPC de verdade (uma
mensagem JSON por linha, como manda o transporte stdio do MCP). Assim o teste
valida o protocolo (initialize / notifications/initialized / tools/list /
tools/call) e nao apenas a API interna do SDK.

As tools de banco NAO sao exercitadas aqui (exigem banco real); a validacao
somente-leitura vive em tests/test_mcp_readonly_sql.py.

Rodar: python -m unittest discover -s src/rust/baselines/py -t src/rust/baselines/py
"""

from __future__ import annotations

import json
import os
import queue
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path

PY_ROOT = Path(__file__).resolve().parents[1]

PROTOCOL_VERSION = "2025-06-18"
TIMEOUT_S = 30.0

FS_TOOLS = ("filesystem_read_file", "filesystem_list_directory",
            "filesystem_search_text")


class RawMcpServer:
    """Cliente JSON-RPC minimo sobre o stdio do servidor MCP."""

    def __init__(self, root: Path, env_extra: dict | None = None):
        self.root = Path(root)
        self.env_extra = dict(env_extra or {})
        self.proc: subprocess.Popen | None = None
        self._next_id = 0
        self._lines: queue.Queue = queue.Queue()
        self._stderr = None

    # ---------- ciclo de vida ----------
    def start(self) -> dict:
        env = dict(os.environ)
        existing = env.get("PYTHONPATH")
        env["PYTHONPATH"] = str(PY_ROOT) + (
            os.pathsep + existing if existing else "")
        env.update(self.env_extra)
        self._stderr = tempfile.TemporaryFile(mode="w+", encoding="utf-8",
                                             errors="replace")
        self.proc = subprocess.Popen(
            [sys.executable, "-m", "baselines.mcp.server", "--root",
             str(self.root)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self._stderr,
            text=True, encoding="utf-8", cwd=str(PY_ROOT), env=env, bufsize=1,
        )
        threading.Thread(target=self._pump, daemon=True).start()
        result = self.request("initialize", {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "baselines-test", "version": "0.1"},
        })
        self.notify("notifications/initialized")
        return result

    def stop(self) -> None:
        if self.proc is None:
            return
        try:
            if self.proc.stdin:
                self.proc.stdin.close()
            self.proc.wait(timeout=10)
        except Exception:
            self.proc.kill()
        finally:
            self.proc = None
            if self._stderr is not None:
                try:
                    self._stderr.close()
                except Exception:
                    pass
                self._stderr = None

    def stderr_text(self) -> str:
        if self._stderr is None:
            return ""
        self._stderr.seek(0)
        return self._stderr.read()

    # ---------- JSON-RPC ----------
    def _pump(self) -> None:
        assert self.proc is not None and self.proc.stdout is not None
        for line in self.proc.stdout:
            self._lines.put(line)
        self._lines.put(None)

    def _next_message(self) -> dict:
        try:
            line = self._lines.get(timeout=TIMEOUT_S)
        except queue.Empty:
            raise AssertionError(
                "timeout esperando mensagem do servidor; stderr=" +
                self.stderr_text()[:2000])
        if line is None:
            raise AssertionError("servidor encerrou stdout; stderr=" +
                                 self.stderr_text()[:2000])
        return json.loads(line)

    def _send(self, message: dict) -> None:
        assert self.proc is not None and self.proc.stdin is not None
        self.proc.stdin.write(json.dumps(message) + "\n")
        self.proc.stdin.flush()

    def notify(self, method: str, params: dict | None = None) -> None:
        message = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            message["params"] = params
        self._send(message)

    def request(self, method: str, params: dict | None = None) -> dict:
        self._next_id += 1
        request_id = self._next_id
        message = {"jsonrpc": "2.0", "id": request_id, "method": method}
        if params is not None:
            message["params"] = params
        self._send(message)
        while True:
            received = self._next_message()
            if received.get("id") == request_id:
                return received

    # ---------- helpers de alto nivel ----------
    def list_tools(self) -> list[dict]:
        response = self.request("tools/list")
        if "error" in response:
            raise AssertionError("tools/list falhou: " + json.dumps(response))
        return response["result"]["tools"]

    def call_tool(self, name: str, arguments: dict) -> tuple[str, bool]:
        """Devolve (texto, is_error) — is_error True tanto para resultado MCP
        com isError quanto para erro JSON-RPC de protocolo."""
        response = self.request("tools/call", {"name": name,
                                               "arguments": arguments})
        if "error" in response:
            return str(response["error"].get("message", "")), True
        result = response["result"]
        text = "".join(part.get("text", "") for part in result.get("content", [])
                       if part.get("type") == "text")
        return text, bool(result.get("isError"))


def _make_root(base: Path) -> Path:
    root = base / "root"
    (root / "sub").mkdir(parents=True)
    (root / "hello.txt").write_bytes(b"hello world\n")
    (root / "data.txt").write_bytes(b"alpha\nbeta\ngamma\n")
    (root / "sub" / "nested.txt").write_bytes(b"nested\n")
    return root


class McpServerProtocolTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls._tmp = tempfile.TemporaryDirectory()
        base = Path(cls._tmp.name)
        cls.base = base
        cls.root = _make_root(base)
        cls.server = RawMcpServer(cls.root)
        cls.init = cls.server.start()

    @classmethod
    def tearDownClass(cls) -> None:
        cls.server.stop()
        cls._tmp.cleanup()

    # ---------- handshake ----------
    def test_initialize_advertises_tools_capability(self):
        self.assertNotIn("error", self.init, self.init)
        result = self.init["result"]
        self.assertIn("protocolVersion", result)
        self.assertIn("tools", result["capabilities"])
        self.assertTrue(result["serverInfo"]["name"])

    def test_tools_list_exposes_only_read_only_filesystem_tools(self):
        tools = self.server.list_tools()
        names = {tool["name"] for tool in tools}
        for expected in FS_TOOLS:
            self.assertIn(expected, names)
        # somente leitura: nenhuma tool de escrita
        forbidden = [n for n in names
                     if any(w in n for w in ("write", "delete", "remove",
                                            "create", "update", "exec"))]
        self.assertFalse(forbidden, f"tools de escrita expostas: {names}")
        # o nome MCP usa underscore (o nome do barramento DDS usa ponto)
        self.assertFalse([n for n in names if "." in n], names)
        for tool in tools:
            schema = tool["inputSchema"]
            self.assertEqual(schema["type"], "object")
            self.assertIn("path", schema["properties"])

    # ---------- filesystem_read_file ----------
    def test_read_file_returns_content(self):
        text, is_error = self.server.call_tool(
            "filesystem_read_file", {"path": "hello.txt"})
        self.assertFalse(is_error, text)
        self.assertEqual(text, "hello world\n")

    def test_read_file_rejects_parent_traversal(self):
        text, is_error = self.server.call_tool(
            "filesystem_read_file", {"path": "../fora.txt"})
        self.assertTrue(is_error, "travessia de diretorio deveria ser recusada")
        self.assertIn("..", text)

    def test_read_file_rejects_absolute_path(self):
        absolute = str((self.base / "fora.txt").resolve())
        text, is_error = self.server.call_tool(
            "filesystem_read_file", {"path": absolute})
        self.assertTrue(is_error, "caminho absoluto deveria ser recusado")
        self.assertIn("absoluto", text.lower())

    def test_read_file_rejects_symlink_escaping_root(self):
        outside = self.base / "fora.txt"
        outside.write_bytes(b"segredo\n")
        link = self.root / "atalho.txt"
        try:
            os.symlink(outside, link)
        except (OSError, NotImplementedError) as exc:
            self.skipTest(f"symlink indisponivel neste host: {exc}")
        text, is_error = self.server.call_tool(
            "filesystem_read_file", {"path": "atalho.txt"})
        self.assertTrue(is_error, "symlink para fora da raiz deveria ser recusado")
        self.assertNotIn("segredo", text)

    def test_read_file_enforces_size_cap(self):
        big = self.root / "grande.bin"
        big.write_bytes(b"x" * (2 * 1024 * 1024))
        text, is_error = self.server.call_tool(
            "filesystem_read_file", {"path": "grande.bin"})
        self.assertTrue(is_error, "arquivo acima de 1 MiB deveria ser recusado")
        self.assertIn("limite", text.lower())

    # ---------- filesystem_list_directory ----------
    def test_list_directory_reports_name_type_and_size(self):
        text, is_error = self.server.call_tool(
            "filesystem_list_directory", {"path": "."})
        self.assertFalse(is_error, text)
        entries = json.loads(text)
        by_name = {entry["name"]: entry for entry in entries}
        self.assertIn("hello.txt", by_name)
        self.assertIn("sub", by_name)
        self.assertEqual(by_name["hello.txt"]["type"], "file")
        self.assertEqual(by_name["hello.txt"]["size"], len("hello world\n"))
        self.assertEqual(by_name["sub"]["type"], "dir")

    def test_list_directory_rejects_traversal(self):
        text, is_error = self.server.call_tool(
            "filesystem_list_directory", {"path": ".."})
        self.assertTrue(is_error, text)
        self.assertIn("..", text)

    # ---------- filesystem_search_text ----------
    def test_search_text_literal_reports_line_and_snippet(self):
        text, is_error = self.server.call_tool(
            "filesystem_search_text", {"path": ".", "pattern": "beta"})
        self.assertFalse(is_error, text)
        payload = json.loads(text)
        self.assertEqual(len(payload["matches"]), 1)
        match = payload["matches"][0]
        self.assertEqual(match["line"], 2)
        self.assertEqual(match["text"], "beta")
        self.assertEqual(match["path"], "data.txt")

    def test_search_text_accepts_regex(self):
        text, is_error = self.server.call_tool(
            "filesystem_search_text", {"path": "data.txt",
                                       "pattern": r"b\w+a",
                                       "use_regex": True})
        self.assertFalse(is_error, text)
        payload = json.loads(text)
        self.assertEqual([m["line"] for m in payload["matches"]], [2])

    def test_search_text_honours_max_results(self):
        text, is_error = self.server.call_tool(
            "filesystem_search_text", {"path": ".", "pattern": "a",
                                       "max_results": 1})
        self.assertFalse(is_error, text)
        payload = json.loads(text)
        self.assertEqual(len(payload["matches"]), 1)
        self.assertTrue(payload["truncated"])
