"""Testes do proxy de captura (B4 / residual de FIX17)."""

import json
import threading
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from baselines.backends import capture_proxy as cp


def _upstream() -> ThreadingHTTPServer:
    class H(BaseHTTPRequestHandler):
        def log_message(self, *args):  # noqa: D401 — silencioso
            pass

        def do_POST(self):  # noqa: N802 — API do http.server
            length = int(self.headers.get("Content-Length", 0))
            self.rfile.read(length)
            body = json.dumps({"choices": [{"message": {"content": "ok"}}]}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    return ThreadingHTTPServer(("127.0.0.1", 0), H)


def test_proxy_registra_a_forma_canonica_e_repassa(tmp_path):
    upstream = _upstream()
    threading.Thread(target=upstream.serve_forever, daemon=True).start()
    out = tmp_path / "capture.jsonl"
    proxy = ThreadingHTTPServer(
        ("127.0.0.1", 0),
        cp.make_handler(upstream.server_address[1], out, threading.Lock()),
    )
    threading.Thread(target=proxy.serve_forever, daemon=True).start()
    port = proxy.server_address[1]

    payload = json.dumps({
        "model": "m",
        "messages": [{"role": "user", "content": "oi"}],
        "max_tokens": 8,
    }).encode()
    request = urllib.request.Request(
        f"http://127.0.0.1:{port}/v1/chat/completions",
        data=payload,
        headers={"Content-Type": "application/json"},
    )
    with urllib.request.urlopen(request, timeout=10) as response:
        assert response.status == 200
        assert json.loads(response.read())["choices"][0]["message"]["content"] == "ok"

    proxy.shutdown()
    proxy.server_close()
    upstream.shutdown()
    upstream.server_close()

    records = [
        json.loads(line)
        for line in out.read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    assert len(records) == 1
    assert records[0]["path"] == "/v1/chat/completions"
    assert records[0]["normalized"]["model"] == "m"
    assert records[0]["normalized"]["max_tokens"] == 8
    assert records[0]["normalized"]["messages"][0]["role"] == "user"
    assert records[0]["message_order"]
