# DDS-LLM-Orchestrator (Rust)

A data-centric, low-latency orchestration framework for LLM agents built in **Rust** over **OMG DDS (CycloneDDS `=3.2.2`)** instead of point-to-point HTTP hops.

> **Version:** `0.4.0` · **Workspace:** 26 Rust crates (Edition 2021, Rust ≥ 1.89) · **DDS Contract:** 19 canonical topics (`OrchestratorV4.idl` + `OrchestratorDDS.idl`) + opt-in Workflow Planning topics (`v1`/`v2`/`v3`) · **Semantics:** *at-least-once* with Rendezvous HRW Fast-Confirm & `Ownership::Exclusive`.

## Architectural Highlights

- **DDS Data Plane (zero central broker):** Tasks, outputs, agent heartbeats, policies, tool calls, and traces flow over **19 canonical DDS topics** using CycloneDDS (`=3.2.2`) with `SharedWaitSet`, sharded `DashMap` caches, `WriterPool` zero-copy loans (`write_output_loan`), and explicit WHC garbage collection (`dispose`/`unregister_instance`).
- **HRW Fast-Confirm Claiming:** Agents claim `PENDING` tasks directly off `Tasks` using deterministic Rendezvous Hashing (HRW) over live `AgentRegistry` peers (`AGENT_CONFIRM_DELAY_MS=0` for the primary owner, bounded backoff for backups) plus `Ownership::Exclusive` arbitration.
- **Caller-Defined QoS (ADR-01):** QoS profiles (`LowCost`, `Balanced`, `Critical`, `Failover`, `StreamLike`) are **always chosen explicitly by the caller/user** — never inferred by an AI model.
- **Cloud Inference Plane M1 (`openrouter` + `llm-gateway` + `policy-engine`):** Versioned model catalog (`config/models.openrouter.toml`, planner `openai/gpt-6-luna` + 4 tiers: `low` `deepseek/deepseek-v4.1-flash-1017`, `medium` `z-ai/glm-5.3`, `advanced` `moonshotai/kimi-k3.1-pro`, `ultra` `google/gemini-4-carbon`), deny-by-default `Security.PolicySnapshot` governance, and an authoritative SQLite financial `Ledger` (fail-closed pre-call reservation + reconciliation).
- **Frontier DAG Planning (`luna-planner` + `frontier-runtime` + `workflow-engine`):** Strict JSON Schema DAG proposals validated deterministically (cycle checks, allowlisted tools, token budgets, SQLite WAL transactional journal with `IN_DOUBT` recovery).
- **Native Desktop & Web Operations (Linux + Windows):**
  - **`orchestrator-studio` (`studio`):** 14-screen `egui` desktop GUI for discovery, Cloud M1 & GGUF catalog auditing, inference chat, workflow A→B→C, topology, and governance.
  - **`control-panel` (`control-panel`):** Native `axum` web supervisor + dashboard + Cargo/dissertation test runner + SSE chat.

```
Client / Studio / Control Panel
   │ (DDS Tasks / submit-daemon / HTTP API)
   ▼
DDS Data Space (19 canonical topics · CycloneDDS 3.2.2 · SharedWaitSet)
   ├── orchestrator        (passive monitor / reaper / TTL / HTTP gateway)
   ├── agent (×N, HRW)     (claims PENDING → executes via dds-gateway / cloud / mock / http)
   ├── llm-gateway         (DDS ↔ OpenRouter M1 egress, SQLite Ledger, fail-closed policy)
   ├── policy-engine       (deny-by-default Security.PolicySnapshot authority)
   ├── mcp-gateway         (sandboxed JSON-RPC stdio MCP tools over ToolCall.Request)
   ├── observability       (Execution.Trace + QoS.* collectors)
   └── frontier-runtime / workflow-engine / luna-planner (DAG planning + SQLite WAL journal)
```

## Measured Dissertation Results (Phases 915–917)

Full reproducible evidence for Phases 915–917 lives in [`specs/915-dissertacao-experimentos/REPORT.md`](./specs/915-dissertacao-experimentos/REPORT.md) (with Phase 914 in [`specs/914-dds-e2-correcoes/`](./specs/914-dds-e2-correcoes/)).

