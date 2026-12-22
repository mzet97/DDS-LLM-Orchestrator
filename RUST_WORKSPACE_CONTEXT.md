# `src/rust` — Contexto Arquitetural e Inventário Real do Workspace (Principal Rust SWE Briefing)

> **Propósito deste documento:** Fonte de verdade técnica, auditada diretamente contra o código-fonte em `src/rust/` em **2026-12-15**, destinada a fornecer contexto completo para outra IA (ou engenheiro sênior) antes de analisar, planejar ou alterar qualquer parte do sistema.
>
> **LEIA ANTES DE ASSUMIR QUALQUER COISA:** Este repositório **NÃO é greenfield, NÃO é um protótipo vazio e NÃO está "por implementar"**. Trata-se de um workspace Rust maduro de **26 crates**, **555 arquivos `.rs`**, **117.856 linhas de código Rust**, **1.127 funções `#[test]`/`#[tokio::test]`** (**1.505+ execuções de teste** em 46 seções no gate por crate, **46/46 verdes em Linux**), **6 contratos IDL / 34 tópicos DDS**, **30+ binários executáveis** e **35 dossiês SDD** em `src/rust/specs/`.

---

## 0. Alerta de Reorientação para IAs (Por que você pode estar achando que "nada foi feito")

Se você chegou aqui achando que o orquestrador Rust, o barramento DDS, o gateway cloud, o cliente MCP, o motor de políticas, o planejador de DAGs, o painel de controle ou o Studio ainda precisam ser construídos do zero, **seu modelo mental está desatualizado**. Isso costuma acontecer por **três armadilhas conhecidas deste monorepo**:

1. **Documentação histórica misturada com código vivo:**
   - A dissertação de qualificação (snapshot de ago/2026) e a Parte II do `notes.md` ainda descrevem subsistemas como "planejados" ou "parciais".
   - Documentos legados como `src/rust/CONTEXTO.md` (set/2026, lista 14 crates), `src/rust/README.md` (menciona 16–21 crates) e a árvore antiga do `AGENTS.md` (18 crates) **estão atrás do código real** (hoje **26 crates**).
2. **Feature-gating e travas fail-closed parecem "incompleto" a um olhar superficial:**
   - Sem `--features dds`, as crates compilam com mocks rápidos (para desenvolvimento sem CMake/CycloneDDS). O código real de produção vive atrás de `--features dds` e `--features security`.
   - O caminho cloud-only está **deliberadamente travado por política de orçamento** (`openrouter.live_requests_enabled = false` + exigência de `--allow-paid-api` + `--budget-micro-usd > 0`) e **promoção bloqueada por governança científica** (`PROMOTION_STATE.json`, G19/G20 aguardando aprovação do orientador e campanha confirmatória). **Bloqueado por governança ≠ não implementado.**
3. **Armadilha do Cargo no workspace:**
   - Rodar `cargo test --workspace` ou `cargo clippy --workspace` **falha intencionalmente** por unificação de features entre pacotes (um crate que ativa `dds-contract/dds` troca `String` por `DdsString` e quebra mocks de outros crates). Os gates oficiais rodam **por crate** via `tools/ws_test.sh` / `tools/ws_clippy.sh` (e `.ps1`).

### Regras operacionais obrigatórias para qualquer IA trabalhando neste workspace
- **NUNCA** proponha "criar do zero" um DataSpace, agent, orchestrator, workflow-engine, planner, decision-router, gateway OpenRouter/LLM, cliente MCP, policy-engine, observability, context-store, control-panel ou GUI Studio — **todos já existem, compilam e têm testes**.
- **SEMPRE** inspecione a crate existente em `src/rust/crates/<nome>/src/` antes de desenhar interfaces, propor refatorações ou declarar que algo falta.
- **NUNCA** confunda *pendência experimental/metodológica* (campanha EXP1–EXP4, margens TOST, aprovação do orientador, autorização de gasto em API paga) com *ausência de implementação*.
- **NUNCA** faça afirmações proibidas pelo contrato científico do projeto: não existe *exactly-once*, não existe *fencing token* fim-a-fim (apenas *at-least-once* + claim distribuído + `retry_count` + numeração de `TaskOutput` por tentativa `FIX09`), não há vencedor declarado sobre MAF/LangGraph em campanha confirmatória, e DDS Security está validado em escopo local (não multi-host).

---

## 1. Raio-X Quantitativo (Auditado diretamente em disco)

| Métrica | Valor Real Verificado | Observação |
|---|---|---|
| Workspace members (`Cargo.toml`) | **26 crates** | Resolver 2, Edition 2021, MSRV `1.89`, toolchain homologada **`1.95`** (`rust-toolchain.toml`) |
| Arquivos Rust em `src/` | **419 arquivos / 90.157 LOC** | Código de produção (libs + bins) |
| Arquivos Rust em `tests/` | **133 arquivos / 27.353 LOC** | Testes de integração, paridade, contrato, processo real e UI headless |
| Arquivos Rust em `benches/` | **3 arquivos / 346 LOC** | Benchmarks Criterion/DDS (`dds-dataspace`, `spike-interop`) |
| **Total Rust no workspace** | **555 arquivos / 117.856 LOC** | `[workspace.lints.rust] warnings = "deny"` |
| Funções `#[test]` / `#[tokio::test]` | **1.127 funções** | Expandem para **1.505+ execuções** nas 46 seções (`default` + `dds` + `research-openai`) |
| Último gate Linux completo (`tools/ws_test.sh`) | **46/46 seções verdes** | VM .62 (2026-12-12, `WS_TEST_LINUX_2026-12-12_LOCK_FINAL.md`); `cargo audit`: **0 vulnerabilidades** |
| Último gate Windows (`tools/ws_test.ps1`) | **0 falhas**, 3 bloqueios de ambiente | Bloqueios exclusivos de ambiente Windows: NASM/`aws-lc-sys` (`orchestrator-studio`, `studio-ssh`) |
| Contratos IDL compilados (`dds-contract/idl/`) | **6 arquivos `.idl`** | `OrchestratorDDS`, `OrchestratorV4`, `WorkflowPlanning` v1/v2/v3, `CloudInferenceV2` |
| Tópicos DDS definidos em código | **34 tópicos** | 19 canônicos DataSpace + 5 Workflow v1 + 4 Workflow v2 + 2 Workflow v3 + 4 CloudInference v2 |
| Binários executáveis (`[[bin]]` / `main.rs`) | **30+ binários** | Runtime core, gateways, planner, Studio desktop, daemon de nó, control-panel, CLIs, interop |
| Dependência DDS | `cyclonedds = "=3.0.1"` | `cyclonedds-rust-sys = "=1.2.1"`, `cyclonedds-build = "=3.0.1"` (crates.io pinado, build estático) |
| Dossiês SDD (`src/rust/specs/`) | **35 pastas** | Fases `000`–`912` + `frontier-rust-decision-router` + `frontier-dag-luna` + `experimental-readiness` |

