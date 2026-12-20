# Gate Linux (`cyclonedds 3.1.2` + Otimizações de Hot Path) — 2026-12-18

**Host:** VM `.62` (`192.168.1.62`, Ubuntu Linux 6.8.0-151-generic x86_64, `rustc 1.97.1`) — isolada (zero processos DDS na `.63`).
**Binding DDS:** `cyclonedds = "=3.1.2"`, `cyclonedds-build = "=3.1.2"`, `cyclonedds-rust-sys = "=1.2.2"`, `cyclonedds-src = 1.0.2` (`CYCLONEDDS_STATIC=1`), `rustix = 1.1.6`.

## 1. Resumo dos Testes Executados

- **Parte 1 (`bash tools/ws_test.sh` com `CARGO_PROFILE_DEV_DEBUG=0`):**
  - `orchestrator (dds)` build: PASS
  - `agent` (default + `dds`, incl. `agent_e2e`, `cloud_e2e`, `coalesce_dds`, `engine_overhead`, `o4b_observer` 2/2, `o4b_process` 1/1, `writer_reuse` 1/1): **PASS**
  - `benchmarks`, `client`, `context-store`, `control-panel`, `dds-contract` (27 default + 55 `dds`, incl. `t809_reproducibility` em `3.1.2`/`1.2.2`), `dds-dataspace`, `decision-router`, `det-responder`, `frontier-openai`, `frontier-runtime`, `llm-gateway`, `luna-planner`, `observability`, `openrouter`, `orch-common`, `orchestrator` (default + `dds`), `orchestrator-studio` (default): **PASS**
  - Descoberta corrigida na rodada: `crates/mcp-gateway/tests/executor_isolated.rs` (Unix-only) fixava `version: 2` ao carregar `policies.json` (v4), causando `VersionMismatch`. Corrigido para ler `"version"` dinamicamente do JSON.
  - Observação de disco: `orchestrator-studio (dds)` (múltiplos binários `kittest` GUI) esgotou o espaço livre de `/` (`48G`) quando somado ao cache `debug/` de todos os crates anteriores; limpo `debug/` antes da Parte 2.

- **Parte 2 (crates restantes default + `dds`, após correção de `executor_isolated.rs` e limpeza de `debug/`):**
  - `mcp-gateway` (default + `dds`, incl. `executor_isolated` 4/4 e `mcp_stdio` 4/4 com multiplexação concorrente fora de ordem): **PASS**
  - `policy-engine` (default + `dds`), `qos-nfcm`, `spike-interop` (default + `dds`), `studio-core`, `studio-node` (default + `dds`), `studio-ssh` (com `aws-lc-sys`), `workflow-engine` (default + `dds`): **PASS**

- **DDS Security (`dds,security` + OpenSSL em `cyclonedds 3.1.2`):**
  - `CYCLONEDDS_STATIC=1 cargo test -p dds-dataspace --features dds,security --test security_smoke -- --test-threads=1`: **2 passed / 0 failed** (`6,11 s` — `intruder_participant_is_rejected`, `secure_participants_exchange_sample`).

- **Clippy Perf Gate no Linux:**
  - `bash tools/ws_perf_clippy.sh dds-contract dds-dataspace agent client mcp-gateway llm-gateway workflow-engine frontier-runtime openrouter orchestrator`: **`WS_PERF_CLIPPY_WARNINGS=0`, `WS_PERF_CLIPPY_FAILED=0`**.
  - Evidência bruta: `PROFILING_LINUX_2026-12-18/perf_clippy.txt`.

## 2. Regra de Build Validada
- Em `src/rust`, **nunca** passar múltiplos `-p` juntos com `--features dds` (ex.: `cargo build --release --features dds -p A -p B`): o `agent` foi compilado sem a feature `dds` (caminho mock). Sempre compilar por crate: `CYCLONEDDS_STATIC=1 cargo build --release -p <crate> --features dds`.
