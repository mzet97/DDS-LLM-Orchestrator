"""Sobe o servidor deterministico local (backend do harness) numa porta fixa.

Uso: python -m baselines.backends.serve --port 18080

Escuta apenas 127.0.0.1; nenhuma inferencia paga e nenhuma rede externa.
Serve para medir os tres bracos (langgraph, maf, dds) contra o MESMO backend.
"""
from __future__ import annotations

import argparse
from http.server import ThreadingHTTPServer

from baselines.backends import deterministic_server as ds


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="baselines.backends.serve")
    parser.add_argument("--port", type=int, default=18080)
    parser.add_argument("--delay-ms", type=int, default=0)
    parser.add_argument("--capacity", type=int, default=16)
    args = parser.parse_args(argv)

    state = ds.State(delay_ms=args.delay_ms, capacity=args.capacity)
    server = ThreadingHTTPServer(("127.0.0.1", args.port), ds.make_handler(state))
    print(f"servidor deterministico em http://127.0.0.1:{args.port}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
