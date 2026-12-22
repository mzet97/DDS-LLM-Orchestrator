#!/usr/bin/env python3
"""Provedor OpenRouter MOCK e determinístico (loopback, sem rede e sem gasto).

Serve `POST /v1/chat/completions` (stream e não-stream) e `GET /v1/models`.
A resposta é DETERMINÍSTICA: função apenas do `model` pedido e do hash do
último conteúdo de usuário — o mesmo prompt devolve sempre o mesmo texto, o que
permite comparar braços (paridade M6) e rodar o A/B do O-4b sem inferência real.

Uso:
  python mock_openrouter.py --port 18080            # em foreground
  python mock_openrouter.py --port 0 --print-port   # porta efêmera

Opções:
  --hang-first N   os N primeiros requests ficam pendurados (cenário O-4b)
  --cost-microusd  custo reportado em `usage.cost` (default 500)
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

STATE = {"hits": 0, "hang_first": 0, "cost_microusd": 500}
LOCK = threading.Lock()


def deterministic_reply(model: str, last_user: str) -> str:
    digest = hashlib.sha256(f"{model}|{last_user}".encode("utf-8")).hexdigest()
    return f"RESPOSTA-DETERMINISTICA-{digest[:16]}"


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, fmt, *args):  # silêncio
        return

    def _send_json(self, payload: dict, status: int = 200) -> None:
        body = json.dumps(payload).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self) -> None:  # noqa: N802
        if self.path.rstrip("/").endswith("/models"):
            self._send_json(
                {
                    "data": [
                        {"id": "openai/gpt-6-luna", "context_length": 200000},
                        {"id": "deepseek/deepseek-v4.1-flash-1017"},
                        {"id": "z-ai/glm-5.3"},
                        {"id": "moonshotai/kimi-k3.1-pro"},
                        {"id": "google/gemini-4-carbon"},
                    ]
                }
            )
            return
        self._send_json({"error": {"code": "not_found"}}, status=404)

    def do_POST(self) -> None:  # noqa: N802
        length = int(self.headers.get("Content-Length", "0"))
        raw = self.rfile.read(length) if length else b"{}"
        try:
            body = json.loads(raw)
        except ValueError:
            self._send_json({"error": {"code": "bad_json"}}, status=400)
            return

        with LOCK:
            STATE["hits"] += 1
            hang = STATE["hits"] <= STATE["hang_first"]

        if hang:
            # segura a conexão para sempre (o cliente será morto no cenário)
            threading.Event().wait()
            return

        model = body.get("model", "desconhecido")
        messages = body.get("messages") or []
        last_user = ""
        for m in reversed(messages):
            if m.get("role") == "user":
                last_user = str(m.get("content", ""))
                break
        reply = deterministic_reply(model, last_user)
        # Registro OPCIONAL dos prompts recebidos (evidencia da montagem de
        # prompt de cada braco na paridade M6/G19). Nao muda o comportamento:
        # a resposta continua funcao apenas de (model, ultimo conteudo user).
        log_path = os.environ.get("MOCK_REQUEST_LOG")
        if log_path:
            with LOCK:
                with open(log_path, "a", encoding="utf-8") as fh:
                    fh.write(
                        json.dumps(
                            {
                                "model": model,
                                "stream": bool(body.get("stream")),
                                "messages": messages,
                                "reply": reply,
                            },
                            ensure_ascii=False,
                        )
                        + "\n"
                    )
        cost_usd = STATE["cost_microusd"] / 1_000_000

        if body.get("stream"):
            chunks = [
                {
                    "id": "gen-mock",
                    "model": model,
                    "choices": [{"delta": {"content": reply[: len(reply) // 2]}}],
                },
                {
                    "id": "gen-mock",
                    "model": model,
                    "choices": [
                        {
                            "delta": {"content": reply[len(reply) // 2 :]},
                            "finish_reason": "stop",
                        }
                    ],
                    "usage": {
                        "prompt_tokens": 11,
                        "completion_tokens": 7,
                        "total_tokens": 18,
                        "cost": cost_usd,
                    },
                },
            ]
            payload = "".join(f"data: {json.dumps(c)}\n\n" for c in chunks) + "data: [DONE]\n\n"
            data = payload.encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return

        self._send_json(
            {
                "id": "gen-mock",
                "model": model,
                "choices": [{"message": {"content": reply}, "finish_reason": "stop"}],
                "usage": {
                    "prompt_tokens": 11,
                    "completion_tokens": 7,
                    "total_tokens": 18,
                    "cost": cost_usd,
                },
            }
        )


def serve(port: int, hang_first: int, cost_microusd: int) -> ThreadingHTTPServer:
    STATE["hang_first"] = hang_first
    STATE["cost_microusd"] = cost_microusd
    return ThreadingHTTPServer(("127.0.0.1", port), Handler)


def main() -> None:
    p = argparse.ArgumentParser(prog="mock_openrouter")
    p.add_argument("--port", type=int, default=18080)
    p.add_argument("--hang-first", type=int, default=0)
    p.add_argument("--cost-microusd", type=int, default=500)
    p.add_argument("--print-port", action="store_true")
    args = p.parse_args()

    server = serve(args.port, args.hang_first, args.cost_microusd)
    if args.print_port:
        print(server.server_address[1], flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
