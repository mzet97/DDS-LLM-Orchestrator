# Inventário Completo do que foi Implementado em `src/rust`

> **Snapshot auditado diretamente no código-fonte** (`src/rust/Cargo.toml`, `crates/*`, `workers/*`, `baselines/*`, `benchmarks/*`, `config/*`, `specs/*`, `ansible/*`, `ci/*`, `packaging/*`).
> **Toolchain & Workspace:** Rust Edition 2021 · MSRV `1.89` (`rust-toolchain.toml` stable) · Cargo resolver `2` · `warnings = "deny"` · Eclipse CycloneDDS pinado (`cyclonedds = "=3.0.1"`, `cyclonedds-rust-sys = "=1.2.1"`, `cyclonedds-build = "=3.0.1"`).

---

## 1. Visão Geral e Números do Workspace

O diretório `src/rust/` concentra a migração completa DDS-first do **DDS-LLM-Orchestrator** para Rust, somada às frentes de interface desktop (**Studio**), painel operacional (**Control Panel**), roteamento adaptativo (**Fase 900 / Laya**), planejamento de fronteira (**Frontier DAG / Luna**) e caminho **Cloud-Only (OpenRouter)**.

| Dimensão | Quantidade / Estado |
|---|---|
| Crates no workspace (`Cargo.toml`) | **26 crates** (20 com executáveis + 6 bibliotecas puras) |
| Arquivos `.rs` em `crates/` (excluindo `target/`) | **570 arquivos** |
| Linhas de código Rust (`crates/`) | **110.697 LOC** |
| Arquivos IDL em `crates/dds-contract/idl/` | **6 IDLs** |
| Tópicos DDS definidos no contrato | **34 tópicos** (19 canônicos + 15 em 4 overlays aditivos) |
| Binários executáveis (`[[bin]]` / `main.rs` / `src/bin`) | **34 binários** |
| Subsistemas auxiliares fora de `crates/` | `workers/laya-worker`, `baselines/py`, `benchmarks/protocolbench`, `dataset_builds/`, `ansible/`, `packaging/`, `ci/`, `config/`, `scripts/`, `tools/`, `abi-snapshots/` |
| Fases e frentes SDD em `specs/` | **35 pastas de especificação** (`000`–`912` + `experimental-readiness` + `frontier-dag-luna` + `frontier-rust-decision-router`) |

