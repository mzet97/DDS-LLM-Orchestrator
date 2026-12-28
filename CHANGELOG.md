# Changelog

All notable changes to `DDS-LLM-Orchestrator` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.4.0] - 2026-12-28

### Added
- **Native Rust persistent DAG executor (`wf-daemon`):** `crates/client/src/dag_runner.rs` and `crates/client/src/bin/wf_daemon.rs`, providing an isolated NDJSON stdin/stdout daemon over a persistent DDS participant and `DashMap` router with zero per-workflow process spawn (`8/8` unit tests, `15/15` byte-identical parity with MAF, LangGraph, and hybrid Python+`submit-daemon`).
- **Automated GitHub Release workflow (`.github/workflows/release.yml`):** 100% SHA-pinned workflow building static CycloneDDS Linux `x86_64` binaries (`orchestrator`, `agent`, `submit-daemon`, `wf-daemon`, `wf-run`, `submit-one`, `llm-gateway`, `policy-engine`, `mcp-gateway`, `det-responder`, `control-panel`, `luna-run`) plus `SHA256SUMS` on `v*` tags.
- **Curated Campaign 919 Phase A5 audit artifacts:** `specs/919-validade-escala-estabilidade/{RELATORIO_919_A5.md,MATRIZ_RQ_919_A5.csv,PENDENCIAS_HUMANAS.md,REPRODUZIR_919_A5.md}`.
- **DisposeOutputs counters & native error propagation** in `dds-dataspace` and `agent` (`M5`).

### Performance & Stability (M1–M10b)
- **M1:** `KeepLast(1)` + `NOT_ALIVE` purge on mesh readers, lightweight client mode, and $O(1)$ key-based `dispose`/`unregister_instance`.
- **M2:** Continuous `JoinSet` draining in `submit-daemon`, dedicated buffered `stdout` writer thread, client cache sweeper, and right-sized `mpsc` channels.
- **M3:** $O(\log N)$ min-heap terminal index and $O(1)$ output eviction index in `TopicCaches`.
- **M4:** Grouped `TerminalMaintenanceWheel`, compact `EmittedSeqs`, and single-agent HRW fast-path.
- **M6:** Offloaded blocking `ClaimStore` `fsync` to `tokio::task::spawn_blocking` in `mcp-gateway`.
- **M7:** Reduced redundant steady-state terminal rewrites (3s interval + 11.5s guard tick).
- **M8/M9:** Applied `KeepAll + DurabilityService(KeepLast(1))` on `Tasks`/`TaskOutput` writers and `WriterPool` for continuous WHC ACK drain + `NOT_ALIVE` tombstone drainage + periodic `malloc_trim` on Linux (`glibc`).
- **M10/M10b:** Removed periodic 10s `Deadline` on immutable `TaskOutput` chunks to eliminate Eclipse CycloneDDS `dds_rhc_default.c:546` phantom-writer RHC instance retention (`0.00%` RSS growth across 10,000 sequential workflows), and aligned `tasks_with_knobs` immutable `History` + `DurabilityService` with `tasks_writer`.
- **Controlled 4-arm throughput (`c=8`):** `wf-daemon` reached **302.37 wf/s** median (**9.33×** MAF, **3.74×** LangGraph, **+16.6%** over hybrid Python+`submit-daemon`).

### Fixed
- **Statistical TOST rigor (`baselines/py/baselines/dissertation/stats.py`):** Added Welch independent (unpaired) TOST with Welch–Satterthwaite degrees of freedom when comparing unpaired arms or unequal sample sizes, plus updated contract tests in `baselines/py/tests/test_driver.py`.
- **CycloneDDS dependency:** Updated pinned crates.io binding to `cyclonedds = "=3.2.2"` / `cyclonedds-build = "=3.2.2"` (`cyclonedds-rust-sys = "=1.2.3"`).

### Upgrade Notes (RxO Compatibility)
- Because `Deadline` is an immutable RxO QoS policy in OMG DDS, clusters performing a rolling upgrade from `v0.3.0` to `v0.4.0` must **upgrade readers before writers** (or perform a coordinated restart) so offered `Deadline::Infinite` matches requested `Deadline::Infinite`.

## [0.3.0] - 2026-12-23

- Consolidated 26-crate Rust workspace over `cyclonedds = "=3.2.0"` with 19 canonical DDS topics, HRW Fast-Confirm, caller-defined QoS (ADR-01), Cloud M1 OpenRouter governance + SQLite Ledger, Frontier DAG planning, native Windows/Linux `orchestrator-studio` & `control-panel`, and completed 15/15 dissertation experiments (Phases 914–918).
