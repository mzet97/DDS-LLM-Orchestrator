# Documentação Oficial dos Projetos Rust

> Workspace: `src/rust/` (`v0.4.0`, resolver 2, edition 2021, Rust ≥ 1.89, `cyclonedds = "=3.2.2"`, `warnings = deny`).
> Idioma desta documentação: português (PT-BR). O [`README.md`](../README.md) da raiz (em inglês) é a referência rápida do repositório GitHub.

Esta é a documentação oficial de todos os **26 crates Rust** do **DDS-LLM-Orchestrator** — plano de dados DDS, orquestração com HRW Fast-Confirm, inferência cloud OpenRouter M1 com governança fail-closed e ledger SQLite, planejamento de fronteira (Luna DAG), benchmarks e interfaces nativas Linux/Windows (`orchestrator-studio` e `control-panel`) — mais o **[Manual do Usuário do Studio](studio-manual.md)**.

## Regra Arquitetural Central (ADR-01)

- **Perfil de QoS (`LowCost`, `Balanced`, `Critical`, `Failover`, `StreamLike`) é SEMPRE definido explicitamente pelo chamador/usuário — nunca inferido por IA.**
- **Semântica de execução:** *at-least-once* com arbitragem `Ownership::Exclusive` e Rendezvous HRW Fast-Confirm.
- **Governança cloud fail-closed:** toda chamada paga exige `OPENROUTER_API_KEY`, opt-in explícito e reserva prévia em `Ledger` SQLite + `Security.PolicySnapshot`.

## Mapa dos 26 Crates

### 1. Plano de Dados DDS & Comum
| Crate | Papel | Doc |
|---|---|---|
| `orch-common` | Tipos compartilhados, enums do wire, instrumentação T1–T6 | [crates/orch-common.md](crates/orch-common.md) |
| `dds-contract` | Contrato DDS único: 19 tópicos canônicos + workflow v1/v2/v3 | [crates/dds-contract.md](crates/dds-contract.md) |
| `dds-dataspace` | Camada DDS (`cyclonedds =3.2.2`): DataSpace, `SharedWaitSet`, caches, loans, GC | [crates/dds-dataspace.md](crates/dds-dataspace.md) |

### 2. Orquestração, Agentes & Cliente
| Crate | Papel | Doc |
|---|---|---|
| `orchestrator` | Control-plane: monitor/reaper, TTL, HTTP sync, registro de agentes | [crates/orchestrator.md](crates/orchestrator.md) |
| `agent` | Worker: claim HRW Fast-Confirm, engines `dds-gateway`/`cloud`/`dds`/`http`/`mock` | [crates/agent.md](crates/agent.md) |
| `client` | Cliente DDS + `submit-daemon` persistente + drivers `submit-one`/`wf-run`/`wf-daemon` (executor DAG nativo Rust) | [crates/client.md](crates/client.md) |

### 3. Plano Cloud, Governança & Observabilidade
| Crate | Papel | Doc |
|---|---|---|
| `openrouter` | Egress único OpenRouter M1, catálogo versionado TOML e `Ledger` SQLite fail-closed | [crates/openrouter.md](crates/openrouter.md) |
| `llm-gateway` | Binário/lib DDS ↔ OpenRouter: pool, cache, rate-limit, failover, política e ledger | [crates/llm-gateway.md](crates/llm-gateway.md) |
| `policy-engine` | Autoridade deny-by-default de `Security.PolicySnapshot`/`Update` | [crates/policy-engine.md](crates/policy-engine.md) |
| `mcp-gateway` | Fronteira MCP (JSON-RPC stdio sandboxed) via `ToolCall.Request` | [crates/mcp-gateway.md](crates/mcp-gateway.md) |
| `context-store` | Persistência de contexto conversacional sobre `Context.Snapshot/Update` | [crates/context-store.md](crates/context-store.md) |
| `observability` | Coletores de `Execution.Trace` e `QoS.*` em JSONL | [crates/observability.md](crates/observability.md) |

### 4. Planejamento de Fronteira & Workflows DAG
| Crate | Papel | Doc |
|---|---|---|
| `luna-planner` | Parser de tags (QoS do chamador), `PlanProposalV2`, compilador DAG e política de tokens | [crates/luna-planner.md](crates/luna-planner.md) |
| `frontier-runtime` | Binário `luna-run`: runtime DDS de fronteira ligando `luna-planner` + `workflow-engine` + `openrouter` | [crates/frontier-runtime.md](crates/frontier-runtime.md) |
| `workflow-engine` | Engine DAG transacional com journal SQLite WAL, outbox atômico e recuperação `IN_DOUBT` | [crates/workflow-engine.md](crates/workflow-engine.md) |
| `decision-router` | Roteador semântico experimental (shadow/research; substituído no caminho ativo por QoS do chamador) | [crates/decision-router.md](crates/decision-router.md) |
| `frontier-openai` | Cliente research-only da OpenAI Responses API (fora do egress de produção) | [crates/frontier-openai.md](crates/frontier-openai.md) |