### Arquitetura em Camadas

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│ Interface, Operação & Benchmarks                                             │
│ orchestrator-studio (egui GUI) · studio-node · studio-ssh · studio-core      │
│ control-panel (supervisor/API) · benchmarks (dds-bench) · det-responder      │
│ spike-interop · baselines/py (MAF/LangGraph/DDS) · benchmarks/protocolbench  │
├──────────────────────────────────────────────────────────────────────────────┤
│ Roteamento Adaptativo, Frontier DAG & Cloud-Only (Fases 900+ / Frontier)     │
│ workflow-engine · frontier-runtime (luna-run) · luna-planner                 │
│ decision-router · openrouter · frontier-openai · workers/laya-worker (Py)    │
├──────────────────────────────────────────────────────────────────────────────┤
│ Serviços Distribuídos de Suporte                                             │
│ context-store · policy-engine · mcp-gateway · observability                  │
├──────────────────────────────────────────────────────────────────────────────┤
│ Plano de Controle, Execução & Inferência                                     │
│ orchestrator (axum + scheduler + NFCM) · agent (claim + engines)             │
│ llm-gateway (cloud DDS gateway) · client (submit + drivers) · qos-nfcm       │
├──────────────────────────────────────────────────────────────────────────────┤
│ Contrato Único & Plano de Dados DDS                                          │
│ dds-dataspace (WaitSet, loans zero-copy, DashMap, writer pool, Security)     │
│ dds-contract (6 IDLs, 34 tópicos, 5 perfis QoS) · orch-common                │
└──────────────────────────────────────────────────────────────────────────────┘
```

---

## 2. Contrato DDS (6 IDLs · 34 Tópicos · 5 Perfis QoS)

Definido em `crates/dds-contract/` com geração de código via `build.rs` + `cyclonedds-build` (sob `--features dds`) e mocks campo-a-campo para testes offline (sem `--features dds`).

### 2.1. IDLs em `crates/dds-contract/idl/`

1. `OrchestratorDDS.idl` — inferência LLM (tipos `LLM.*` keyless por requisito) e `ServerStatus`.
2. `OrchestratorV4.idl` — orquestração principal (`Task`, `TaskOutput`, `AgentState`, contexto, ferramentas, políticas, observabilidade e `StudioNodePresence`).
3. `WorkflowPlanning.idl` — Fase 900 (roteamento adaptativo Laya).
4. `WorkflowPlanningV2.idl` — Frontier DAG v2 (requisições, metadados de plano, aprovação e resultado).
5. `WorkflowPlanningV3.idl` — overlay aditivo de tier/modelo por requisição e por nó do plano.
6. `CloudInferenceV2.idl` — overlay aditivo do Cloud Inference Plane (streaming SSE e tool calls).

### 2.2. Inventário de Tópicos DDS

| Grupo / Overlay | Qtde | Tópicos |
|---|---|---|
| **Canônicos (`topics::ALL`)** | 19 | `Tasks`, `AgentRegistry`, `TaskOutput`, `SystemMetrics`, `LLM.InferenceRequest`, `LLM.InferenceResult`, `LLM.InferenceError`, `ServerStatus`, `QoS.RoutingProfile`, `Context.Snapshot`, `Context.Update`, `ToolCall.Request`, `Execution.Trace`, `Security.PolicySnapshot`, `Security.PolicyUpdate`, `QoS.Metric`, `QoS.Violation`, `Studio.NodePresence` (19º tópico, T-890), `QoS.Discovery` |
| **Fase 900 (`workflow_topics::ALL`)** | 5 | `Workflow.Intent`, `Routing.Decision`, `Agent.Capabilities`, `Workflow.Plan`, `Workflow.State` |
| **Frontier DAG v2 (`workflow_v2_topics::ALL`)** | 4 | `Workflow.Request`, `Workflow.PlanMeta`, `Workflow.Approval`, `Workflow.Result` |
| **Tier/Modelo v3 (`workflow_v3_topics::ALL`)** | 2 | `Workflow.TierDirective`, `Workflow.NodeTiers` |
| **Cloud Inference v2 (`cloud_inference_topics::ALL`)** | 4 | `LLM.CloudRequest`, `LLM.CloudResult`, `LLM.CloudError`, `LLM.ProviderStatus` |

### 2.3. Perfis QoS, Convenções e Segurança

- **Perfis QoS (`profiles::ALL`):** `QoS_Critical`, `QoS_Failover`, `QoS_StreamLike`, `QoS_LowCost`, `QoS_Balanced`.
- **Papéis de Ownership:** `STRENGTH_ORCHESTRATOR`, `STRENGTH_AGENT`, `STRENGTH_CLIENT`.
- **Numeração de `TaskOutput` por tentativa (`attempt::seq_base`, FIX09):** passo `ATTEMPT_SEQ_STRIDE = 1 << 20` para evitar colisão de chave `(task_id, seq_num)` entre retentativas sem alterar o IDL.
- **DDS Security (opt-in via `--features dds,security`):** autenticação mútua X.509, governança e permissões assinadas (`.p7s`) e criptografia RTPS; modo **local-only** por padrão, com PKI de teste e scripts de produção/rotação em `config/dds/security/`.

---

## 3. Inventário dos 26 Crates

### Tabela Resumo

| Crate | Tipo | Features | Binários | Arquivos (`src` / `tests`) | LOC |
|---|---|---|---|---:|---:|
| `orch-common` | Lib | — | — | 1 / 0 | 678 |
| `dds-contract` | Lib | `dds`, `security` | — | 7 / 9 | 4.024 |
| `dds-dataspace` | Lib + Bin | `dds`, `security` | `security_echo` | 13 / 17 (+2 benches) | 11.712 |
| `qos-nfcm` | Lib | — | — | 11 / 4 | 3.970 |
| `agent` | Lib + Bin | `dds`, `security` | `agent` | 14 / 10 | 8.187 |
| `orchestrator` | Lib + Bin | `dds`, `security` | `orchestrator` | 9 / 6 | 4.030 |
| `llm-gateway` | Lib + Bin | `dds`, `security` | `llm-gateway` | 7 / 2 | 2.926 |
| `client` | Lib + Bins | `dds` | `e2e-bench`, `submit-one`, `wf-run` | 6 / 1 | 1.362 |
| `context-store` | Lib + Bin | `dds` | `context-store` | 5 / 2 | 1.392 |
| `policy-engine` | Lib + Bin | `dds` | `policy-engine` | 8 / 5 | 2.371 |
| `mcp-gateway` | Lib + Bins | `dds`, `security` | `mcp-gateway`, `mock-mcp-server` | 18 / 17 | 5.284 |
| `observability` | Lib + Bin | `dds` | `observability-collector` | 9 / 0 | 1.625 |
| `workflow-engine` | Lib + Bins | `dds` | `wf-run`, `wf-observe`, `dag_validate` | 14 / 5 | 7.231 |
| `openrouter` | Lib + Bin | — | `lockfile_pin` | 6 / 5 | 4.627 |
| `frontier-openai` | Lib | — | — | 2 / 1 | 882 |
| `decision-router` | Lib + Bin | `dds`, `security` | `decision-router` | 14 / 2 | 2.647 |
| `luna-planner` | Lib + Bin | `dds`, `research-openai` | `luna-probe` | 20 / 4 | 7.095 |
| `frontier-runtime` | Lib + Bin | `dds` | `luna-run` | 2 / 4 | 2.555 |
| `studio-core` | Lib | — | — | 4 / 1 | 585 |
| `studio-node` | Lib + Bin | `dds` | `studio-noded` | 19 / 2 | 3.096 |
| `studio-ssh` | Lib | — | — | 6 / 2 | 1.068 |
| `orchestrator-studio` | Lib + Bin | `dds` | `studio` | 183 / 29 | 25.977 |
| `control-panel` | Lib + Bin | `dds` | `control-panel` | 19 / 4 | 3.520 |
| `benchmarks` | Lib + Bin | `dds` | `dds-bench` | 8 / 1 | 1.805 |
| `det-responder` | Bin | — (puxa `dds`) | `det-responder` | 3 / 0 | 641 |
| `spike-interop` | Lib + Bins | `dds` | 10 utilitários CLI | 11 / 0 (+1 bench) | 1.407 |

*(Nota: o total de arquivos `.rs` em `crates/` inclui arquivos de testes unitários aninhados sob `src/` e `build.rs`/`benches/`, totalizando 570 arquivos e 110.697 LOC.)*

---

### 3.1. Camada 1 — Núcleo Comum e Plano de Dados DDS

#### `orch-common` (`crates/orch-common`, 678 LOC)
- **Função:** biblioteca base de tipos compartilhados, enums do wire (como `ModelSpecialization`), configuração, métricas com contadores atômicos e instrumentação estruturada via `tracing` (JSON).
- **Módulos:** `lib.rs` (módulo único).

#### `dds-contract` (`crates/dds-contract`, 4.024 LOC)
- **Função:** contrato DDS único do workspace. Gera os tipos Rust diretamente dos 6 IDLs via `cyclonedds-build` (`build.rs`) sob `--features dds`, mantendo mocks fiéis quando compilado sem `dds`.
- **Módulos:** `lib.rs` (constantes de 34 tópicos e 5 perfis, módulo `attempt`), `qos.rs` (knobs online e estruturais), `roles.rs` (ownership strengths), `workflow_mock.rs`, `workflow_mock_v2.rs`, `workflow_mock_v3.rs`, `cloud_inference_mock.rs`.
- **Testes (9 suítes):** `contract_v4`, `mock_parity`, `async_soundness`, `cloud_inference_contract`, `t808_model_specialization`, `t809_reproducibility` (congela reprodutibilidade do binding crates.io), `workflow_planning_fixture`, `workflow_planning_v2_fixture`, `workflow_planning_wire`.

#### `dds-dataspace` (`crates/dds-dataspace`, 11.712 LOC)
- **Função:** camada DDS completa que substitui `src/orchestrator/dds_backend/`. Remove os gargalos de GIL e polling do Python com `SharedWaitSet` (1 thread de espera por `DataSpace`, entrega orientada a eventos), empréstimos zero-copy (`take_loan` / `write_loan`), caches sharded lock-free (`DashMap`), pool paralelo de escritores (`crossbeam-channel` MPMC) e listener nativo de liveliness. Inclui `InMemoryDataSpace` para ablações (EXP1a) e espaços dedicados aos overlays `workflow_space` v1/v2/v3.
- **Módulos:** `lib.rs`, `api.rs`, `cache.rs`, `dispatch.rs`, `in_memory.rs`, `monitor.rs`, `qos.rs`, `shutdown.rs`, `writer_pool.rs`, `workflow_space.rs`, `workflow_space_v2.rs`, `workflow_space_v3.rs`, `bin/security_echo.rs`.
- **Testes (17 suítes) + 2 benchmarks:** `cache`, `contract`, `lifecycle`, `llm_result_backlog`, `monitor`, `qc_e2e`, `security_smoke` (multi-processo DDS Security), `shared_waitset`, `streams`, `t808_contract`, `t808_dds`, `workflow_space`, `workflow_space_dds`, `workflow_space_v2_dds`, `workflow_space_v3`, `write_loan`, `writer_pool`.

---

### 3.2. Camada 2 — Plano de Execução, Controle e Inferência

#### `agent` (`crates/agent`, 8.187 LOC, bin: `agent`)
- **Função:** worker do Execution Plane. Reivindica tasks `PENDING` via DDS com revalidação contra a malha (`read_task_mesh` + janela de confirmação configurável `AGENT_CONFIRM_DELAY_MS`, O-2 com 0/700 duplas sob rajada), publica `AgentRegistry` (heartbeat dedicado), executa inferência e publica chunks em `TaskOutput` (com coalescência opcional) e estado terminal em `Tasks`.
- **Engines implementadas:**
  - `engine_dds.rs` (`DdsEngine`): inferência local via `LLM.InferenceRequest`/`Result`/`Error` contra `llama-server` C++ (streaming paritário com HTTP, O-1).
  - `engine_http.rs`: inferência HTTP direta contra backend compatível.
  - `engine_cloud.rs` (`CloudEngine`): inferência cloud-only direta via `openrouter`, com orçamento `--cloud-budget-microusd` e telemetria allowlisted `--telemetry-jsonl`.
  - `engine_dds_cloud.rs`: delegação cloud DDS-first ao `llm-gateway` (`--engine dds-gateway`) via overlay `CloudInferenceV2`.
  - `MockEngine` (`engine.rs`): testes offline sem rede/DDS.
- **Recursos extras:** `adaptive.rs` (barreira `--adaptive` da Fase 900, consultando `AgentRegistry` e capabilities), `tool_loop.rs` (loop de chamadas de ferramentas via `ToolCall.Request` com `mcp-gateway`), `coalesce.rs`, `telemetry.rs`, `heartbeat.rs`.
- **Testes (10 suítes):** `adaptive_barrier`, `agent_e2e`, `cloud_e2e`, `coalesce_dds`, `engine`, `engine_dds`, `engine_overhead`, `o4b_observer`, `o4b_process`, `writer_reuse`.

#### `orchestrator` (`crates/orchestrator`, 4.030 LOC, bin: `orchestrator`)
- **Função:** Control Plane que substitui `src/orchestrator/orchestrator/`. Atua como monitor/supervisor de recuperação e gateway HTTP de ingestão (Axum), mantendo o modelo data-centric padrão (agentes fazem claim direto via DDS).
- **Módulos:** `http.rs` e `http_config.rs` (API HTTP Axum com autenticação/validação), `dds.rs` (loop de controle, registry, reaper de tasks estagnadas, timers configuráveis O-4/O-5), `state_machine.rs` (transições de `Task`), `qos_monitor.rs`, `qos_routing.rs` (integração opt-in com `qos-nfcm` via `--fuzzy-routing`/`--qos-manager`), `lib.rs` (scheduler com fila de prioridade `BinaryHeap`, selector por especialização).
- **Testes (6 suítes):** `control_loop`, `fuzzy_routing`, `qos_manager`, `qos_monitor`, `reaper`, `scheduler` (+ `http_tests.rs`).

#### `llm-gateway` (`crates/llm-gateway`, 2.926 LOC, bin: `llm-gateway`)
- **Função:** Cloud Inference Plane Gateway sobre DDS. Media requisições `LLM.CloudRequest` (e fluxo `LLM.*`) para provedores cloud (OpenRouter) com concorrência multi-worker (`tokio::sync::Semaphore`), governança distribuída fail-closed integrada ao `policy-engine`, cache determinístico, rate-limit / tratamento 429, failover cascading com circuit breaker (T-424), streaming SSE e suporte a function calling (`CloudInferenceV2`).
- **Módulos:** `lib.rs`, `main.rs`, `dds.rs`, `cloud_service.rs`, `failover.rs`, `providers/mod.rs`, `providers/openrouter_provider.rs`.
- **Testes (2 suítes):** `cloud_gateway`, `gateway`.

#### `client` (`crates/client`, 1.362 LOC, bins: `submit-one`, `e2e-bench`, `wf-run`)
- **Função:** cliente DDS assíncrono que usa um único participante para atender ≥ 50 clientes concorrentes sem deadlock (resolvendo o limite de 20 do Python). `submit()` publica `Task PENDING`, coleta `TaskOutput`s ordenados por `seq_num` e aguarda `DONE` + chunk `is_final`.
- **Binários:**
  - `submit-one`: submissão one-shot de task com `--max-tokens`, `--temperature`, `--stream`, `--timeout-ms` e medição de `ttfc_ms`.
  - `e2e-bench`: carga de N tasks (sequencial ou `--concurrent`) com percentis p50/p95/p99.
  - `wf-run` (legado de benchmark): driver de workloads `seq_chain_v1`, `fork_join_v1`, `fork_join_serial_v1` com montagem de prompts (`wf_assembly.rs`) e registro JSON (`bin/wf/record.rs`).

#### `qos-nfcm` (`crates/qos-nfcm`, 3.970 LOC)
- **Função:** `[LEGADO — disciplina]` porte Rust de `src/orchestrator/neuro_fuzzy/`. Implementa o controlador Neuro-Fuzzy Cognitive Map para seleção adaptativa e interpretável de perfis QoS, fora do hot path DDS-first (desligado por padrão).
- **Estratégias implementadas:** `StaticDecider`, Zadeh Extension Principle (`zadeh.rs`), FCM (`fcm.rs`), FCM-DHL (`trainer.rs`), NFCM (`nfcm.rs`), além de baselines (`baselines.rs`: FixedRules, Mamdani, UCB1, SW-UCB), funções de pertinência (`membership.rs`), utilidade (`utility.rs`), estabilidade (`stability.rs`) e gerador de dataset (`dataset.rs`).
- **Testes (4 suítes):** `fcm_parity`, `nfcm_robustness`, `zadeh_parity`, `zadeh_robustness`.

---

### 3.3. Camada 3 — Serviços Distribuídos de Suporte

#### `context-store` (`crates/context-store`, 1.392 LOC, bin: `context-store`)
- **Função:** serviço de persistência de contexto conversacional sobre `Context.Snapshot` e `Context.Update`.
- **Módulos:** `store.rs` (trait async `ContextStore` com merge de deltas e expiração TTL), `local.rs` (`LocalContextStore` com `DashMap` + journal JSONL append-only), `service.rs` (loop de ingestão/espelhamento DDS), `main.rs`.
- **Testes (2 suítes):** `dds_ingest`, `store`.

#### `policy-engine` (`crates/policy-engine`, 2.371 LOC, bin: `policy-engine`)
- **Função:** motor de políticas de segurança e fonte da verdade que publica `Security.PolicySnapshot` e processa deltas `Security.PolicyUpdate`.
- **Módulos:** `engine.rs` (avaliação local de `ToolCallRequest`: nível de segurança, allow/blocklist, rate limit de 60 s por agente), `rules.rs` (avaliação de `policies.json` para `llm_inference` e `tool_call`), `cache.rs` (cache `DashMap` com TTL), `distributed.rs` (`DistributedPolicy` fail-closed consumida por `llm-gateway` e `mcp-gateway`), `service.rs`, `error.rs`, `main.rs`.
- **Testes (5 suítes):** `cache`, `dds_roundtrip`, `engine`, `rules`, `service_inmemory`.

#### `mcp-gateway` (`crates/mcp-gateway`, 5.284 LOC, bins: `mcp-gateway`, `mock-mcp-server`)
- **Função:** fronteira de execução de ferramentas via `ToolCall.Request` (atualizando a mesma instância no tópico, sem tópico separado de resposta), com governança fail-closed via snapshots/updates DDS versionados e proteção contra execução duplicada.
- **Recursos implementados:**
  - `tools/filesystem.rs` + `tools/sandbox.rs`: `filesystem.read_file`, `write_file`, `list_directory` com sandbox estrito (no Unix usa `openat2`/`RESOLVE_BENEATH` e directory fd contra path traversal e symlinks; fora do Unix falha fechado com erro tipado).
  - `mcp/` (`client.rs`, `transport.rs`, `error.rs`, `testing.rs`): modo **cliente MCP real** (`--mcp-server`) via stdio JSON-RPC (com `mock-mcp-server` para testes).
  - `tools/external.rs`: registro tipado de ferramentas externas (`github`, `web`, `database`, `ci-cd`) retornando `ToolError::NotConfigured` explicitamente (honestidade documental — sem implementação fictícia).
  - `claim.rs`, `dds.rs`, `policy.rs`, `handler.rs`, `service.rs`.
- **Testes (17 suítes):** `claim`, `claim_diag`, `dds_policy`, `dds_policy_recovery`, `exactly_once`, `exactly_once_dds`, `executor_isolated`, `filesystem`, `mcp_client`, `mcp_service`, `mcp_stdio`, `overload`, `policy`, `registry`, `sandbox_adversarial` (+ `common/`).

#### `observability` (`crates/observability`, 1.625 LOC, bin: `observability-collector`)
- **Função:** stack de observabilidade unificada (porte de `observability/`, `qos_collector/`, `trace_collector/` e `metrics/`).
- **Módulos:** `events.rs` (schema unificado de eventos), `sink.rs` (`EventSink` + escrita JSONL), `qos_store.rs` (store em memória via `DashMap` + snapshot JSONL), `qos_collector.rs` (`QoS.Metric`, `QoS.Violation`, `QoS.Discovery`), `trace_collector.rs` (`Execution.Trace`), `trackers.rs` (tokens, RTT e custo com contadores atômicos), `dds.rs`, `main.rs`.

---

### 3.4. Camada 4 — Roteamento Adaptativo, Frontier DAG e Cloud-Only

#### `workflow-engine` (`crates/workflow-engine`, 7.231 LOC, bins: `wf-run`, `wf-observe`, `dag_validate`)
- **Função:** núcleo de validação, planejamento, persistência e execução de workflows DAG da Fase 900 e Frontier. Trata toda decisão de modelo (`Routing.Decision`) como **dado não confiável** até passar pela validação determinística em Rust.
- **Módulos:**
  - `decision.rs`: validador de `Routing.Decision` (pin de checkpoint e calibração, TTL, orçamento, modo `shadow_only` quando pin ausente/divergente).
  - `capability_catalog.rs` & `eligibility.rs`: catálogo versionado de capabilities e elegibilidade de agentes.
  - `dag.rs`: validação topológica, aciclicidade, dependências e limites de plano DAG.
  - `qos_mapper.rs`: mapeamento determinístico de intenção QoS para parâmetros de execução.
  - `journal.rs`: journal transacional em SQLite (`rusqlite` bundled) com lock de instância, recovery de estados `IN_DOUBT` e controle de revisões/cancelamento.
  - `engine.rs` & `runtime.rs`: máquina de estados do workflow, materialização de tasks físicas (`laya1-*`), barreira de conclusão, aprovação e loop DDS.
  - `planner_http.rs`: cliente HTTP legado para planner externo.
  - `task_id.rs`: geração determinística/estruturada de IDs de task por plano/nó.
- **Binários:** `wf-run` (execução completa do engine), `wf-observe` (observador passivo em modo shadow), `dag_validate` (validador CLI de DAG).
- **Testes (5 suítes):** `decision_validator`, `eligibility`, `engine_state`, `parity_request`, `streaming_resilience`.

#### `openrouter` (`crates/openrouter`, 4.627 LOC, bin: `lockfile_pin`)
- **Função:** único ponto de egress externo cloud-only (`POST /chat/completions` com streaming SSE), substituindo inferência local no caminho cloud-only.
- **Módulos:**
  - `catalog.rs`: carregamento e validação de `config/models.openrouter.toml` (tiers `low`, `medium`, `advanced`, `ultra`, `planner`; revisão de catálogo; segunda chave de opt-in `live_requests_enabled`).
  - `ledger.rs`: orçamento em micro-USD com reserva atômica pré-conexão (custo ausente cobra a reserva integral, nunca zero) e contrato compartilhado com o ledger Python.
  - `client.rs`: transporte HTTP (`rustls`), streaming SSE, erros tipados e redação de segredos (`OPENROUTER_API_KEY` nunca vai para log/CLI).
  - `discovery.rs`: verificação/resolução de modelos.
  - `bin/lockfile_pin.rs`: utilitário de verificação/pinagem de lock experimental.
- **Testes (5 suítes):** `experimental_lock`, `ledger_budget`, `ledger_process`, `ledger_python_contract`, `mock_server`.

#### `frontier-openai` (`crates/frontier-openai`, 882 LOC)
- **Função:** cliente compartilhado da Responses API da OpenAI (para `gpt-6-luna`), usado por `decision-router` e `luna-planner` (sob feature `research-openai`).
- **Módulos:** `lib.rs` (Structured Outputs via `json_schema` estrito, `store: false`, `reasoning.effort`, retries apenas em 429 temporário/5xx com backoff+jitter, orçamento micro-USD pré-chamada, guarda SSRF HTTPS-only exceto loopback, redação de segredos), `dotenv.rs`.
- **Testes (1 suíte):** `fake_server` (100% offline em loopback).

#### `decision-router` (`crates/decision-router`, 2.647 LOC, bin: `decision-router`)
- **Função:** Frontier Decision Router 100% Rust (sem Python em produção). Assina `Workflow.Intent`, classifica os 12 eixos sob `POLICY_V7` / `QUESTIONS_REVISION = 2` via `gpt-6-luna` (OpenAI Responses), valida o contrato e publica `Routing.Decision` nos tópicos DDS da Fase 900.
- **Módulos:** `contract.rs` (`Q12Decision`), `policy.rs`, `schema.rs`, `router.rs` (`DecisionRouter`, modos shadow/active), `provider/mod.rs` (`DecisionProvider`, `MockProvider`), `provider/openai.rs` (`OpenAiProvider`, `PriceTable`), `dds.rs`, `wire.rs`, `digest.rs`, `audit.rs`, `eval.rs`, `config.rs`, `main.rs`.
- **Testes (2 suítes):** `dds_loopback`, `openai_fake_server` (100% offline via mock/fake server).

#### `luna-planner` (`crates/luna-planner`, 7.095 LOC, bin: `luna-probe`)
- **Função:** planejador de fronteira (**Frontier DAG**). Implementa a regra ADR-01: o QoS pertence exclusivamente ao usuário (decisão determinística a partir das tags), enquanto o modelo Luna propõe apenas o DAG. O modelo de cada nó nunca vem do texto do LLM — o Luna propõe o tier e o Rust resolve o modelo pelo catálogo `models.openrouter.toml`.
- **Módulos:**
  - `tags.rs`: parser estrito do bloco inicial delimitado por `---` (inclui diretivas como `#privacy:local_only`).
  - `request.rs` / `request_v2.rs`: `WorkflowRequest` canônico v1/v2 e gate de política (rejeita `#privacy:local_only` antes de chamada externa; controla anexos).
  - `proposal.rs` / `proposal_v2.rs` & `prompt.rs` / `prompt_v2.rs`: esquemas e prompts do planejador v1/v2.
  - `compiler.rs` / `compiler_v2.rs`: compiladores de proposta em plano DAG validado.
  - `adapter.rs` / `adapter_v2.rs`: adaptadores do planejador para o `workflow-engine`.
  - `backend.rs` (OpenAI, `research-openai`) & `backend_openrouter.rs` (caminho ativo via `openrouter`).
  - `plan_meta.rs`, `token_policy.rs`, `digest.rs`, `wire.rs` (projeções DDS v1/v2/v3), `audit.rs`, `bin/luna_probe.rs`.
