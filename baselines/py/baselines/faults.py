"""Harness de injecao de falhas OFFLINE (ER23).

Dois eixos, ambos deterministicos e sem rede alem de 127.0.0.1:

- **infraestrutura**: `make_faulty_handler` envolve o handler do servidor
  deterministico e injeta falhas HTTP por INDICE de chamada;
- **servico de LLM**: `faulty_llm_port` reaproveita `FaultyPort` (falha por
  estagio, ja existente em `ports.py`).

A agenda e por indice de chamada, nunca aleatoria: a mesma `FaultSpec` produz
sempre a mesma sequencia de falhas. Nenhuma chamada paga, nenhum DDS.
"""
from __future__ import annotations

import json
import socket
import threading
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from http.server import ThreadingHTTPServer

from baselines.backends import deterministic_server as ds
from baselines.ports import FaultyPort, LLMPort

INFRA_KINDS = ("http_503", "connection_reset", "truncated_body")


@dataclass(frozen=True)
class FaultSpec:
    """Agenda deterministica de falha de infraestrutura (indice 1-based)."""

    kind: str
    times: int = 1
    after: int = 0

    def __post_init__(self) -> None:
        if self.kind not in INFRA_KINDS:
            raise ValueError(f"kind desconhecido: {self.kind}")
        if self.times < 0 or self.after < 0:
            raise ValueError("times e after nao podem ser negativos")

    def hits(self, call_index: int) -> bool:
        """`call_index` e 1-based: a falha comeca em `after + 1`."""
        start = self.after + 1
        return start <= call_index < start + self.times


@dataclass
class FaultLog:
    """Registro das falhas efetivamente injetadas (ordem de ocorrencia)."""

    injected: list[dict] = field(default_factory=list)
    lock: threading.Lock = field(default_factory=threading.Lock)

    def record(self, call_index: int, kind: str) -> None:
        with self.lock:
            self.injected.append({"call_index": call_index, "kind": kind})


def make_faulty_handler(state: ds.State, spec: FaultSpec, log: FaultLog | None = None):
    """Handler do servidor deterministico com falha de infraestrutura por indice."""

    base = ds.make_handler(state)
    counter = {"n": 0}
    counter_lock = threading.Lock()

    class FH(base):
        def do_POST(self):
            with counter_lock:
                counter["n"] += 1
                index = counter["n"]
            if not spec.hits(index):
                return super().do_POST()
            if log is not None:
                log.record(index, spec.kind)
            if spec.kind == "http_503":
                return self._send(503, {"error": "fault injected"})
            if spec.kind == "connection_reset":
                self.close_connection = True
                try:
                    self.connection.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass
                self.connection.close()
                return None
            # truncated_body: Content-Length maior que o corpo escrito
            body = json.dumps({"choices": [{"message": {"content": "truncado"}}]}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body) * 2))
            self.end_headers()
            self.wfile.write(body[: len(body) // 2])
            self.wfile.flush()
            self.close_connection = True
            try:
                self.connection.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            self.connection.close()
            return None

    return FH


def faulty_llm_port(inner: LLMPort, stage: str, times: int = 1) -> FaultyPort:
    """Eixo de servico de LLM: falha deterministica por estagio."""

    return FaultyPort(inner, fail_on_stage=stage, times=times)


def run_offline_fault_probe(spec: FaultSpec, calls: int = 4,
                            state: ds.State | None = None,
                            timeout_s: float = 5.0) -> dict:
    """Sobe o servidor deterministico com a agenda de falha e observa os resultados.

    Offline: apenas 127.0.0.1, sem provedor de inferencia e sem DDS.
    """

    state = state or ds.State()
    log = FaultLog()
    server = ThreadingHTTPServer(("127.0.0.1", 0), make_faulty_handler(state, spec, log))
    port = server.server_address[1]
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    outcomes: list[dict] = []
    try:
        for index in range(1, calls + 1):
            payload = json.dumps({
                "messages": [{"role": "user", "content": f"probe-{index}"}],
                "bench": {"stage": "A"},
            }).encode()
            request = urllib.request.Request(
                f"http://127.0.0.1:{port}/v1/chat/completions",
                data=payload,
                headers={"Content-Type": "application/json"},
            )
            try:
                with urllib.request.urlopen(request, timeout=timeout_s) as response:
                    body = response.read()
                    outcomes.append({"call_index": index, "result": "ok",
                                     "status": response.status, "bytes": len(body)})
            except urllib.error.HTTPError as exc:
                outcomes.append({"call_index": index, "result": "http_error",
                                 "status": exc.code})
            except Exception as exc:  # connection_reset / corpo truncado
                outcomes.append({"call_index": index, "result": type(exc).__name__})
    finally:
        server.shutdown()
        server.server_close()
    return {
        "spec": {"kind": spec.kind, "times": spec.times, "after": spec.after},
        "outcomes": outcomes,
        "injected": log.injected,
        "network": "loopback",
        "paid_calls": False,
    }
