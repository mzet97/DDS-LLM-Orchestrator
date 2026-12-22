#!/usr/bin/env python3
"""Sonda o formato da mensagem do provedor (sem imprimir conteudo).

Imprime apenas as CHAVES de `choices[0].message`, o tamanho do content e
se ha `reasoning`/`tool_calls` — nunca o texto. Serve para diagnosticar
respostas com content vazio.
"""
from __future__ import annotations

import json
import os
import sys

import httpx

MODEL = sys.argv[1] if len(sys.argv) > 1 else "z-ai/glm-5.3"
KEY = os.environ["OPENROUTER_API_KEY"]

payload = {
    "model": MODEL,
    "messages": [
        {"role": "system", "content": "Voce e um assistente. Responda em uma linha."},
        {"role": "user", "content": "Diga apenas: OK"},
    ],
    "max_tokens": 256,
    "temperature": 0.0,
    "stream": False,
    "provider": {"require_parameters": True, "allow_fallbacks": False},
}

r = httpx.post(
    "https://openrouter.ai/api/v1/chat/completions",
    json=payload,
    headers={"Authorization": f"Bearer {KEY}", "Content-Type": "application/json"},
    timeout=120,
)
print("status:", r.status_code)
body = r.json()
choice = (body.get("choices") or [{}])[0]
msg = choice.get("message") or {}
print("message keys:", sorted(msg.keys()))
content = msg.get("content")
print("content type:", type(content).__name__, "len:", len(content) if isinstance(content, str) else None)
print("has reasoning:", "reasoning" in msg, "len:", len(msg.get("reasoning") or "") if isinstance(msg.get("reasoning"), str) else None)
print("has tool_calls:", bool(msg.get("tool_calls")))
print("finish_reason:", choice.get("finish_reason"))
print("usage keys:", sorted((body.get("usage") or {}).keys()))
print("model:", body.get("model"))