- **Testes (4 suítes):** `adapter_v2_diagnostics`, `compiler`, `compiler_v2`, `package_fixtures`.

#### `frontier-runtime` (`crates/frontier-runtime`, 2.555 LOC, bin: `luna-run`)
- **Função:** runtime do caminho de fronteira (exclusivo sob `--features dds`), conectando `workflow-engine` e `luna-planner` sem ciclo de dependências, mantendo `wf-run` intacto para o caminho legado.
- **Recursos:** executa o loop do engine com `LunaPlannerAdapter`, aplica a política de admissão de fronteira (revisão de catálogo + `calibration-pin`), consome `Workflow.Request` v2 e diretivas de tier v3 (`Workflow.TierDirective` / `Workflow.NodeTiers`), aplica dupla chave de opt-in de gasto (`--allow-paid-api` + catálogo `live_requests_enabled = true`) e journal SQLite.
- **Testes (4 suítes):** `frontier_path`, `frontier_path_v2`, `output_assembly`, `seed_republish`.

---

### 3.5. Camada 5 — DDS Orchestrator Studio e Painel de Controle

#### `studio-core` (`crates/studio-core`, 585 LOC)
- **Função:** domínio administrativo puro (sem I/O nem rede) do DDS Orchestrator Studio. Implementa revisões condicionais (OCC), gerações de intenção, catálogo compartilhado, snapshots, cursores e tombstones compartilhados entre GUI, nó e autoridade.
- **Módulos:** `catalog.rs`, `revision.rs`, `lib.rs` (+ `tests/catalog_integration.rs`).