---

## 2. Evolução do Workspace e Arquitetura Vigente (Dezembro/2026)

O workspace passou por **4 grandes fases cumulativas** (sem apagar histórico nem quebrar contratos v1/v2):

1. **Fases `000`–`700` (Core DDS-First & Hardening):** Migração completa do runtime Python legado para Rust com Eclipse CycloneDDS (mesmo wire format XTypes/XCDR do C++/Python), `DataSpaceApi`, claim distribuído, `orchestrator`, `agent`, `client`, `context-store`, `policy-engine`, `mcp-gateway`, `observability`, `benchmarks`, `det-responder`, `qos-nfcm`, supply-chain/segurança e DDS Security (`--features security`).
2. **Fases `800`–`890` (Studio Multi-Host & 19º Tópico):** Desktop nativo `egui`/`eframe` (`orchestrator-studio`), daemon local/remoto (`studio-node` / `studio-noded`), domínio versionado (`studio-core`), bridge SSH dedicada (`studio-ssh` sobre `russh`) e introdução do **19º tópico canônico `Studio.NodePresence`** (eliminando mDNS).
3. **Fases `900`–`912` (Roteamento Adaptativo, DAG Engine & Control Panel):** `workflow-engine` (validador de decisão, DAG, journal SQLite transacional, scheduler, recovery, aprovação), otimizações `O-1`/`O-2`/`O-4`/`O-5`, `control-panel` 100% Rust (fase 910) e worker Python Laya (`workers/laya-worker/`, hoje congelado como legado histórico).
4. **Adequação Cloud-Native DDS-First (Dez/2026 — `frontier-rust-decision-router`, `frontier-dag-luna`, `experimental-readiness`, Fases 0–5):**
   - Remoção de Python/GPU/`llama.cpp` do **caminho ativo de produção** (mantidos apenas como legado/rollback atrás de `--allow-local-inference`).
   - Novos crates 100% Rust: `frontier-openai`, `decision-router`, `openrouter`, `luna-planner`, `frontier-runtime`.
   - Overlay DDS **`CloudInferenceV2`** (`LLM.CloudRequest/Result/Error`, `LLM.ProviderStatus`) + **`llm-gateway` promovido a binário/serviço** (DDS ↔ OpenRouter) com governança fail-closed.
   - **`agent`** com `--engine dds-gateway` (DDS-first via `llm-gateway`), `--engine cloud` (OpenRouter direto / ablação) e **`tool_loop.rs`** multi-turno sobre `ToolCall.Request`.
   - **`mcp-gateway`** com **cliente MCP JSON-RPC 2.0 stdio real** (`2024-11-05`), descoberta dinâmica `tools/list`, sandbox Unix `openat2`/`RESOLVE_BENEATH` e claim atômico.
   - **`policy-engine`** v4 **`deny-by-default`** com `DistributedPolicy` fail-closed compartilhada entre `llm-gateway`, `mcp-gateway` e `frontier-runtime`.

### Diagrama da Arquitetura Vigente (9 Planos sobre Eclipse CycloneDDS)

```mermaid
flowchart TB
    subgraph Interaction["Interaction & Management"]
        CLI["client (submit-one, wf-run, e2e-bench)"]
        CP["control-panel (HTTP/Supervisor Rust)"]
        ST["orchestrator-studio (egui desktop) + studio-core + studio-ssh"]
        SN["studio-node (studio-noded + Studio.NodePresence)"]
    end

    subgraph Intelligence["Intelligence Plane (100% Rust)"]
        LP["luna-planner (tags, compiler v2, token_policy)"]
        DR["decision-router (POLICY_V7 / Q12 v2)"]
        FO["frontier-openai (Responses API + SSRF + budget)"]
    end

    subgraph Control["Control Plane"]
        FR["frontier-runtime (bin: luna-run)"]
        WE["workflow-engine (DAG, SQLite journal + outbox, scheduler, recovery)"]
        ORCH["orchestrator (HTTP axum, reaper, registry, QoS loop)"]
    end

    subgraph DataPlane["Data Plane — Eclipse CycloneDDS (34 Tópicos)"]
        BUS["dds-contract (6 IDLs + XTypes) + dds-dataspace (DataSpace / InMemoryDataSpace / Caches / WriterPool)"]
    end

    subgraph Execution["Execution Plane"]
        AG["agent (claim + readback, --engine dds-gateway|cloud, tool_loop, coalesce)"]
    end

    subgraph CloudInf["Cloud Inference Plane"]
        GW["llm-gateway (bin: DDS ↔ OpenRouter, rate-limit, circuit breaker, cache)"]
        OR["openrouter (catálogo, lockfile, SSE, SQLite Ledger atômico)"]
    end

    subgraph ToolsGov["Tools / MCP & Governance Planes"]
        MCP["mcp-gateway (JSON-RPC 2.0 stdio MCP client, sandbox openat2, claim)"]
        POL["policy-engine (v4 deny-by-default, DistributedPolicy fail-closed)"]
    end

    subgraph ObsMem["Observability & Memory"]
        OBS["observability (observability-collector, TraceCollector, CostTracker)"]
        CTX["context-store (Context.Snapshot/Update + JSONL)"]
    end

    CLI --> BUS
    ST --> SN --> BUS
    CP --> BUS
    FR --> WE --> BUS
    FR --> LP --> OR
    LP -.-> FO
    DR --> FO
    DR --> BUS
    ORCH --> BUS
    BUS <--> AG
    AG <-- "CloudInferenceV2 (LLM.Cloud*)" --> GW --> OR
    AG <-- "ToolCall.Request (mesma instância)" --> MCP
    POL -- "Security.PolicySnapshot/Update" --> BUS
    BUS --> GW
    BUS --> MCP
    BUS --> OBS
    BUS <--> CTX
```

