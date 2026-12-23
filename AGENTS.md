# Manual de Operação do Workspace Rust (`src/rust/`)

> **Atualizado:** 2026-12-23 · **Workspace:** `v0.2.0` · **26 crates** · **Rust ≥ 1.89** (`egui_kittest` ≥ 1.95) · **`cyclonedds = "=3.2.0"`** (`cyclonedds-rust-sys = "=1.2.3"`).

Este manual define as convenções de desenvolvimento, testes e gates de qualidade para qualquer contribuidor ou agente operando neste workspace.

## 1. Estado Vigente da Arquitetura (Fases 914–917)

- **Branch principal:** `main` (PRs #16, #17 e #18 incorporados com CI 9/9 verde).
- **Contrato DDS:** 19 tópicos canônicos (`OrchestratorV4.idl` + `OrchestratorDDS.idl`, incluindo `Studio.NodePresence`) + tópicos opt-in de planejamento DAG (`workflow_v1`/`v2`/`v3`).
- **Binding CycloneDDS:** crates.io pinado em `cyclonedds = "=3.2.0"` / `cyclonedds-rust-sys = "=1.2.3"` / `cyclonedds-build = "=3.2.0"` (sem `[patch]` local; congelado em `Cargo.lock` e verificado por `t809_reproducibility.rs`).
- **Regra arquitetural central (ADR-01):** **o perfil de QoS (`LowCost`, `Balanced`, `Critical`, `Failover`, `StreamLike`) é SEMPRE definido explicitamente pelo chamador/usuário — nunca inferido por IA.**
- **Plano Cloud M1:** catálogo versionado em `config/models.openrouter.toml` (fail-closed: `live_requests_enabled = false`, `allow_model_fallback = false`, `require_budget = true`), egress único via `openrouter` + `llm-gateway` + `policy-engine` + `Ledger` SQLite.
- **Otimizações ativas (Fase 916):** HRW Fast-Confirm em `agent`, `submit-daemon` persistente + roteamento `DashMap` por `task_id` em `client`, `SharedWaitSet` sem busy-spin e GC WHC (`dispose`/`unregister_instance`) em `dds-dataspace`.
- **Suporte nativo Linux + Windows:** `orchestrator-studio` (`scripts/run-studio.ps1`) e `control-panel` (`scripts/run-control-panel.ps1`) compilam e executam nativamente no Windows sem dependências Unix (`libc` isolado em `cfg(unix)`).

## 2. Comandos Canônicos

### Linux (Cluster / CI — DDS Real)

```bash
export CARGO_TARGET_DIR="$HOME/.cache/tese-rust-target"
export CYCLONEDDS_STATIC=1

# Gates por crate (evita unificação indevida de features do workspace)
bash tools/ws_clippy.sh
bash tools/ws_test.sh

# Formatação e verificação individual
cargo fmt --all -- --check
cargo clippy --locked -p <crate> --features dds --all-targets -- -D warnings
cargo test --locked -p <crate> --features dds -- --test-threads=1
```

### Windows (Desenvolvimento Local & UIs Nativas)

```powershell
$env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\tese-rust-target"
$env:AWS_LC_SYS_PREBUILT_NASM = "1"   # dispensa NASM para russh/aws-lc-sys no Windows (debug e --release)

cargo test -p control-panel
cargo test -p orchestrator-studio
.\scripts\run-studio.ps1 -Release
.\scripts\run-control-panel.ps1 -Release -OpenBrowser
```

## 3. Regras de Ambiente e Segurança

1. **Nunca buildar dentro de SMB/CIFS:** manter `CARGO_TARGET_DIR` em disco local e usar `CYCLONEDDS_STATIC=1` ao compilar com `--features dds`.
2. **Isolamento DDS:** testes com `--features dds` rodam sempre com `-- --test-threads=1` e domínios `≤ 232`. Apenas um gate/experimento DDS ativo por vez na mesma LAN multicast.
3. **Zero segredos no código ou Git:** nunca commitar `.env`, chaves (`OPENROUTER_API_KEY`, `OPENAI_API_KEY`), senhas ou IPs privados de infraestrutura.
4. **Sincronização de `Cargo.lock`:** o CI exige `--locked`. Sempre atualize e valide `Cargo.lock` após qualquer edição de `Cargo.toml`.

## 4. Convenções de Código (Rust)

- Edition 2021, Rust `≥ 1.89` (`warnings = deny` no workspace).
- Erros: `thiserror` nas bibliotecas, `anyhow` nos binários; evitar `unwrap()` fora de testes/`main`.
- Concorrência: `tokio`, `DashMap`, atômicos e `spawn_blocking` para I/O bloqueante ou subprocessos (nunca bloquear worker threads do runtime nem a thread da GUI `egui`).
- Documentação: manter [`README.md`](./README.md) e [`docs/README.md`](./docs/README.md) sincronizados ao adicionar ou alterar crates.

## 5. Definition of Done (DoD)

- [ ] Testes de unidade/integração verdes (`cargo test -p <crate>`).
- [ ] `cargo clippy --locked -p <crate> --all-targets -- -D warnings` limpo.
- [ ] `cargo fmt --all -- --check` limpo.
- [ ] Zero segredos, chaves ou IPs hardcoded no diff.
- [ ] Documentação atualizada para qualquer mudança de contrato, flag ou interface.