#### `studio-node` (`crates/studio-node`, 3.096 LOC, bin: `studio-noded`)
- **Função:** daemon administrativo local (HTTP localhost `:4317`, Axum) instalado em cada host da malha Studio.
- **Recursos:** protocolo administrativo versionado (`protocol.rs`), log idempotente de operações com reconciliação (`operations.rs`) persistido em SQLite (`storage.rs`, com compatibilidade JSON), catálogo compartilhado autoritativo com journal (`catalog_auth.rs`), autenticação de catálogo (`auth`), sondagem e atuação em serviços locais (`probe.rs`, `actuator.rs`), rotas HTTP (`server.rs`, `routes_catalog.rs`, `routes_services.rs`) e heartbeat DDS no 19º tópico canônico `Studio.NodePresence` (`presence.rs`, sob `--features dds` + `STUDIO_NODE_DDS_DOMAIN`).
- **Testes (2 suítes + testes unitários DDS/storage/operations):** `auth`, `server_api`.

#### `studio-ssh` (`crates/studio-ssh`, 1.068 LOC)
- **Função:** bridge SSH 100% embutida via `russh` (sem invocar `ssh`, `scp`, `sshpass` ou shell; sem senha nem agent forwarding). Gera chave dedicada por instalação (`identity.rs`), verifica host keys explicitamente no handshake (`trust.rs`) e estabelece túneis/pontes (`bridge.rs`).
- **Testes (2 suítes):** `bridge_isolated`, `identidade_aleatoria`.

