# `benchmarks` — gerador de carga E1–E5/OP1–OP4 (`dds-bench` v2)

> Crate: `src/rust/crates/benchmarks/` · Binário `dds-bench` ·
> Atualizado na **Fase 914 (T06)** e utilizado nas campanhas **EXP5** e **EXP8** (Fase 915).

## Propósito

Gerar cargas abertas (Poisson/burst), fechadas (concorrência fixa `w`), prioridade e streaming sobre DDS real, emitindo registros JSONL auditáveis (`t_*_ns`, `ttfc_ms`, `icl_mean_ms`, `status`, `assigned_agent`) para análise estatística externa (TOST, Friedman, IC bootstrap).

## Como rodar

```bash
cd src/rust
export CARGO_TARGET_DIR="$HOME/.cache/tese-rust-target"
export CYCLONEDDS_STATIC=1

cargo run --release -p benchmarks --features dds -- --list
cargo run --release -p benchmarks --features dds -- \
  --scenario E4 --domain 170 --duration 60 --workers 16 --arm balanced --out ./bench_out
```

Flags: `--scenario`, `--domain`, `--duration`, `--seed` (default 42), `--out`, `--model`, `--arm`, `--workers`, `--timeout-ms` (default 30000), `--list`. Parse estrito (flag desconhecida ou número inválido falha imediatamente).

## Melhorias de Instrumentação (`dds-bench` v2 — Fase 914/915)

- **Isolamento de medição:** 1 participante DDS compartilhado por driver (`BenchmarkDriver`), 1 stream por loop sem viés $O(N^2)$ e drenagem graciosa em `SIGINT`.
- **Resultados verificados em cluster multi-host (`.61`–`.63`):**
  - **Matriz `--release` (Fase 914):** `w=64` atingiu **199,6 req/s** (`0` timeouts), `w=128` atingiu **390,7 req/s** (`0` timeouts);
  - **EXP8 multi-host (Fase 915):** **184,6 rps** sustentados em `k=16` distribuídos em 3 VMs;
  - **EXP5 multi-host (`tc netem`, Fase 915):** 870 runs provando **100%** de entrega com `Reliable` vs **4%** com `BestEffort` sob perda de pacotes real.

## Componentes

- `scenarios.rs`: 9 cenários canônicos (`E1`–`E5`, `OP1`–`OP4`) nos padrões `Open`, `Closed`, `Priority` e `Streaming`.
- `regimes.rs` / `rng.rs` / `generator.rs`: `xoshiro256**` + `SplitMix64`, chegadas Poisson com rajadas e prompts lognormal reproduzíveis por seed.
- `metrics.rs`: `RequestRecord`, `RequestStatus`, `JsonlWriter` com flush no `Drop`.
- `driver.rs` (`--features dds`): loops open/closed/priority/streaming com captura de task terminal e breakdown T1–T6.

## Testes

```bash
cargo test -p benchmarks
CYCLONEDDS_STATIC=1 cargo test -p benchmarks --features dds -- --test-threads=1
```

## Limites

- Análise estatística (TOST, Wilcoxon, plots) permanece em scripts Python externos (`baselines/py/`).
- Injeção de falhas (`kill -9` em OP3/EXT4 ou `tc netem` em EXP5) é orquestrada pelo harness externo; `dds-bench` mede o impacto de ponta a ponta.
