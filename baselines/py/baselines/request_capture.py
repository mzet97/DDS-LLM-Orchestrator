"""Captura e comparação das requisições HTTP efetivamente enviadas (FIX17).

Um servidor mock compatível com o contrato do OpenRouter registra o **corpo
serializado** de cada requisição (sem segredos) e responde de forma
determinística. O comparador verifica, entre os braços:

- modelo pedido e resolvido;
- roles, conteúdo e **ordem** das mensagens;
- limites (max_tokens), temperatura, top_p;
- streaming, response_format, ferramentas e tool_choice;
- roteamento (provider) e política de retry observável.

Divergências são reportadas e explicadas; campos que diferem por natureza do
framework entram como "diferença documentada" quando listados em `documented`.

Nenhuma inferência real: o servidor é local e determinístico.
"""

from __future__ import annotations

import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any

# Campos que PRECISAM ser iguais entre os braços na mesma condição.
MUST_MATCH = (
    "model",
    "messages",
    "max_tokens",
    "temperature",
    "top_p",
    "stream",
    "response_format",
    "tools",
    "tool_choice",
)

# Campos que podem diferir por natureza do framework (documentados).
DEFAULT_DOCUMENTED = ("provider", "user", "metadata", "route", "transforms")


class CaptureServer:
    """Servidor mock que registra os corpos recebidos (sem segredos)."""

    def __init__(self) -> None:
        self.requests: list[dict[str, Any]] = []
        self._lock = threading.Lock()
        outer = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):  # noqa: D401 — silencioso
                return

            def do_POST(self):  # noqa: N802 — API do http.server
                length = int(self.headers.get("Content-Length", "0"))
                raw = self.rfile.read(length) if length else b"{}"
                try:
                    body = json.loads(raw.decode("utf-8"))
                except Exception:  # noqa: BLE001 — registra cru
                    body = {"__unparsed__": raw.decode("utf-8", "replace")}
                with outer._lock:
                    outer.requests.append(
                        {
                            "path": self.path,
                            # nunca registrar Authorization nem headers de credencial
                            "content_type": self.headers.get("Content-Type", ""),
                            "body": body,
                        }
                    )
                payload = json.dumps(
                    {
                        "id": "capture-1",
                        "object": "chat.completion",
                        "choices": [
                            {
                                "index": 0,
                                "message": {"role": "assistant", "content": "RESPOSTA-DETERMINISTICA"},
                                "finish_reason": "stop",
                            }
                        ],
                        "usage": {
                            "prompt_tokens": 10,
                            "completion_tokens": 5,
                            "total_tokens": 15,
                            "cost": 0.000001,
                        },
                    }
                ).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

        self._server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)

    def __enter__(self) -> "CaptureServer":
        self._thread.start()
        return self

    def __exit__(self, *exc) -> None:
        self._server.shutdown()
        self._server.server_close()

    @property
    def url(self) -> str:
        host, port = self._server.server_address[:2]
        return f"http://{host}:{port}/api/v1"


def normalize(body: dict[str, Any]) -> dict[str, Any]:
    """Forma canônica da requisição para comparação."""
    messages = []
    for m in body.get("messages", []) or []:
        if isinstance(m, dict):
            messages.append({"role": m.get("role"), "content": m.get("content")})
        else:
            messages.append({"role": None, "content": m})
    return {
        "model": body.get("model"),
        "messages": messages,
        "max_tokens": body.get("max_tokens"),
        "temperature": body.get("temperature"),
        "top_p": body.get("top_p"),
        "stream": bool(body.get("stream", False)),
        "response_format": body.get("response_format"),
        "tools": body.get("tools"),
        "tool_choice": body.get("tool_choice"),
        "provider": body.get("provider"),
    }


def _describe(field: str, a: Any, b: Any) -> str:
    return f"{field}: {json.dumps(a, ensure_ascii=False)} != {json.dumps(b, ensure_ascii=False)}"


def compare_requests(
    arms: dict[str, dict[str, Any]],
    documented: tuple[str, ...] = DEFAULT_DOCUMENTED,
) -> tuple[list[str], list[str]]:
    """Devolve (divergências, diferenças documentadas).

    `arms`: {nome_do_braco: corpo_da_requisicao}.
    """
    if not arms:
        return (["nenhum braço informado"], [])
    names = list(arms)
    reference_name = names[0]
    reference = normalize(arms[reference_name])

    divergences: list[str] = []
    documented_diffs: list[str] = []

    for name in names[1:]:
        other = normalize(arms[name])
        for field in MUST_MATCH:
            if reference[field] != other[field]:
                divergences.append(f"{name} vs {reference_name}: " + _describe(field, reference[field], other[field]))
        for field in documented:
            if reference.get(field) != other.get(field):
                documented_diffs.append(
                    f"{name} vs {reference_name}: " + _describe(field, reference.get(field), other.get(field))
                )
    return (divergences, documented_diffs)


def message_order(body: dict[str, Any]) -> list[str]:
    return [m.get("role") for m in body.get("messages", []) if isinstance(m, dict)]