#### `orchestrator-studio` (`crates/orchestrator-studio`, 25.977 LOC, bin: `studio`)
- **Função:** aplicativo desktop nativo multi-host em `egui`/`eframe` (maior crate do workspace: 183 arquivos em `src/` e 29 suítes de teste, incluindo testes de UI com `egui_kittest`). A lógica de apresentação vive em `state::AppState` (pura e testável sem janela), sem dados fictícios.
- **Subsistemas implementados:**
  - **Descoberta & Topologia DDS:** `dds_observe/` (observador real dos tópicos DDS), `discovery/` (descoberta via `Studio.NodePresence` + merge com catálogo).
  - **Gestão Multi-Host & Catálogo:** `machines/`, `catalog_remote/` (sincronização/polling com autoridade), `ssh_session/` (aprovação de host key e túneis via `studio-ssh`), `services/`, `models/` (scan e polling de artefatos GGUF/modelos), `launch/` e `runner/` (preparação, execução e controle de processos/benchmarks).
  - **Execução & Inspeção:** `agents.rs`, `inference/` (composer, endpoint, geração e transcrição), `workload/` (despacho de carga), `workflow/`, `overview/`, `studio_log/`.
  - **Telas (`views/`, 105 arquivos):** `overview`, `topology` (mesh visual e abas), `machines`, `node`, `services`, `models`, `agents`, `inference`, `dispatch`, `launch`, `workflow`, `tools`, `logs`, `shared_catalog`, `ssh`, além de design system próprio (`theme.rs`, `kit/`, `header_widget.rs`, `panel_header.rs`).
