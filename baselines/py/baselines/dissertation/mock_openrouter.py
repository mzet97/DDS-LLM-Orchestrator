"""Servidor HTTP loopback compatível com OpenRouter para testes offline do EXP10/EXT2/EXP13.

Suporta todos os cenários do EXP10 sem custo externo:
- latência determinística (`delay_ms`);
- streaming SSE (`stream=true`) + corte abrupto de stream (`cut_stream_after_chunks`);
- injeção de erros HTTP transitórios (`fail_status`, `fail_first_n`, `fail_every`);
- fallback por modelo (`fail_models` retorna 503 para forçar cascata de fallback);
- custo real configurável (`cost_usd`) para testar reconciliação reserva vs real no ledger.
"""

from __future__ import annotations

import json
import threading
import time
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any


@dataclass
class MockOpenRouterState:
    delay_ms: float = 2.0
    cost_usd: float = 0.0001
    prompt_tokens: int = 16
    completion_tokens: int = 8
    fail_status: int = 0
    fail_first_n: int = 0
    fail_every: int = 0
    fail_models: set[str] = field(default_factory=set)
    cut_stream_after_chunks: int = 0
    stream_chunks: int = 3
    requests_received: int = 0
    requests_ok: int = 0
    requests_failed: int = 0
    history: list[dict[str, Any]] = field(default_factory=list)
    _lock: threading.Lock = field(default_factory=threading.Lock)

    def next_seq(self, payload: dict[str, Any]) -> int:
        with self._lock:
            self.requests_received += 1
            seq = self.requests_received
            self.history.append({
                "seq": seq,
                "model": payload.get("model", ""),
                "stream": bool(payload.get("stream", False)),
                "ts_ns": time.monotonic_ns(),
            })
            return seq


def make_handler(state: MockOpenRouterState):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, fmt: str, *args: Any) -> None:
            return

        def _send_json(self, code: int, obj: dict[str, Any]) -> None:
            raw = json.dumps(obj, ensure_ascii=False).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(raw)))
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(raw)

        def do_POST(self) -> None:  # noqa: N802
            length = int(self.headers.get("Content-Length", "0"))
            raw = self.rfile.read(length) if length > 0 else b"{}"
            try:
                payload = json.loads(raw.decode("utf-8"))
            except ValueError:
                self._send_json(400, {"error": {"message": "invalid json"}})
                return

            seq = state.next_seq(payload)
            model = str(payload.get("model", "mock/model"))
            is_stream = bool(payload.get("stream", False))

            if state.delay_ms > 0:
                time.sleep(state.delay_ms / 1000.0)

            should_fail = False
            fail_code = state.fail_status or 503
            if model in state.fail_models:
                should_fail = True
                fail_code = 503
            elif state.fail_first_n > 0 and seq <= state.fail_first_n:
                should_fail = True
            elif state.fail_every > 0 and seq % state.fail_every == 0:
                should_fail = True
            elif state.fail_status >= 400 and state.fail_first_n == 0 and state.fail_every == 0:
                should_fail = True

            if should_fail:
                with state._lock:
                    state.requests_failed += 1
                self._send_json(
                    fail_code,
                    {"error": {"message": f"injected http {fail_code} seq={seq}", "code": fail_code}},
                )
                return

            gen_id = f"gen-mock-{seq:06d}"
            if is_stream:
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Cache-Control", "no-cache")
                self.send_header("Connection", "close")
                self.end_headers()
                for idx in range(state.stream_chunks):
                    if state.cut_stream_after_chunks > 0 and idx >= state.cut_stream_after_chunks:
                        with state._lock:
                            state.requests_failed += 1
                        return
                    chunk_obj: dict[str, Any] = {
                        "id": gen_id,
                        "model": model,
                        "choices": [{
                            "index": 0,
                            "delta": {"content": f"chunk-{idx} "},
                            "finish_reason": "stop" if idx + 1 == state.stream_chunks else None,
                        }],
                    }
                    if idx + 1 == state.stream_chunks:
                        chunk_obj["usage"] = {
                            "prompt_tokens": state.prompt_tokens,
                            "completion_tokens": state.completion_tokens,
                            "total_tokens": state.prompt_tokens + state.completion_tokens,
                            "cost": state.cost_usd,
                        }
                    self.wfile.write(f"data: {json.dumps(chunk_obj)}\n\n".encode("utf-8"))
                    self.wfile.flush()
                self.wfile.write(b"data: [DONE]\n\n")
                self.wfile.flush()
                with state._lock:
                    state.requests_ok += 1
                return

            with state._lock:
                state.requests_ok += 1
            self._send_json(
                200,
                {
                    "id": gen_id,
                    "model": model,
                    "choices": [{
                        "index": 0,
                        "message": {"role": "assistant", "content": f"mock-ok-{seq}"},
                        "finish_reason": "stop",
                    }],
                    "usage": {
                        "prompt_tokens": state.prompt_tokens,
                        "completion_tokens": state.completion_tokens,
                        "total_tokens": state.prompt_tokens + state.completion_tokens,
                        "cost": state.cost_usd,
                    },
                },
            )

    return Handler


class _HighBacklogHTTPServer(ThreadingHTTPServer):
    request_queue_size = 512
    allow_reuse_address = True


class MockOpenRouterServer:
    def __init__(self, state: MockOpenRouterState | None = None) -> None:
        self.state = state or MockOpenRouterState()
        self._srv = _HighBacklogHTTPServer(("127.0.0.1", 0), make_handler(self.state))
        self.port = self._srv.server_address[1]
        self.base_url = f"http://127.0.0.1:{self.port}/v1"
        self._thread = threading.Thread(target=self._srv.serve_forever, daemon=True)

    def start(self) -> "MockOpenRouterServer":
        self._thread.start()
        return self

    def close(self) -> None:
        self._srv.shutdown()
        self._srv.server_close()

    def __enter__(self) -> "MockOpenRouterServer":
        return self.start()

    def __exit__(self, *exc: Any) -> None:
        self.close()