| Experiment | Scope | Key Verified Result |
|---|---|---|
| **EXT0** | Functional equivalence (MAF × LangGraph × DDS) | **45/45** runs byte-identical across 3 workflows |
| **EXT1** | Deterministic A→B→C orchestration overhead | **6.21 ms** median (**111×** faster than pre-916; **−38.1%** vs LangGraph; TOST H1 equivalent vs MAF) |
| **EXT2** | Live cloud LLM (`deepseek-v4.1-flash-1017`, `n=30` × 2) | `no_tools` DDS overhead **4.34 ms (0.107%)** vs MAF `19.81 ms` & LangGraph `25.34 ms`; `with_mcp_fs` **4.90 ms (0.111%)**, 0 sandbox escapes |
| **EXT3** | Multi-client concurrency (`c=8`) | **224.0 wf/s** (**19.5×** speedup; **+10.3%** over MAF `203.0 wf/s`) |
| **EXT4** | Agent `kill -9` failover recovery | **20.98 ms** median (**106×** faster; 0 duplicates; TOST H3 equivalent) |
| **EXT-C** | Distributed claim contention (multi-agent) | **0 / 17,118** duplicate executions; **0.00%–0.11%** conflicts |
| **EXP5** | Multi-host `tc netem` loss (870 runs, 3 VMs) | **100%** delivery under `Reliable` vs **4%** under `BestEffort` |
| **EXP6-B** | Live DAG planner (`openai/gpt-6-luna`, 500 calls) | **100.0%** JSON Schema valid, **99.8%** DAG acyclicity, **100.0%** caller QoS preservation, **91.2%** exact 5/5 semantic fidelity |
| **EXP8** | Multi-host sustained throughput (`k=16`) | **184.6 rps** across 3 cluster hosts |
| **EXP10-B** | Cloud governance + SQLite Ledger (live OpenRouter) | **30/30** reconciled, live `403/no_snapshot` & `402/budget_exceeded` proven fail-closed |
| **EXP13-B** | Frontier DAG + `kill -9` + gateway restart (live) | **6/6** runs, **48/48** properties P1–P8 PASS |


## Campaign 919 (Phases A1–A5 · `v0.4.0` Optimizations & Native Rust DAG Executor)

Full reproducible audit artifacts live in [`specs/919-validade-escala-estabilidade/`](./specs/919-validade-escala-estabilidade/).

- **Native Rust Persistent DAG Executor (`wf-daemon`):** Isolated binary in `crates/client/src/bin/wf_daemon.rs` + `crates/client/src/dag_runner.rs` (NDJSON protocol over stdin/stdout, persistent DDS participant + `submit-daemon` mesh, zero per-workflow process spawn, 8/8 unit tests, 15/15 byte-identical E2E parity across all 4 arms).
- **Controlled 4-Arm Throughput (`c=8`, 3×80 workflows, isolated loopback):** `wf-daemon` achieves **302.37 wf/s** median (**9.33×** MAF `32.43 wf/s`, **3.74×** LangGraph `80.87 wf/s`, **+16.6%** over hybrid Python+`submit-daemon` `259.35 wf/s`).
- **Long-Run Stability (M1–M10b, 10,000 sequential workflows):** Eliminated CycloneDDS RHC phantom-writer memory retention under finite `Deadline` (`dds_rhc_default.c:546`) via `KeepAll + DurabilityService(KeepLast(1))`, tombstone drainage, `TerminalMaintenanceWheel`, O(log N) min-heap terminal eviction, and omitting periodic 10s deadline on immutable `TaskOutput` chunks (**0.00% RSS growth** on `agent`/`client`/`orchestrator`).
- **Rolling-Upgrade RxO Contract:** Because `Deadline` is an immutable RxO QoS policy in OMG DDS, clusters upgrading from `v0.3.0` to `v0.4.0` must **upgrade readers before writers** (or restart together).
- **Statistical Rigor:** Fixed `baselines/py/baselines/dissertation/stats.py` to support independent (unpaired) Welch TOST with Welch–Satterthwaite degrees of freedom when arm sample sizes differ or are unpaired.

## Prerequisites

- **Rust `≥ 1.89`** (`rustup show`; dev-only `egui_kittest` tests in `orchestrator-studio` require Rust `≥ 1.95`)
- **CMake `≥ 3.20`** + C compiler (only when enabling `--features dds`, which compiles CycloneDDS C)
- **Target dir outside SMB/CIFS:** Always set `CARGO_TARGET_DIR` to a local filesystem (e.g. `$HOME/.cache/tese-rust-target` on Linux, `%LOCALAPPDATA%\tese-rust-target` on Windows).

