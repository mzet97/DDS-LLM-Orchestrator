# `orchestrator-studio` — desktop GUI (`egui`), referência técnica

> Crate: `src/rust/crates/orchestrator-studio/` · Binário `studio` (`studio.exe` no Windows) ·
> Lib `orchestrator_studio` · Para uso diário, ver o [Manual do Usuário](../studio-manual.md).

## Propósito

Desktop nativo (`egui`/`eframe`) para operar o **DDS-LLM-Orchestrator** em **Linux e Windows**: descoberta multi-host (`Studio.NodePresence`), catálogo Cloud OpenRouter M1 (`config/models.openrouter.toml`), inferência & chat com **QoS escolhido pelo chamador**, despacho com breakdown T1–T6, workflow A→B→C, auditoria SHA-256 de modelos GGUF, serviços `systemd` remotos, catálogo compartilhado OCC, topologia DDS e governança de ferramentas.

Princípios arquiteturais:
- **Dados reais, zero mocks na produção:** cada view sinaliza `stale`/indisponível quando a fonte não foi lida;
- **UI nunca bloqueia:** todo HTTP/DDS/hash roda em thread dedicada + canal `mpsc` + `poll()` por frame;
- **Segredos só em memória:** `OPENROUTER_API_KEY` aparece apenas como booleano (`openrouter_key_present`); tokens Bearer e passphrases SSH nunca tocam disco;
- **Portabilidade Linux + Windows:** `libc` restrito a `[target.'cfg(unix)'.dependencies]`; detecção de binários (`.exe`) e GPU (`nvidia-smi` / `hwmon`) e hostname (`COMPUTERNAME`/`HOSTNAME`) funcionam nativamente no Windows.

## Como rodar

```powershell
# Windows (nativo)
cd src\rust
.\scripts\run-studio.ps1 -Release
```

```bash
# Linux (completo com DDS)
cd src/rust
export CARGO_TARGET_DIR="$HOME/.cache/tese-rust-target"
CYCLONEDDS_STATIC=1 cargo run --release -p orchestrator-studio --bin studio --features dds
```

## Módulos Principais e 14+ Telas

- **`cloud_catalog.rs`:** parser zero-dependência de `config/models.openrouter.toml` (`CloudCatalogView`, `CloudTierEntry`, `CALLER_QOS_PROFILES = ["LowCost", "Balanced", "Critical", "Failover", "StreamLike"]`).
- **3.1 Visão Geral (`views/overview.rs`):** 6 cards de saúde + faixa `26 crates · 19 tópicos · cyclonedds 3.2.0 · HRW + Cloud M1`.
- **3.2 Nó `studio-node` (`views/node.rs`):** RPC `/version` + `/operations`, RTT+EMA, token em memória.
- **3.3 Inferência & Chat (`views/inference.rs`):** endpoint configurável (`STUDIO_INFER_URL`, padrão `http://127.0.0.1:8080`), atalhos dos 4 tiers Cloud M1, seletor explícito de **Perfil QoS (chamador)** e exportação de transcript.
- **3.4 Runner Local (`views/launch.rs`, `runner_probe.rs`):** subprocesso opcional de `llama-server` com detecção cross-platform.
- **3.5 Agentes (`views/agents.rs`):** `AgentRegistry` DDS (Seção A) + HTTP `STUDIO_ORCH_URL` (padrão `http://127.0.0.1:8080`, Seção B).
- **3.6 Despacho (`views/dispatch.rs`, `workload.rs`):** `POST /api/v1/chat/completions/sync` com breakdown T1–T6 e modelo padrão `deepseek/deepseek-v4.1-flash-1017`.
- **3.7 Catálogo Cloud & GGUF (`views/models.rs`):** card do Catálogo Cloud M1 (fail-closed) no topo + inventário SHA-256 de GGUFs locais.
- **3.8–3.15:** Serviços (`systemd`), Catálogo OCC, Máquinas (`Studio.NodePresence`), Topologia DDS (`--features dds`), Workflow A→B→C (com seletor QoS do chamador), Ferramentas (`ToolCall.Request`, `--features dds`), Logs FIFO 500 e SSH Dedicado (`studio-ssh`).

## Testes

```bash
# Windows (AWS_LC_SYS_PREBUILT_NASM=1 dispensa NASM local para russh/aws-lc-sys, inclusive em --release)
$env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\tese-rust-target"
$env:AWS_LC_SYS_PREBUILT_NASM = "1"
cargo test -p orchestrator-studio

# Linux (completo com DDS + egui_kittest)
CYCLONEDDS_STATIC=1 cargo test -p orchestrator-studio --features dds -- --test-threads=1
```

Inclui suíte `egui_kittest` headless (accesskit, sem GPU) cobrindo telas, intertravamento de modo protegido e contratos HTTP/DDS. Exceção MSRV dev-only: `egui_kittest` exige Rust `≥ 1.95`.

## Limites

- Sem `--features dds`, telas 3.11 (Topologia), 3.13 (Ferramentas) e o executor DDS de 3.12 operam em modo informativo.
- No Windows, `aws-lc-sys` (via `studio-ssh`/`russh`) requer `NASM` no `PATH` ou `AWS_LC_SYS_PREBUILT_NASM=1` no ambiente de build (configurado automaticamente por `scripts/run-studio.ps1`).