- **Testes (29 suítes):** 17 suítes `kittest*` de interface + 12 suítes de integração wire/DDS/SSH (`agents_wire`, `dds_live`, `inference_wire`, `machines_wire`, `machines_wire_b`, `node_origin`, `services_wire`, `shared_catalog_wire`, `ssh_session_live`, `token_wire`, `workload_wire`, `protected_kittest`).

#### `control-panel` (`crates/control-panel`, 3.520 LOC, bin: `control-panel`)
- **Função:** migração Rust de `src/control_panel/` (Fase 910). Supervisor local de processos dos binários Rust atuais com API HTTP Axum.
- **Módulos:** `supervisor.rs` & `process.rs` (ciclo de vida dos serviços), `catalog.rs` & `presets.rs` (catálogo de serviços e presets), `hardware.rs` & `host_status.rs` (inspeção de CPU/GPU/memória/host), `inventory.rs` (inventário Ansible com redação de segredos), `ansible.rs` & `ansible_runs.rs` (execução de playbooks), `test_runner.rs` (execução de suítes de teste), `chat.rs` (construção/envio de mensagens, opcionalmente via `client/dds`), `server.rs`, `routes_services.rs`, `routes_ops.rs`, `routes_vms.rs`, `config.rs`, `settings.rs`.
- **Testes (4 suítes):** `ansible_and_modules`, `catalog`, `inventory`, `process_and_api`.

---

### 3.6. Camada 6 — Benchmarks, Interoperabilidade e Testes Determinísticos

#### `benchmarks` (`crates/benchmarks`, 1.805 LOC, bin: `dds-bench`)
- **Função:** gerador de carga e driver DDS para os cenários `E1`–`E5` e `OP1`–`OP4`, gravando métricas em JSONL compatível com a análise estatística Python (`benchmarks/qualificacao/analysis/`).
- **Módulos:** `rng.rs` (`xoshiro256**` determinístico), `regimes.rs` (leve/moderada/pesada), `generator.rs` (chegadas Poisson, rajadas e prompts lognormal), `scenarios.rs`, `metrics.rs` (`RequestRecord`), `driver.rs` (feature `dds`), `main.rs`.
- **Testes (1 suíte):** `dds_loopback`.

#### `det-responder` (`crates/det-responder`, 641 LOC, bin: `det-responder`)
- **Função:** backend determinístico de benchmark (não é produção). Assina `LLM.InferenceRequest` reais via DDS, identifica a etapa pelo marcador explícito `PROMPT_VERSION:` na mensagem `system` (`fixture.rs:STAGE_TABLE`), emite fixtures determinísticas `[fixture stage=... h=... n=...]` em 2 chunks `LLM.InferenceResult` e publica `LLM.InferenceError` (400/429/500) para entradas inválidas ou sobrecarga, registrando log JSONL por requisição.
- **Módulos:** `main.rs`, `endpoint.rs`, `fixture.rs`.

#### `spike-interop` (`crates/spike-interop`, 1.407 LOC, 10 binários + 1 benchmark)
- **Função:** suíte de diagnóstico e prova de interoperabilidade wire-level (XTypes/XCDR) Rust ↔ Python ↔ C++ via CycloneDDS (Fase 0b).
- **Binários:** `pub-task`, `sub-task`, `pub-stream`, `sub-stream`, `llm-client`, `rtt-bench`, `workflow-interop`, `diag-knobs`, `dump-ops`, `repro-layout`.

---

## 4. Catálogo Consolidado de Binários

| Binário | Crate | Feature exigida | Papel |
|---|---|---|---|
| `orchestrator` | `orchestrator` | `dds` (+ `security` opcional) | Control Plane HTTP + monitor/reaper + NFCM |
| `agent` | `agent` | `dds` (+ `security` opcional) | Worker de execução (`--engine cloud\|dds-gateway\|mock`, e `dds\|http` com `--allow-local-inference`) |
| `llm-gateway` | `llm-gateway` | `dds` (+ `security` opcional) | Cloud Inference Plane Gateway DDS → OpenRouter |
| `submit-one` | `client` | `dds` | Submissão one-shot de task com `ttfc_ms` e `--stream` |
| `e2e-bench` | `client` | `dds` | Microbenchmark E2E sequencial/concorrente |
| `wf-run` | `client` | `dds` | Driver de workload legado (`seq_chain_v1`, `fork_join_v1`, `fork_join_serial_v1`) |
| `wf-run` | `workflow-engine` | `dds` | Runtime adaptativo Fase 900 (Laya → DAG → Tasks) |
| `wf-observe` | `workflow-engine` | `dds` | Observador passivo / shadow de `Routing.Decision` |
| `dag_validate` | `workflow-engine` | — | Validador CLI de planos DAG |
| `luna-run` | `frontier-runtime` | `dds` | Runtime ativo Frontier DAG + OpenRouter (`LunaPlannerAdapter`) |
| `luna-probe` | `luna-planner` | `research-openai` | Sonda CLI de pesquisa contra OpenAI Responses |
| `decision-router` | `decision-router` | `dds` (+ `security` opcional) | Roteador Q12 v2 100% Rust via OpenAI Responses |
| `lockfile_pin` | `openrouter` | — | Verificador/gerador de pin de lock experimental |
| `context-store` | `context-store` | `dds` | Serviço de persistência `Context.Snapshot`/`Update` |
| `policy-engine` | `policy-engine` | `dds` | Serviço de distribuição `Security.PolicySnapshot`/`Update` |
| `mcp-gateway` | `mcp-gateway` | `dds` (+ `security` opcional) | Gateway de ferramentas `ToolCall.Request` + cliente MCP stdio |
| `mock-mcp-server` | `mcp-gateway` | — | Servidor MCP mock para testes stdio |
| `observability-collector` | `observability` | `dds` | Coletor JSONL de métricas QoS, violações e traces |
| `studio` | `orchestrator-studio` | `dds` (opcional) | GUI desktop nativa (`egui`) multi-host |
| `studio-noded` | `studio-node` | `dds` (opcional) | Daemon administrativo local + heartbeat `Studio.NodePresence` |
| `control-panel` | `control-panel` | `dds` (opcional) | Painel de controle local, supervisor, inventário e API HTTP |
| `dds-bench` | `benchmarks` | `dds` | Gerador de carga `E1`–`E5` / `OP1`–`OP4` |
| `det-responder` | `det-responder` | (puxa `dds`) | Backend determinístico DDS para benchmarks |
| `security_echo` | `dds-dataspace` | `dds,security` | Binário auxiliar de smoke multi-processo DDS Security |
| `pub-task`, `sub-task`, `pub-stream`, `sub-stream`, `llm-client`, `rtt-bench`, `workflow-interop`, `diag-knobs`, `dump-ops`, `repro-layout` | `spike-interop` | `dds` | 10 ferramentas de diagnóstico e interop XTypes/DDS |