---

## 3. Inventário Completo dos 26 Crates (`src/rust/crates/`)

Todos os números abaixo foram medidos diretamente nos arquivos `.rs` em `src/rust/crates/`.

### 3.1 Data Plane (Base de Contratos e Transporte)

| Crate | LOC (`src` / `tests` / `benches`) | Testes (`#[test]`) | Binários | Features | O que JÁ está implementado |
|---|---:|---:|---|---|---|
| **`dds-contract`** | 1.893 / 2.013 / 0 | 57 | — (lib) | `dds`, `security` | `build.rs` compila **6 IDLs** via `cyclonedds-build` + sanitiza `#pragma keylist` → `@key` + qualifica `#[dds_typename("module::Struct")]` + injeta blobs XTypes `TYPE_INFO_CDR`/`TYPE_MAP_CDR` dos `.c` do `idlc`. Expõe 34 nomes de tópicos, 5 perfis de QoS, papéis/strengths (`STRENGTH_*`), convenção `attempt::ATTEMPT_SEQ_STRIDE = 1 << 20` (`FIX09`) e mocks 1:1 para compilação sem `dds`. |
| **`dds-dataspace`** | 8.419 / 3.712 / 182 | 53 | `security_echo` (`security`) | `dds`, `security` | Trait `DataSpaceApi` com duas implementações completas: `DataSpace` (CycloneDDS real, `SharedWaitSet`, `WriterPool`, streams assíncronos por tópico, QoS por tópico) e `InMemoryDataSpace` (ablação EXP1a). Espaços de workflow `workflow_space` v1, v2 e v3 (`WorkflowSpaceV1/V2/V3`). `TopicCaches` lock-free (`DashMap`) com admissão **fail-closed** (`Stale`, `Conflict`, `CapacityFull`, `CacheBudgetExceeded`), `MAX_CHUNKS_PER_KEY = 8192`, tetos de memória (`32 MiB/task`, `256 MiB/processo`, métrica `output_bytes_peak`). Suporte OMG DDS Security (`security_smoke`). |
| **`orch-common`** | 742 / 0 / 0 | 10 | — (lib) | — | Tipos de domínio, configurações, métricas e instrumentação compartilhados por todo o workspace. |

### 3.2 Intelligence Plane (Planejamento e Decisão 100% Rust)

| Crate | LOC (`src` / `tests`) | Testes (`#[test]`) | Binários | Features | O que JÁ está implementado |
|---|---:|---:|---|---|---|
| **`luna-planner`** | 6.466 / 1.150 | 126 | `luna-probe` (`research-openai`) | `dds`, `research-openai` | Planejador de fronteira completo (20 módulos): parser rigoroso de tags (`#qos` obrigatório, `#privacy:local_only` bloqueado para cloud), `WorkflowRequest` v1/v2, `AdminPolicy`, `token_policy.rs` (teto explícito por nó + `policy_revision` + perfis de geração), propostas `plan-proposal.v1/v2`, `compiler.rs` / `compiler_v2.rs` (resolve `tier → model_id` **exclusivamente** pelo catálogo Rust, nunca aceita nome de modelo livre do LLM), adaptadores v1/v2, backends OpenRouter/OpenAI, projeções W4 (`PlanMeta` e `NodeTiers`), `digest.rs` e auditoria estruturada. |
| **`decision-router`** | 2.583 / 259 | 39 | `decision-router` | `dds`, `security` | Roteador de decisão 100% Rust (`POLICY_V7 / Q12 v2`) que substitui o worker Python Laya na fronteira de decisão: assina `Workflow.Intent`, classifica 12 eixos via Structured Outputs estritos (`gpt-6-luna` ou mock), valida em Rust, calcula `questions_digest`/`payload_hash` (paridade golden com Python) e publica `Routing.Decision` aceito pelo validador real do `workflow-engine`. Loopback DDS validado; zero Python/PyTorch/Unsloth. |
| **`frontier-openai`** | 650 / 291 | 21 | — (lib) | — | Cliente compartilhado da OpenAI Responses API (`/v1/responses`): `store: false`, `text.format = json_schema` estrito, `reasoning.effort`, retries apenas em 429 temporário/5xx com backoff+jitter, erros tipados distintos (`Refusal`, `Incomplete`, `EmptyOutput`, `Auth`, `BudgetExceeded`), guarda SSRF (HTTPS obrigatório exceto loopback), leitura de `.env`, `PriceTable` em micro-USD e redação de segredos. |

### 3.3 Control Plane (Orquestração, DAG Engine e Runtime de Fronteira)