## Quick Start

### Linux (Full DDS Runtime)

```bash
export CARGO_TARGET_DIR="$HOME/.cache/tese-rust-target"
export CYCLONEDDS_STATIC=1

# Unit tests & checks per crate (workspace scripts avoid feature unification issues)
bash tools/ws_clippy.sh
bash tools/ws_test.sh

# Build core DDS binaries
cargo build --release --locked --features dds \
  -p orchestrator -p agent -p llm-gateway -p policy-engine -p client

# Run DDS loopback smoke (always serialize DDS tests with --test-threads=1)
cargo test --locked -p dds-dataspace --features dds -- --test-threads=1

# Run Desktop Studio (egui) or Web Control Panel (axum)
cargo run --release -p orchestrator-studio --bin studio --features dds
cargo run --release -p control-panel --bin control-panel --features dds
```

### Windows (Native Studio & Control Panel)

```powershell
# Desktop GUI (orchestrator-studio -> studio.exe)
.\scripts\run-studio.ps1 -Release

# Web Control Panel (control-panel -> http://127.0.0.1:5000)
.\scripts\run-control-panel.ps1 -Release -OpenBrowser

# Crate tests natively on Windows
$env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\tese-rust-target"
cargo test -p orchestrator-studio -p control-panel
```

Pass `-WithDds` to either PowerShell script when building with local CMake + MSVC + CycloneDDS.

### DDS Security (Local-Only Opt-In)

```bash
CYCLONEDDS_STATIC=1 cargo test -p dds-dataspace --features dds,security \
  --test security_smoke -- --test-threads=1
```

Test certificates live in `config/dds/security/` (test fixtures only — never reuse in production).

## Workspace Map (26 Crates)

| Group | Crates | Documentation |
|---|---|---|
| **Core Data Plane** | `orch-common`, `dds-contract`, `dds-dataspace` | [docs/crates/dds-dataspace.md](docs/crates/dds-dataspace.md) |
| **Orchestration & Agents** | `orchestrator`, `agent`, `client` | [docs/crates/agent.md](docs/crates/agent.md) · [client.md](docs/crates/client.md) |
| **Cloud Inference & Governance** | `openrouter`, `llm-gateway`, `policy-engine`, `mcp-gateway`, `context-store`, `observability` | [docs/crates/openrouter.md](docs/crates/openrouter.md) · [llm-gateway.md](docs/crates/llm-gateway.md) |
| **Frontier Planning & Workflows** | `luna-planner`, `frontier-runtime`, `workflow-engine`, `decision-router`, `frontier-openai` | [docs/crates/luna-planner.md](docs/crates/luna-planner.md) · [frontier-runtime.md](docs/crates/frontier-runtime.md) |
| **Operations UI (Linux + Windows)** | `orchestrator-studio`, `studio-core`, `studio-node`, `studio-ssh`, `control-panel` | [docs/studio-manual.md](docs/studio-manual.md) · [docs/crates/control-panel.md](docs/crates/control-panel.md) |
| **Benchmarks & Legacy QoS** | `benchmarks`, `det-responder`, `spike-interop`, `qos-nfcm` | [docs/crates/benchmarks.md](docs/crates/benchmarks.md) |

## Configuration

- **Model Catalog (M1):** [`config/models.openrouter.toml`](./config/models.openrouter.toml) (fail-closed: `live_requests_enabled = false`, `allow_model_fallback = false`, `require_budget = true`).
- **DDS Transport:** `CYCLONEDDS_URI=file:///path/to/cyclonedds.xml` (all processes in a test must share the same `CYCLONEDDS_URI` and domain ID `≤ 232`).
- **Secrets:** Never commit `.env` files or API keys. Cloud calls read `OPENROUTER_API_KEY` from the environment and require explicit opt-in flags plus budget/ledger caps.

## Documentation

- **[`docs/README.md`](./docs/README.md)** — Official PT-BR documentation hub covering all 26 crates.
- **[`docs/studio-manual.md`](./docs/studio-manual.md)** — End-user manual for `orchestrator-studio` (Linux & Windows).
- **[`baselines/README.md`](./baselines/README.md)** — Fair comparison harness (MAF × LangGraph × DDS-Rust).
- **[`specs/README.md`](./specs/README.md)** — Spec-Driven Development index (Phases 000–917).
- **[`AGENTS.md`](./AGENTS.md)** — Contributor & executor guidelines.