---

## 5. Subsistemas Complementares Implementados Fora de `crates/`

### 5.1. `workers/laya-worker/` (Worker Python de Roteamento Adaptativo — Fase 900 / T904)
- **Núcleo (`src/laya_worker/`):** `cli.py`, `adapter.py` (`RealLayaAdapter` offline com verificação SHA-256 pré-load de `model.safetensors` e erros tipados `CheckpointMissingError`, `CheckpointIncompleteError`, `CheckpointHashMismatchError`, além de `FakeLayaAdapter`), `decide.py`, `space.py` (assina `Workflow.Intent` e publica **exclusivamente** `Routing.Decision`), `questions.py`, `contract_schema.py`, `digest.py`, `rules_baseline.py`.
- **Bindings gerados (`dds_llm_workflow_v1/`):** gerados via `idlc -l py` a partir de `crates/dds-contract/idl/WorkflowPlanning.idl` com hash pinado e script `regen_bindings.sh`.
- **Harnesses (`harness/`):** `run_shadow.py`, `run_shadow_t904.py`, `run_calibrated_shadow.py`, `smoke_shadow_v2.py`, `run_interop.py`, `run_e2e.py`, `run_e2e_scenarios.py`, `flaky_proxy.py`, `py_workflow_pub.py`, `py_workflow_sub.py`, `cyclonedds_loopback.xml`.
- **Ferramentas de ML/Dados (`tools/`):** `assemble_checkpoint.py` (montagem zero-cópia), `calibrate_laya.py`, `evaluate.py`, `evaluate_real.py`, `gen_dataset.py`, `merge_datasets.py`, `sprout_to_laya.py`, `llm_planner.py`, `pilot_m6.py`, `campaign_m6.py`, além de scripts Colab (`colab_calib/`, `colab_gen/`).
- **Testes (`tests/`):** `test_adapter.py`, `test_decide.py`, `test_digest.py`, `test_questions_v2.py`.

### 5.2. `baselines/py/` (Harness Experimental Comparativo MAF · LangGraph · Direct · DDS)
- **Sistemas (`baselines/systems/`):** `maf/` (`seq.py`, `forkjoin.py`), `langgraph/` (`seq.py`, `forkjoin.py`), `direct/` (`control.py`), `dds_rust.py`, `dds_active.py`, `assembly.py`.
- **Provedores (`baselines/providers/`):** `llama.py`, `openrouter.py`, `deterministic.py`.
- **Cenários & Infra (`baselines/`):** `driver.py`, `cli.py`, `analysis.py`, `canonical.py`, `contracts.py`, `faults.py`, `hashing.py`, `ledger.py`, `ports.py`, `request_capture.py`, `scenarios/` (`concurrency.py`, `recovery.py`, `retry.py`, `stream.py`), `backends/` (`deterministic_server.py`, `capture_proxy.py`, `capture_report.py`, `serve.py`), `mcp/` (`client.py`, `server.py`), `tools/` (`make_sandbox.py`, `make_tools_file.py`), `prompts/` (fixtures + prompts reais) e `workloads/` (YAML).
- **Testes (`baselines/py/tests/`):** **22 arquivos de teste** cobrindo paridade canônica, paridade de sistemas/requisições, ledger OpenRouter, MCP, falhas, recovery/retry, streaming, concorrência e `dds_active`/`dds_rust`.

### 5.3. `benchmarks/protocolbench/` e `dataset_builds/`
- **`benchmarks/protocolbench/`:** `dry_run.py`, `fetch_artifacts.py`, `provenance.json`, `workload/manifest.json` e validador `validators/upstream/performance_metrics.py`.
- **`dataset_builds/unified_candidate_v1/scripts/`:** pipeline completo de dataset unificado (`discover_datasets.py`, `download_datasets.py`, `normalize_datasets.py`, `deduplicate.py`, `balance_dataset.py`, `generate_synthetic.py`, `validate_labels.py`, `validate_dataset.py`, `export_laya.py`, `export_qwen.py`, `build_dataset.py`).

### 5.4. Configuração, Empacotamento, Deploy, CI e Governança
- **`config/`:**
  - `config/models.openrouter.toml` — catálogo versionado de tiers/modelos e chave de opt-in `live_requests_enabled`.
  - `config/dds/security/` — fixtures locais (identity/permissions CAs, `governance.xml/.p7s`, `permissions_*.xml/.p7s`, `cyclonedds-test.xml`, `generate-certs.sh`) e scripts de ciclo de vida em `deploy/` (`pki.sh`, `rotate.sh`, `check-expiry.sh`).