| Crate | LOC (`src` / `tests`) | Testes (`#[test]`) | Binários | Features | O que JÁ está implementado |
|---|---:|---:|---|---|---|
| **`workflow-engine`** | 6.597 / 1.067 | 106 | `wf-run` (`dds`), `wf-observe` (`dds`) (+ `dag_validate.rs`) | `dds` | Motor completo de workflows DAG: validação determinística de `Routing.Decision` (`calibration_pin`, TTL, shadow vs active), `capability_catalog`, `eligibility`, `dag.rs` (validação topológica, ciclos, orçamentos), `qos_mapper.rs`, **`journal.rs` (1.585 LOC SQLite transacional)** com lock de instância cross-platform via `File::try_lock`, reserva transacional do planner, **outbox drenado (`FIX10`, validado sob `kill` real)**, persistência incremental de chunks `artifact_chunks` (`FIX13`), `WorkflowOutputBudget` (256 MiB), montagem de artefatos com SHA-256 e falha tipada (`SeqGap`/`NoFinalChunk`), `plan_only`/aprovação, `recover_from_journal` e `runtime.rs` (2.253 LOC). |
| **`frontier-runtime`** | 1.037 / 1.709 | 25 | `luna-run` (`dds`) | `dds` | Binário/runtime do caminho ativo de fronteira: conecta `workflow-engine` + `luna-planner` + `openrouter` + espaços DDS v1/v2/v3 sem ciclo de crates. Republicação idempotente de semente dentro do loop (`tests/seed_republish.rs`), drenagem dedicada de `TaskOutput`, `--node-max-tokens`, `--generation-profile`, `--ledger`, `--tools-file`, dupla chave de opt-in para API paga, modos `luna | mock | mock-v1`. |
| **`orchestrator`** | 3.484 / 903 | 42 | `orchestrator` | `dds`, `security` | Supervisor/monitor DDS-first + ingestão HTTP auxiliar (`axum`, `POST /api/v1/chat/completions`), `state_machine.rs`, registry/reaper de tasks estagnadas (com `--agents-stale-after-ms`, `--registry-interval-ms`, `--control-interval-ms`, `--qos-interval-ms`), `qos_monitor.rs` e `qos_routing.rs` (integração NFCM). |

### 3.4 Execution Plane (Workers de Execução)

| Crate | LOC (`src` / `tests`) | Testes (`#[test]`) | Binários | Features | O que JÁ está implementado |
|---|---:|---:|---|---|---|
| **`agent`** | 6.439 / 2.336 | 70 | `agent` | `dds`, `security` | Worker completo do Execution Plane: claim distribuído com fila bounded (`4×slots`, mín. 16), revalidação no mesh (`read_task_mesh` + `AGENT_CONFIRM_DELAY_MS=50ms` — **0/700 execuções duplicadas sob rajada**, O-2), guard RAII, heartbeat `AgentState` configurável (`--heartbeat-ms`), modo `--adaptive` (`Agent.Capabilities` + barreira Plan/State/Task). **5 engines:** `dds-gateway` (`engine_dds_cloud.rs` — DDS-first sobre `CloudInferenceV2`, suporta streaming e `TurnModel`), `cloud` (`engine_cloud.rs` — OpenRouter direto), `dds`/`http` (locais, exigem `--allow-local-inference`), `mock`. Inclui **`tool_loop.rs` (860 LOC)** para function-calling multi-turno via `ToolCall.Request`, **`coalesce.rs`** (opt-in, redução medida de 200 → 5 chunks / 40×), e **`telemetry.rs`** (JSONL com allowlist sem segredo/prompt/conteúdo). |

### 3.5 Cloud Inference Plane (Egress Cloud Unificado e Ledger)

| Crate | LOC (`src` / `tests`) | Testes (`#[test]`) | Binários | Features | O que JÁ está implementado |
|---|---:|---:|---|---|---|
| **`llm-gateway`** | 2.434 / 782 | 19 | `llm-gateway` | `dds`, `security` | **Promovido a serviço/binário DDS-First** (`main.rs`, `cloud_service.rs`, `dds.rs`, `providers/openrouter_provider.rs`): fronteira única entre o barramento DDS (`LLM.CloudRequest/Result/Error`, `LLM.ProviderStatus`) e provedores cloud (OpenRouter). Impõe `DistributedPolicy` **fail-closed**, dupla trava de gasto (`--allow-paid-api` + `live_requests_enabled`), `Ledger` SQLite opcional/obrigatório (`TESE_REQUIRE_LEDGER`), pool concorrente (`--workers`), rate-limit token bucket (`--rate-limit-rps`), circuit breaker, `failover.rs`, cache determinístico FIFO e heartbeat de status. |
| **`openrouter`** | 3.740 / 954 | 82 | `lockfile_pin` | — | Gateway/SDK Rust completo para OpenRouter (`client.rs` 1.746 LOC): catálogo versionado (`catalog.rs` lendo `config/models.openrouter.toml`), resolução imutável de tiers (`low`/`medium`/`advanced`/`ultra`/`planner`), **descoberta de capacidades e lockfile (`discovery.rs` 685 LOC — snapshot validado com 475 modelos / 151 endpoints)**, **`ledger.rs` (775 LOC — SQLite transacional em micro-USD inteiros, reserva atômica, custo desconhecido cobra reserva integral, fail-closed, sobrevive a reinício, ponte `Budget::with_ledger`)**, streaming SSE com retenção do chunk final até `[DONE]` para consolidar `usage`/custo, erros tipados (`RC_NULL_CONTENT`, etc.). |

### 3.6 Tools / MCP & Governance Planes

