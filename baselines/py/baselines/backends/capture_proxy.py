"""Proxy de captura: registra o corpo HTTP de cada braco e repassa ao upstream.

Fecha o residual de FIX17 (captura ponta a ponta das requisicoes por braco):
os tres bracos apontam para este proxy, que registra o corpo serializado de
cada POST e repassa ao servidor deterministico (ou a outro upstream).

Uso:
    python -m baselines.backends.capture_proxy --port 18081 \
        --upstream 18080 --out /tmp/capture.jsonl

O que e gravado: `path`, `user_agent` e a forma canonica de
`request_capture.normalize` (model, messages com role+content, max_tokens,
temperature, top_p, stream, response_format, tools, tool_choice, provider).
Nenhum cabecalho de autenticacao e gravado (so o User-Agent). O conteudo das
mensagens entra no registro — use apenas com prompts de fixture.
"""
from __future__ import annotations

import argparse
import json
import threading
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from baselines import request_capture as rc


def make_handler(upstream_port: int, out_path: Path, lock: threading.Lock):
    class H(BaseHTTPRequestHandler):
        def log_message(self, *args):  # noqa: D401 — silencioso
            pass

        def do_POST(self):  # noqa: N802 — API do http.server
            length = int(self.headers.get("Content-Length", 0))
            raw = self.rfile.read(length) if length else b"{}"
            try:
                body = json.loads(raw or b"{}")
            except ValueError:
                body = {"_raw_len": len(raw)}
            record = {
                "path": self.path,
                "user_agent": self.headers.get("User-Agent", ""),
                "normalized": rc.normalize(body) if isinstance(body, dict) else {},
                "message_order": rc.message_order(body) if isinstance(body, dict) else [],
            }
            with lock:
                with out_path.open("a", encoding="utf-8") as handle:
                    handle.write(json.dumps(record, ensure_ascii=False) + "\n")

            request = urllib.request.Request(
                f"http://127.0.0.1:{upstream_port}{self.path}",
                data=raw,
                headers={"Content-Type": "application/json"},
                method="POST",
            )
            try:
                with urllib.request.urlopen(request, timeout=30) as response:
                    payload = response.read()
                    status = response.status
            except urllib.error.HTTPError as exc:
                payload = exc.read()
                status = exc.code
            except OSError as exc:
                payload = json.dumps({"error": str(exc)}).encode()
                status = 502
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

    return H


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="baselines.backends.capture_proxy")
    parser.add_argument("--port", type=int, default=18081)
    parser.add_argument("--upstream", type=int, default=18080)
    parser.add_argument("--out", required=True)
    args = parser.parse_args(argv)

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    lock = threading.Lock()
    server = ThreadingHTTPServer(
        ("127.0.0.1", args.port), make_handler(args.upstream, out_path, lock))
    print(f"proxy de captura em http://127.0.0.1:{args.port} -> {args.upstream}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