### 5. Interfaces Operacionais (Linux & Windows)
| Crate | Papel | Doc |
|---|---|---|
| `orchestrator-studio` | Desktop GUI (`egui`, 14 telas, Windows + Linux) | [studio-manual.md](studio-manual.md) + [crates/orchestrator-studio.md](crates/orchestrator-studio.md) |
| `studio-core` | Domínio puro do catálogo compartilhado (revisões, OCC) | [crates/studio-core.md](crates/studio-core.md) |
| `studio-node` | Nó administrativo HTTP `:4317` + presença DDS (`Studio.NodePresence`) | [crates/studio-node.md](crates/studio-node.md) |
| `studio-ssh` | Bridge SSH dedicado (`russh`, chave Ed25519 por instalação) | [crates/studio-ssh.md](crates/studio-ssh.md) |
| `control-panel` | Painel web (`axum`, 6 páginas) + supervisor local + runner Cargo/pytest (Windows + Linux) | [crates/control-panel.md](crates/control-panel.md) |

### 6. Benchmarks, Harnesses & Legado de Disciplina
| Crate | Papel | Doc |
|---|---|---|
| `benchmarks` | Gerador de carga E1–E5/OP1–OP4 e suíte `dds-bench` v2 | [crates/benchmarks.md](crates/benchmarks.md) |
| `det-responder` | Respondedor determinístico DDS para validação funcional e benchmarks | [crates/det-responder.md](crates/det-responder.md) |
| `spike-interop` | Harness de interoperabilidade e latência de wire (não-produção) | [crates/spike-interop.md](crates/spike-interop.md) |
| `qos-nfcm` | Controlador NFCM/fuzzy/bandits (legado de disciplina, fora do hot path) | [crates/qos-nfcm.md](crates/qos-nfcm.md) |

## Grafo de Dependência (Alto Nível)

```
dds-contract ──┬──▶ dds-dataspace ──┬──▶ orchestrator ──▶ orchestrator-studio / control-panel
orch-common ───┘                    ├──▶ agent ─────────▶ llm-gateway ──▶ openrouter (M1)
                                    ├──▶ client ────────▶ benchmarks / control-panel
                                    ├──▶ policy-engine ─▶ mcp-gateway / llm-gateway
                                    ├──▶ context-store / observability
                                    ├──▶ studio-node ───▶ orchestrator-studio (+ studio-core, studio-ssh)
                                    └──▶ workflow-engine ◀── frontier-runtime ◀── luna-planner ──▶ openrouter
decision-router ──▶ frontier-openai (research-only)
qos-nfcm ──▶ orchestrator, benchmarks      det-responder, spike-interop: harnesses isolados
```

## Convenções do Workspace

- **Features:** `default = []` (HTTP/mock, compilação rápida em Linux e Windows); `--features dds` ativa o CycloneDDS real (`=3.2.2`); `--features dds,security` ativa DDS Security (local-only).
- **Build DDS em SMB/CIFS:** prefixar `CYCLONEDDS_STATIC=1` e apontar `CARGO_TARGET_DIR` para disco local (`$HOME/.cache/tese-rust-target` ou `%LOCALAPPDATA%\tese-rust-target`).
- **Testes DDS:** sempre serializar com `-- --test-threads=1` em domínio isolado (`≤ 232`).
- **Gates por crate:** usar `bash tools/ws_clippy.sh` e `bash tools/ws_test.sh` (ou `tools/ws_test.ps1` no Windows) para evitar unificação de features entre pacotes.
- **Versões pinadas:** workspace em `0.3.0`; `cyclonedds = "=3.2.2"`, `cyclonedds-rust-sys = "=1.2.3"`, `cyclonedds-build = "=3.2.2"`.
- **MSRV:** produção em Rust `≥ 1.89`; testes `egui_kittest` de `orchestrator-studio` exigem toolchain `≥ 1.95`.

## Fluxo Operacional Mínimo

```bash
# Linux (DDS real)
export CARGO_TARGET_DIR="$HOME/.cache/tese-rust-target"
export CYCLONEDDS_STATIC=1
cargo run -p policy-engine --features dds -- --dds-domain 170
cargo run -p llm-gateway --features dds -- --dds-domain 170
cargo run -p orchestrator --features dds -- --dds-domain 170
cargo run -p agent --features dds -- --agent-id agent-01 --engine dds-gateway --slots 8 --dds-domain 170
cargo run -p orchestrator-studio --bin studio --features dds
cargo run -p control-panel --bin control-panel --features dds
```

```powershell
# Windows (nativo)
.\scripts\run-studio.ps1 -Release
.\scripts\run-control-panel.ps1 -Release -OpenBrowser
```

## Honestidade Documental

Cada página registra explicitamente limites e escopos reais com base no código auditado. Resultados experimentais completos das Fases 914–917 estão em [`../specs/914-dds-e2-correcoes/`](../specs/914-dds-e2-correcoes/) e [`../specs/915-dissertacao-experimentos/REPORT.md`](../specs/915-dissertacao-experimentos/REPORT.md).