| Crate | LOC (`src` / `tests`) | Testes (`#[test]`) | Binários | Features | O que JÁ está implementado |
|---|---:|---:|---|---|---|
| **`mcp-gateway`** | 2.744 / 3.092 | 27 | `mcp-gateway` (`dds`) (+ `mock-mcp-server.rs`) | `dds`, `security` | Gateway de ferramentas sobre `ToolCall.Request` (atualiza a mesma instância — sem tópico `ToolCall.Response`). Contém **cliente MCP real** (`mcp/client.rs` 457 LOC + `mcp/transport.rs` 186 LOC): protocolo JSON-RPC 2.0 stdio `2024-11-05` (`initialize` → `notifications/initialized` → `tools/list` → `tools/call`) + mapeamento canônico `dds_to_mcp_name`/`mcp_to_dds_name`. Claim atômico por `call_id` (`claim.rs`), sandbox de filesystem por directory fd (`openat2`/`RESOLVE_BENEATH` via `rustix` em Unix; fail-closed fora de Unix), ferramentas built-in (`filesystem`, `external`) e governança **fail-closed** via `policy-engine::DistributedPolicy`. |
| **`policy-engine`** | 1.609 / 1.008 | 36 | `policy-engine` | `dds` | Motor de políticas e publicador de `Security.PolicySnapshot` / `Security.PolicyUpdate`. Contém **`distributed.rs` (428 LOC — `DistributedPolicy` compartilhada e estritamente fail-closed)**: sem snapshot válido (`NoSnapshot`), expirado (`>300s`), clock skew futuro (`>5s`), versão não monotônica ou delta quebrado → **NEGA**. `policies.json` **versão 4** (`default_action: "DENY"`, `cloud-only`, `CONFIDENTIAL` com `allowed_providers: []`, allowlist explícita por agente para inferência e ferramentas). |

### 3.7 Observability & Memory

| Crate | LOC (`src` / `tests`) | Testes (`#[test]`) | Binários | Features | O que JÁ está implementado |
|---|---:|---:|---|---|---|
| **`observability`** | 1.823 / 0 | 19 | `observability-collector` | `dds` | Coletor DDS completo: `TraceCollector` (`Execution.Trace` com correlação `trace_id`/`task_id`/`request_id`/`agent_id`/`component_id`, eventos `PLANNER_*`/`LLM_GATEWAY_*`), `QoSCollector` + `QoSStore` (`QoS.Metric`, `QoS.Violation`, `QoS.Discovery`), `trackers.rs` (`CostTracker` reportado/estimado/desconhecido, tokens, RTT) e `sink.rs` JSONL. |
| **`context-store`** | 944 / 565 | 4 | `context-store` (`dds`) | `dds` | Serviço de contexto conversacional sobre `Context.Snapshot` / `Context.Update` com persistência em journal JSONL local e espelhamento DDS. |

### 3.8 Interaction, Management & Studio (Desktop GUI + Multi-Host Daemon + Painel)

| Crate | LOC (`src` / `tests`) | Testes (`#[test]`) | Binários | Features | O que JÁ está implementado |
|---|---:|---:|---|---|---|
| **`client`** | 1.202 / 259 | 6 | `submit-one`, `e2e-bench`, `wf-run` (todos `dds`) | `dds` | Biblioteca `DdsClientDds` + 3 CLIs: `submit-one` (com `--max-tokens`, `--temperature`, `--stream` e `ttfc_ms`), `e2e-bench` (carga sequencial/concorrente com p50/p95/p99; resolve o deadlock de 20+ clientes do Python) e `wf-run` (driver de workload `seq_chain_v1`/`fork_join_v1`/`fork_join_serial_v1` com `wf_assembly.rs`). |
| **`control-panel`** | 3.128 / 685 | 33 | `control-panel` | `dds` | **Porte 100% Rust (fase 910)** do painel operacional local: supervisor de processos (`supervisor.rs`, `process.rs`), catálogo/presets cloud-native apontando para binários Rust (`catalog.rs`, `presets.rs` — zero `python -m`), API HTTP (`server.rs`, `routes_services`, `routes_ops`, `routes_vms`), inventário/execução Ansible (`ansible.rs`, `ansible_runs.rs`, `inventory.rs`), hardware/host status, `test_runner.rs` e interface de chat (`chat.rs`). |
| **`orchestrator-studio`** | 22.801 / 4.691 | 198 | `studio` | `dds` | **Maior crate do workspace (183 arquivos `src/`)**: aplicativo desktop nativo em Rust (`egui` / `eframe 0.36`, fase 800–890). Estado puro desacoplado (`state.rs`), 14 telas/views (`overview`, `machines`, `services`, `agents`, `models`, `inference`, `workflow`, `workload`, `studio_log`, etc.), observação DDS real (`dds_observe`), integração com `studio-node` e `studio-ssh`, execução de workflows via `client`, e **suíte de testes de UI 100% headless via `egui_kittest` / accesskit**. |
| **`studio-node`** | 2.769 / 630 | 55 | `studio-noded` | `dds` | Daemon de nó do Studio: protocolo administrativo HTTP versionado (`protocol.rs`, `server.rs`), log idempotente de operações com reconciliação (`operations.rs`, `storage.rs`), catálogo autoritativo com journal JSONL (`catalog_auth.rs`), atuador/sondas (`actuator.rs`, `probe.rs`) e **heartbeat DDS no 19º tópico `Studio.NodePresence`** (`presence.rs`, 5 s, mDNS eliminado). Empacotável como `.deb` + `systemd`. |
| **`studio-core`** | 567 / 75 | 11 | — (lib) | — | Domínio administrativo compartilhado do Studio: revisões, gerações, validações e catálogo (`catalog.rs`, `revision.rs`). |
| **`studio-ssh`** | 760 / 420 | 16 | — (lib) | — | Bridge SSH nativa em Rust (`russh 0.65` / `russh-keys 0.49`): chave dedicada por instalação (`identity.rs`), política de confiança de host keys (`trust.rs`) e sessões/túneis (`bridge.rs`). |

### 3.9 Experimentação, Benchmark, Interop & Legado Histórico