- **`tools/`:** scripts de gate por crate (evitando unificação indevida de features de `--workspace`): `ws_clippy.sh`, `ws_clippy.ps1`, `ws_test.sh`, `ws_test.ps1`.
- **`ansible/`:** playbooks e validadores de deploy do `studio-node` (`deploy-studio-node.yml`, `canary-studio-node.yml`, `validate-studio-node.yml`, `verify-checks.yml`, `f3-teardown.yml`, `studio-noded.service.j2`, `check_state.py`, `correlation.py`, `validate_db.py` + testes em `ansible/tests/`).
- **`packaging/`:** `.desktop` do Studio (`dds-orchestrator-studio.desktop`), unit systemd `studio-noded.service` e `studio-noded.env.example`.
- **`scripts/`:** `build-studio-deb.sh`, `deploy-studio-node.sh`, `multiprocess_load_harness.sh`, `start-stack-rtx3080-61.sh`, `studio-ssh-descartavel.sh`, `ROTEIRO-GUI-SSH.md`, `ci/check-security-workflows.sh`.
- **`ci/tese-runner/`:** `Dockerfile`, `entrypoint.sh`, `cyclonedds.xml`, `aceite.sh`, `networkpolicy.yaml`, `runner-config.yaml`, `runner-deployment.yaml` e `REGISTRO-VALIDACAO.md`.
- **`abi-snapshots/`:** snapshot ABI `x86_64-unknown-linux-musl.rs` e documentação de estabilidade ABI.
- **Raiz de `src/rust/`:** `Dockerfile.build`, `deny.toml` (cargo-deny / supply chain), `rust-toolchain.toml`, `SECURITY.md`, `README.md`, `README_CLOUD_ONLY.md`, `CONTEXTO.md`, `AGENTS.md`.

---

## 6. Evolução SDD (`specs/`) e Documentação (`docs/`)

### 6.1. Fases e Frentes Registradas em `specs/`

| Faixa | Fases / Pastas | Escopo |
|---|---|---|
| **000–400** | `000-dds-contract`, `010-interop-spike`, `100-agent`, `200-dds-dataspace`, `300-control-plane`, `400-baselines` | Migração core DDS-first (contratos, interop Rust↔Python↔C++, agente, dataspace, control plane, baselines NFCM) — todas com `REPORT.md` |
| **500–700** | `500-dds-first-hardening`, `600-v1-stability`, `700-production-security-supply-chain` | Endurecimento DDS-first, contratos `unsafe`/FFI, DDS Security, fail-closed, supply chain — todas com `REPORT.md` |
| **800–880** | `800-orchestrator-studio`, `820-review-fixes`, `830-studio-residual-fixes`, `840-multihost`, `850-contract-interop`, `860-backends`, `870-deploy-distribuido`, `880-campanha` | Studio desktop (`egui`), nó administrativo, SSH embarcado, multi-host, deploy distribuído e campanha |
| **900–912** | `900-laya-adaptive-routing`, `902-laya-data-centric-training`, `903-laya-streaming-generalization`, `904-laya-runtime-integration`, `904-laya-unified-multiteacher`, `905-laya-ood-recalibration`, `905-otimizacao`, `906-laya-human-grounded-capabilities`, `907-baseline-full-framework`, `907-laya-unified-confirmatory`, `908-laya-unified-closure`, `909-laya-local-90`, `910-control-panel`, `911-unsloth-decision`, `912-dose-capabilities` | Roteamento adaptativo Laya, otimizações O-1/O-2/O-4b/O-6, treino/calibração T900→T904 Unified, baseline full-framework e migração do `control-panel` |
| **Frentes transversais** | `experimental-readiness`, `frontier-dag-luna`, `frontier-rust-decision-router` | Prontidão experimental, caminho cloud-only Frontier DAG/Luna e Decision Router 100% Rust |

### 6.2. Documentação Oficial (`docs/`)

- `docs/README.md` — hub PT-BR da documentação.
- `docs/crates/*.md` — 20 páginas individuais de documentação por crate (os 6 crates mais recentes — `control-panel`, `decision-router`, `frontier-openai`, `frontier-runtime`, `luna-planner`, `openrouter` — ainda não possuem página dedicada em `docs/crates/`, estando documentados em seus `lib.rs`, `README_CLOUD_ONLY.md` e em `specs/`).
- `docs/studio-manual.md` e `docs/studio-ui/` (`spec.md`, `design.md`, `a11y.md`, `ux-research.md`, `evidence.md`, `integration-gaps.md`, `tasks.md`).
- `docs/history/` — histórico da migração (`MIGRATION_PLAN.md`, `MIGRATION_GAP_ANALYSIS.md`, `PLANO_EXECUCAO.md`, `OPTIMIZATION_AUDIT.md`, `OPTIMIZATION_PLAN.md`, `OPTIMIZATION_REPORT.md`, `ACTION_PLAN_DDS_IMPLEMENTATION.md`, `debug-journal-2026-08.md`).

---

## 7. Limites Conhecidos e Honestidade Técnica

1. **Semântica at-least-once:** não há garantia de `exactly-once` nem fencing token fim-a-fim; `retry_count` não substitui fencing token. A numeração `attempt::seq_base` evita mistura de chunks entre retentativas, mas consumidores continuam idempotentes por design.
2. **MCP Gateway — ferramentas externas:** somente `filesystem` (com sandbox real) e o modo cliente MCP via stdio (`--mcp-server`) executam operações reais; `github`, `web`, `database` e `ci-cd` retornam explicitamente `ToolError::NotConfigured`.
3. **DDS Security:** opt-in (`--features dds,security`) e local-only por padrão; ambiente multi-host exige PKI dedicada, segmentação de rede e rotação de certificados (`SECURITY.md`).
4. **Caminho Cloud-Only (OpenRouter / Frontier DAG):** implementado, porém com **promoção bloqueada** (`specs/frontier-dag-luna/PROMOTION_STATE.json`) e `live_requests_enabled = false` no catálogo padrão. Orçamentos do planner (`--budget-micro-usd`) e do agente (`--cloud-budget-microusd`) são independentes por processo.
5. **Pendências abertas registradas no código:**
   - **O-4b aberto:** o republisher `AGENT_ENSURE_TERMINAL=1` fica `OFF` por padrão por não ter provado ganho; a perda investigada está adiante (`specs/905-otimizacao/o4b/`).
   - **Journal lock no Windows:** o lock de instância em `workflow-engine` usa verificação `/proc/{pid}`, portanto no Windows uma segunda instância pode reciclar o lock de um processo vivo.
   - **Build em SMB/CIFS:** exige `CYCLONEDDS_STATIC=1` e `CARGO_TARGET_DIR` fora de montagens SMB/CIFS para evitar falhas de symlink do CMake.
   - **MSRV de testes do Studio:** produção compila com Rust `1.89`, enquanto `cargo test -p orchestrator-studio` depende de `egui_kittest` (toolchain ≥ `1.95`).
