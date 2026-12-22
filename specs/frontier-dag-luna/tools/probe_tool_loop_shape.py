#!/usr/bin/env python3
"""Sonda o formato das mensagens de um laco de turnos com tools.

Imprime, por turno, apenas finish_reason e TAMANHOS (content, reasoning,
tool_calls) — nunca o texto. Serve para diagnosticar turno final vazio.
"""
from __future__ import annotations

import asyncio
import json
import os
import sys

import httpx

sys.path.insert(0, "/home/agent/frontier-verify/src/rust/baselines/py")

from baselines.mcp.client import McpToolClient  # noqa: E402

KEY = os.environ["OPENROUTER_API_KEY"]
MODEL = sys.argv[1] if len(sys.argv) > 1 else "z-ai/glm-5.3"
MAX_TOKENS = int(sys.argv[2]) if len(sys.argv) > 2 else 4096
MCP_PY = os.environ.get("MCP_PY", "/home/agent/.cache/tese-venv-mcp/bin/python")
SANDBOX = os.environ.get("SANDBOX", "/home/agent/.cache/tese-sandbox")
CWD = "/home/agent/frontier-verify/src/rust/baselines/py"
PROMPT = ("/home/agent/frontier-verify/src/rust/baselines/py/baselines/"
          "prompts/real/analista_especialista_v1.txt")
CASES = ("/home/agent/frontier-verify/src/rust/baselines/py/baselines/"
         "fixtures/cases_real.jsonl")


def entry() -> str:
    with open(CASES, encoding="utf-8") as fh:
        for line in fh:
            if line.strip():
                c = json.loads(line)
                if c["id"] == "real-01":
                    return c["entry"]
    raise SystemExit("caso real-01 nao encontrado")


async def main() -> int:
    client = McpToolClient(
        [MCP_PY, "-m", "baselines.mcp.server", "--root", SANDBOX], cwd=CWD)
    try:
        defs = await client.list_tool_defs()
        with open(PROMPT, encoding="utf-8") as fh:
            system = fh.read()
        messages = [
            {"role": "system", "content": system},
            {"role": "user", "content": f"ENTRADA: {entry()}"},
        ]
        max_turns = int(sys.argv[3]) if len(sys.argv) > 3 else 8
        for turn in range(max_turns):
            payload = {
                "model": MODEL,
                "messages": messages,
                "tools": defs,
                "max_tokens": MAX_TOKENS,
                "temperature": 0.0,
                "stream": False,
                "provider": {"require_parameters": True, "allow_fallbacks": False},
            }
            r = httpx.post(
                "https://openrouter.ai/api/v1/chat/completions",
                json=payload,
                headers={"Authorization": f"Bearer {KEY}",
                         "Content-Type": "application/json"},
                timeout=300,
            )
            body = r.json()
            ch = (body.get("choices") or [{}])[0]
            msg = ch.get("message") or {}
            content = msg.get("content")
            reasoning = msg.get("reasoning")
            tcs = msg.get("tool_calls") or []
            usage = body.get("usage") or {}
            print(
                f"turno {turn}: finish={ch.get('finish_reason')} "
                f"content_len={len(content) if isinstance(content, str) else content!r} "
                f"reasoning_len={len(reasoning) if isinstance(reasoning, str) else reasoning!r} "
                f"tool_calls={len(tcs)} "
                f"tokens={usage.get('prompt_tokens')}/{usage.get('completion_tokens')}"
            )
            if not tcs:
                break
            messages.append({"role": "assistant",
                             "content": content or "", "tool_calls": tcs})
            for tc in tcs:
                fn = tc.get("function") or {}
                try:
                    args = json.loads(fn.get("arguments") or "{}")
                except json.JSONDecodeError:
                    args = {}
                out = await client.call(fn.get("name", ""), args)
                limit = int(sys.argv[4]) if len(sys.argv) > 4 else 6000
                messages.append({"role": "tool", "tool_call_id": tc.get("id", ""),
                                 "content": out[:limit]})
    finally:
        await client.aclose()
    return 0


if __name__ == "__main__":
    raise SystemExit(asyncio.run(main()))