| Crate | LOC (`src` / `tests` / `benches`) | Testes (`#[test]`) | Binários | Features | O que JÁ está implementado |
|---|---:|---:|---|---|---|
| **`det-responder`** | 685 / 0 / 0 | 7 | `det-responder` | — (puxa `dds`) | Backend determinístico offline de benchmark (não é produção): consome `LLM.InferenceRequest` reais via DDS, deriva etapa exclusivamente via `PROMPT_VERSION:` (`STAGE_TABLE`), emite fixtures byte-idênticas em 2 chunks + erros 400/429/500 e log JSONL. |
| **`benchmarks`** | 1.806 / 143 / 0 | 20 | `dds-bench` | `dds` | Gerador de carga determinístico (Poisson/rajadas, cenários `E1..E5` e `OP1..OP4`) com coleta JSONL. |
| **`spike-interop`** | 1.393 / 0 / 164 | 0 | 10 binários de diagnóstico (`dds`) | `dds` | Sondas de interoperabilidade wire-level Rust↔Python↔C++: `pub-task`, `sub-task`, `pub-stream`, `sub-stream`, `llm-client`, `rtt-bench`, `diag-knobs`, `dump-ops`, `repro-layout`, `workflow-interop`. |
| **`qos-nfcm`** | 3.442 / 609 / 0 | 45 | — (lib) | — | **`[LEGADO — disciplina]`** Controlador Neuro-Fuzzy Cognitive Map para QoS (5 estratégias: `static`, `zadeh`, `fcm`, `fcm-dhl`, `nfcm`; paridade numérica com o artigo em `artigo_fuzzy_extension_qos/`). Mantido para reprodução histórica; fora do caminho crítico adaptativo atual. |

---

## 4. Contratos DDS Completos (6 IDLs, 34 Tópicos)

Todos os IDLs residem em `src/rust/crates/dds-contract/idl/` e são compilados por `dds-contract/build.rs`.

| Módulo / IDL | Qtd | Tópicos | Uso no Caminho Atual |
|---|---:|---|---|
| **Canônicos DataSpace** (`OrchestratorV4.idl` + `OrchestratorDDS.idl`) | **19** | `Tasks`, `AgentRegistry`, `TaskOutput`, `SystemMetrics`, `LLM.InferenceRequest`, `LLM.InferenceResult`, `LLM.InferenceError`, `ServerStatus`, `QoS.RoutingProfile`, `Context.Snapshot`, `Context.Update`, `ToolCall.Request`, `Execution.Trace`, `Security.PolicySnapshot`, `Security.PolicyUpdate`, `QoS.Metric`, `QoS.Violation`, `QoS.Discovery`, **`Studio.NodePresence`** (19º, T-890) | `Tasks`, `AgentRegistry`, `TaskOutput`, `ToolCall.Request`, `Execution.Trace`, `Security.Policy*`, `Context.*`, `Studio.NodePresence` ativos. (`LLM.Inference*`/`ServerStatus` ficam sem writer no caminho cloud-only puro — substituídos pelo overlay `CloudInferenceV2`.) |
| **Workflow v1** (`WorkflowPlanning.idl` / `dds_llm_workflow_v1`) | **5** | `Workflow.Intent`, `Routing.Decision`, `Agent.Capabilities`, `Workflow.Plan`, `Workflow.State` | Base de admissão, decisão, capacidades, plano e estado do `workflow-engine`. |
| **Workflow v2** (`WorkflowPlanningV2.idl` / `dds_llm_workflow_v2`) | **4** | `Workflow.Request`, `Workflow.PlanMeta`, `Workflow.Approval`, `Workflow.Result` | Extensão aditiva do planejador de fronteira (`luna-planner` + `plan_only`/aprovação). |
| **Workflow v3** (`WorkflowPlanningV3.idl` / `dds_llm_workflow_v3`) | **2** | `Workflow.TierDirective`, `Workflow.NodeTiers` | Overlay W4: propaga no wire o tier imutável do usuário e o mapeamento tier/modelo por nó. |
| **Cloud Inference v2** (`CloudInferenceV2.idl` / `dds_llm_cloud_v2`) | **4** | `LLM.CloudRequest`, `LLM.CloudResult`, `LLM.CloudError`, `LLM.ProviderStatus` | **Overlay Cloud-Native DDS-First (Fase 1):** liga `agent --engine dds-gateway` ↔ `llm-gateway` (suporta streaming SSE + `tools_json`/`tool_choice` + `finish_reason` tipado + governança fail-closed). |

### Invariantes de Engenharia que NÃO podem ser quebrados
- **`LLM.*` (legado) é keyless por requisito** (`REQ-003`, correlação por `request_id == task_id`).
- **`ToolCall.Request` atualiza a mesma instância** — **nunca** inventar um tópico `ToolCall.Response`.
- **`TaskOutput` tem chave `(task_id, seq_num)` com convenção por tentativa (`FIX09`)**: `seq_num = retry_count * (1 << 20) + i` (`dds_contract::attempt`).
- **Semântica de execução é estritamente *at-least-once*:** `PENDING(0) → ASSIGNED(1) → RUNNING(2) → DONE(3)/FAILED(4)`; claim distribuído com releitura no mesh (`O-2`); `Exclusive Ownership` ≠ mutex distribuído; `retry_count` ≠ fencing token fim-a-fim.
- **5 perfis nomeados de QoS:** `QoS_LowCost`, `QoS_Balanced`, `QoS_Critical`, `QoS_Failover`, `QoS_StreamLike`; ajuste a quente apenas em `transport priority` e `ownership strength`.
- **Modelo nunca vem livre do LLM:** no caminho `luna-planner` / `openrouter`, o planejador propõe apenas o *tier*, e o Rust resolve o `model_id` pelo catálogo versionado `config/models.openrouter.toml` (sem fallback entre tiers).

---

## 5. Ecossistema de Apoio em `src/rust/` (Fora de `crates/`)

Além das 26 crates, o diretório `src/rust/` contém infraestrutura operacional e experimental completa:

- **`tools/`**: `ws_test.sh`, `ws_test.ps1`, `ws_clippy.sh`, `ws_clippy.ps1` — gates oficiais por crate (classificam código `exit 1` vs ambiente `exit 2`).
- **`config/`**:
  - `config/models.openrouter.toml` — catálogo versionado de tiers (`low`, `medium`, `advanced`, `ultra`, `planner`) com `live_requests_enabled = false`.
  - `config/dds/security/` — fixtures X.509/P7S (CAs, governance, permissions, `generate-certs.sh`) para testes locais de OMG DDS Security.
- **`baselines/py/`**: Harness Python unificado (`driver.py`, `canonical.py`, `cli.py`, `ledger.py`, sistemas `langgraph`, `maf`, `dds_active`, 20+ arquivos de teste `test_*.py`) com comandos offline `plan`, `validate`, `dry-run`, `estimate`, `run-offline`, `report`.
- **`ansible/` & `packaging/` & `scripts/`**: Playbooks de deploy/canary/teardown do `studio-noded`, unit `systemd`, `.desktop`, `build-studio-deb.sh`, `multiprocess_load_harness.sh`, `scripts/ci/check-security-workflows.sh`.
- **`ci/tese-runner/`**: Dockerfile, `networkpolicy.yaml`, `runner-deployment.yaml`, `aceite.sh` e `REGISTRO-VALIDACAO.md`.
- **`docs/`**: Documentação oficial PT-BR (`docs/crates/*.md`, `docs/studio-manual.md`, `docs/studio-ui/`, `docs/history/`).
- **`specs/`**: 35 dossiês SDD com especificações, ADRs, evidências de testes, pilotos (ex.: **Piloto Cloud 4: LangGraph 8/8, MAF 8/8, DDS 8/8**, gasto US$ 0,050), logs de gates e matrizes de rastreabilidade.
- **`workers/laya-worker/`**: Worker Python Laya + harnesses históricos (fase 900–904; **congelado/legado**, fora do caminho cloud-only 100% Rust).

---

## 6. Estado Honesto: O que Está Provado vs. o que Está Bloqueado/Pendente

Esta seção existe para impedir **dois erros opostos**: (a) agir como se nada existisse e (b) declarar pronto o que ainda está bloqueado.

### 6.1 Implementado e Verificado (Com Evidência em Disco)
- **Workspace completo compilando e passando:** 46/46 seções verdes no gate Linux (`tools/ws_test.sh`, VM .62, 2026-12-12, 1.505+ execuções de teste); `cargo audit` com **0 vulnerabilidades** no lock final.
- **Caminho Cloud-Native DDS-First completo em código:** `CloudInferenceV2` + `llm-gateway` binário + `agent --engine dds-gateway` + `mcp-gateway` cliente MCP JSON-RPC 2.0 stdio + `policy-engine` v4 `deny-by-default` + `DistributedPolicy` fail-closed.
- **Planejamento e roteamento 100% Rust:** `luna-planner` (126 testes), `decision-router` (39 testes, loopback DDS real), `frontier-openai` (21 testes), `frontier-runtime` (`luna-run`, 25 testes DDS), `openrouter` (82 testes, lockfile 475 modelos/151 endpoints, ledger SQLite atômico).
- **Resiliência do `workflow-engine`:** journal SQLite com `File::try_lock` cross-platform, outbox drenado e testado com **`kill` real** (`FIX10`), persistência incremental `artifact_chunks` (`FIX13`), `WorkflowOutputBudget` (256 MiB), numeração por tentativa `FIX09`, coalescência de chunks (40×, 200 → 5 chunks), tetos de memória fail-closed no cache (`32 MiB/task`, `256 MiB/processo`).
- **Otimização e Pilotos:** claim distribuído `O-2` com **0/700** duplas sob rajada; `EXP0` (equivalência funcional) concluída; **Piloto Cloud 4** com os três braços (`LangGraph`, `MAF`, `DDS`) fechando **8/8** sem erro; Studio desktop (`orchestrator-studio`) com 198 testes headless (`egui_kittest`) e 19º tópico `Studio.NodePresence`.

### 6.2 Bloqueado por Governança, Metodologia ou Orçamento (**NÃO é falta de código**)
- **Campanha confirmatória (`EXP1`–`EXP4`, `n ≥ 30`) não executada:** gates `G19` (paridade confirmatória) e `G20` (emenda experimental, aprovação do orientador e margens TOST) estão formalmente `BLOCKED`.
- **Chamadas pagas desabilitadas por segurança:** `openrouter.live_requests_enabled = false` em `config/models.openrouter.toml`; gasto realizado na preparação = US$ 0.
- **Seleção e licenças de benchmarks externos:** auditoria de 71 artefatos concluída (`BENCHMARK_LICENSES.md`), mas `REALM-Bench` (sem licença declarada) e `GAIA` (restrição de redistribuição) aguardam decisão do autor/orientador antes de implementar adaptadores.

### 6.3 Pendências Técnicas Reais e Limitações Conhecidas (Dívida Explícita)
1. **O-4b (parcial):** o republisher de terminal foi corrigido e isolado (vermelho→verde em `republish_isolated`), mas o caso de *requeue sem ownership* (`strength 10`) e o teste determinístico de regressão de task travada em processo externo continuam abertos.
2. **Ledger multi-host:** o `Ledger` SQLite em `openrouter` é single-host por design; cenários multi-host requerem reservas hierárquicas ou serviço de admissão central.
3. **Orçamentos por processo quando sem gateway centralizado:** `--budget-micro-usd` (planner) e `--cloud-budget-microusd` (agente em `--engine cloud`) são independentes; o uso de `llm-gateway` unifica o egress de inferência.
4. **Limite de memória de cache por workflow:** o cache de `TaskOutput` aplica tetos por task (32 MiB) e por processo (256 MiB), mas não por workflow (exigiria `workflow_id` em `TaskOutput`, mudança de IDL).
5. **RBAC:** `policy-engine` v4 já aplica `deny-by-default` por `agent_id`/allowlist, mas ainda não há modelo formal de papéis (RBAC).
6. **Ambiente Windows vs. VMs Linux:** no Windows local, `orchestrator-studio` e `studio-ssh` são bloqueados por ausência de NASM (`aws-lc-sys`), e `--features security` requer OpenSSL dev. **Regra operacional do projeto:** editar/commitar no Windows; rodar gate completo, DDS Security e harnesses multi-processo nas VMs Linux (`.62` / `.63`).
7. **Semântica `idlc`:** mudanças de IDL exigem cuidado com metadados XTypes `.c` (ausência de `idlc` no host Windows; overlays v2/v3/cloud_v2 são Rust-to-Rust).

---

## 7. Comandos Canônicos e Armadilhas de Build

### Variáveis obrigatórias (SEMPRE usar)
- **Fora de SMB/CIFS:** `CARGO_TARGET_DIR` DEVE apontar para filesystem local (ex.: `$HOME/.cache/tese-rust-target` no Linux ou `$env:USERPROFILE\.cache\tese-rust-target` no Windows). Build C do CycloneDDS falha ao criar symlinks em SMB.
- **Link estático:** `CYCLONEDDS_STATIC=1` obrigatório para qualquer build/teste com `--features dds`.
- **Descoberta DDS uniforme:** todos os processos do mesmo teste DEVEM compartilhar o mesmo `CYCLONEDDS_URI` (ex.: `CYCLONEDDS_URI='<CycloneDDS><Domain/></CycloneDDS>'` ou XML explícito) e o mesmo `--dds-domain` (domínio `≤ 232`).
- **Testes DDS:** sempre passar `-- --test-threads=1` para evitar contenção de participantes no mesmo domínio.

### Comandos de verificação
```bash
# Linux (VM .62 / .63) — gate oficial completo (46 seções por crate)
export CARGO_TARGET_DIR=$HOME/.cache/tese-rust-target
export CYCLONEDDS_STATIC=1
cd src/rust
cargo fmt --all -- --check
bash tools/ws_clippy.sh
bash tools/ws_test.sh
```

```powershell
# Windows (PowerShell 5.1) — gate por crate (com bypass escopado ao processo)
$env:CARGO_TARGET_DIR = "$env:USERPROFILE\.cache\tese-rust-target"
$env:CYCLONEDDS_STATIC = "1"
Set-Location src\rust
cargo fmt --all -- --check
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ws_clippy.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ws_test.ps1
```

```bash
# Exemplo de teste direcionado (sempre por crate, NUNCA --workspace com features mistas)
CYCLONEDDS_STATIC=1 cargo test -p workflow-engine --features dds -- --test-threads=1
CYCLONEDDS_STATIC=1 cargo test -p agent --features dds -- --test-threads=1
CYCLONEDDS_STATIC=1 cargo test -p llm-gateway --features dds -- --test-threads=1
CYCLONEDDS_STATIC=1 cargo test -p mcp-gateway --features dds -- --test-threads=1
CYCLONEDDS_STATIC=1 cargo test -p dds-dataspace --features dds,security --test security_smoke -- --test-threads=1
```

---

## 8. Mapa Rápido de Navegação ("Preciso mexer em X → vá direto em Y")

| Objetivo | Onde já existe e onde mexer |
|---|---|
| Contrato DDS / tópicos / QoS / `attempt` stride | `crates/dds-contract/idl/*.idl` + `crates/dds-contract/src/{lib,qos}.rs` + `build.rs` |
| Readers/writers DDS, caches fail-closed, `WorkflowSpace` v1/v2/v3 | `crates/dds-dataspace/src/{lib,cache,qos,in_memory,workflow_space*}.rs` |
| Claim distribuído, `dds-gateway`/`cloud` engine, `tool_loop`, coalescência | `crates/agent/src/{dds,claim,engine_dds_cloud,engine_cloud,tool_loop,coalesce,telemetry}.rs` |
| Gateway cloud DDS ↔ OpenRouter (governança, rate-limit, circuit breaker) | `crates/llm-gateway/src/{main,cloud_service,dds,failover,providers/openrouter_provider}.rs` |
| Catálogo OpenRouter, lockfile de endpoints, Ledger SQLite atômico, SSE | `crates/openrouter/src/{catalog,discovery,ledger,client}.rs` + `config/models.openrouter.toml` |
| Planejador Luna, tags `#qos`, compilador v2, `token_policy` | `crates/luna-planner/src/{tags,request_v2,proposal_v2,compiler_v2,token_policy,plan_meta}.rs` |
| Roteador de decisão 100% Rust (`POLICY_V7/Q12 v2`) | `crates/decision-router/src/{router,policy,schema,wire,dds}.rs` |
| DAG engine, validação de decisão, journal SQLite + outbox + chunks | `crates/workflow-engine/src/{decision,dag,journal,runtime,qos_mapper,eligibility}.rs` |
| Runtime de fronteira (`luna-run`) e republicação de semente | `crates/frontier-runtime/src/{lib,bin/luna_run}.rs` |
| Cliente MCP JSON-RPC 2.0 stdio, sandbox `openat2`, `ToolCall.Request` | `crates/mcp-gateway/src/{mcp/client,mcp/transport,claim,service,tools/sandbox}.rs` |
| Políticas v4 `deny-by-default` e `DistributedPolicy` fail-closed | `crates/policy-engine/{policies.json,src/{distributed,rules,engine,service}.rs}` |
| Supervisor HTTP/reaper clássico | `crates/orchestrator/src/{main,dds,http,state_machine,qos_monitor}.rs` |
| Telemetria, traces e custos | `crates/observability/src/{trace_collector,qos_collector,trackers,sink}.rs` |
| Painel operacional local em Rust | `crates/control-panel/src/{catalog,presets,supervisor,server,ansible}.rs` |
| Desktop GUI Studio + daemon multi-host + SSH | `crates/orchestrator-studio/src/`, `crates/studio-node/src/`, `crates/studio-ssh/src/`, `crates/studio-core/src/` |
| Dossiês de arquitetura e evidências mais recentes | `specs/frontier-dag-luna/ARQUITETURA_ATUAL.md`, `specs/experimental-readiness/EXPERIMENTAL_READINESS_REPORT.md`, `specs/experimental-readiness/REMAINING_BLOCKERS.md` |
