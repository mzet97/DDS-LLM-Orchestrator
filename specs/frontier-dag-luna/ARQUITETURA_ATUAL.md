# Arquitetura atual do DDS-LLM-Orchestrator — caminho cloud-only

**Data:** 2026-12-13 · **Branch:** `candidate/cloud-only-2026-12` · **Adequação Cloud-Native DDS-First (Fases 0–5)**

Este documento descreve a arquitetura **vigente** (**Cloud-Native Distributed Agentic Architecture**): coordenação *data-centric* via Eclipse CycloneDDS, runtime principal em Rust, planejamento via **GPT Luna** (*Intelligence Plane*), inferência em nuvem via **`llm-gateway`** (*Cloud Inference Plane* sobre overlay `CloudInferenceV2`), ferramentas externas via **`mcp-gateway`** (cliente MCP JSON-RPC 2.0 sobre `ToolCall.Request`) e governança **`deny-by-default`** (`policy-engine` v4).

Componentes **descontinuados (`DEPRECATED`)**: Laya, `llama.cpp`, ponte C++ DDS, modelos GGUF e inferência local própria. O `det-responder` permanece estritamente como **instrumento experimental determinístico offline**.

---

## 1. Camadas, crates (26 no workspace) e matriz de maturidade

| Plano | Crates | Papel | Maturidade |
|---|---|---|---|
| **Data Plane** | `dds-contract`, `dds-dataspace`, `orch-common` | 19 tópicos canônicos + overlays `WorkflowPlanning` v1/v2/v3 + **`CloudInferenceV2`** (`LLM.CloudRequest/Result/Error`, `LLM.ProviderStatus`); `DataSpaceApi` (`DataSpace` CycloneDDS + `InMemoryDataSpace`) | `VALIDATED` |
| **Intelligence Plane** | `luna-planner`, `decision-router`, `frontier-openai` | **GPT Luna**: parser de tags, `workflow-request` v1/v2, `tool_catalog` (`--tools-file`), compilador v2 (resolve `tier → model_id` pelo catálogo Rust), diagnósticos estruturados de rejeição | `IMPLEMENTED` / `EXPERIMENTAL` |
| **Control Plane** | `orchestrator`, `workflow-engine`, `frontier-runtime` | Supervisão/reaper DDS-first, validação determinística de DAGs, journal SQLite, `luna-run` (fail-closed com `--calibration-pin` e `--tools-file`) | `VALIDATED` |
| **Execution Plane** | `agent` | Claim distribuído, `--engine dds-gateway` (DDS-first via `llm-gateway` com streaming + `TurnModel`), `--engine cloud` (ablation/direto), `tool_loop.rs` sobre `ToolCall.Request` | `IMPLEMENTED` / `VALIDATED` |
| **Cloud Inference Plane** | `llm-gateway`, `openrouter` | Binário/serviço `llm-gateway` (DDS ↔ OpenRouter) com `DistributedPolicy` fail-closed, rate-limit, circuit breaker, cache determinístico seguro e `Ledger` SQLite | `IMPLEMENTED` / `VALIDATED` |
| **Tools / MCP** | `mcp-gateway` | Cliente MCP real (JSON-RPC 2.0 stdio), descoberta dinâmica via `tools/list`, claim permanente por `call_id`, governança fail-closed | `VALIDATED` |
| **Governance Plane** | `policy-engine` | `DistributedPolicy` compartilhada fail-closed, `PolicyDocument` **`deny-by-default`**, `policies.json` v4 (*cloud-only*, sem provedores locais, `CONFIDENTIAL` bloqueado em nuvem pública) | `VALIDATED` |
| **Observability & Memory** | `observability`, `context-store` | `TraceCollector` com correlação completa (`trace_id`/`task_id`/`request_id`/`agent_id`/`component_id`), eventos `PLANNER_*`/`LLM_GATEWAY_*`, `CostTracker` (reportado/estimado/desconhecido), journal JSONL | `IMPLEMENTED` |
| **Interaction & Management** | `client`, `control-panel`, `orchestrator-studio`, `studio-core`, `studio-node`, `studio-ssh` | CLIs (`submit_one`, `wf_run`, `e2e_bench`), painel local cloud-native (`policy_engine`, `llm_gateway`, `mcp_gateway`, `observability`, sem `llama_server`) e Studio desktop | `IMPLEMENTED` / `PARTIAL` |
| **Experimentação & Legado** | `det-responder`, `benchmarks`, `spike-interop`, `qos-nfcm` | Backend determinístico offline, `dds-bench`, interop XCDR; `qos-nfcm` mantido exclusivamente como `LEGACY` (reprodução histórica) | `VALIDATED` / `LEGACY` |

---

## 2. Contratos DDS

### 2.1 DataSpace — 19 tópicos

| tópico | tipo | quem usa no caminho ativo |
|---|---|---|
| `Tasks` | `Task` | engine publica; agente clama e atualiza status |
| `AgentRegistry` | `AgentState` | agente publica heartbeat (5 s; lease 10 s) |
| `TaskOutput` | `TaskOutput` | agente publica chunks; engine lê e monta artefatos |
| `SystemMetrics`, `ServerStatus` | métricas/status | sem writer no caminho cloud (limitação conhecida) |
| `LLM.InferenceRequest`, `LLM.InferenceResult`, `LLM.InferenceError` | inferência | sem writer no caminho cloud: o agente chama o provedor direto |
| `Context.Snapshot`, `Context.Update` | contexto | `context-store` |
| `ToolCall.Request` | ferramenta | `mcp-gateway` (não há `ToolCall.Response`: atualiza a mesma instância) |
| `Execution.Trace` | trace | `observability` |
| `Security.PolicySnapshot`, `Security.PolicyUpdate` | política | `policy-engine` |
| `QoS.RoutingProfile`, `QoS.Metric`, `QoS.Violation`, `QoS.Discovery` | QoS | coletores e roteamento |
| `Studio.NodePresence` | presença | `studio-node` (19º tópico, T-890) |

### 2.2 Workflow v1 (fase 900) — 5 tópicos

`Workflow.Intent`, `Routing.Decision`, `Agent.Capabilities`, `Workflow.Plan`, `Workflow.State`.
Os dois primeiros são `KeepLast(1)` **sem** `DurabilityService` — é a razão de a semente precisar ser republicada (ver §4.1).

### 2.3 Workflow v2 — 4 tópicos

`Workflow.Request`, `Workflow.PlanMeta`, `Workflow.Approval`, `Workflow.Result`.
No engine **não há tipo `WorkflowResult`**: o resultado é `Workflow.State` + artefatos do journal; `Workflow.Result` existe no contrato v2.

### 2.4 Workflow v3 — 2 tópicos (overlay aditivo, W4)

`Workflow.TierDirective` (tier do usuário por request, imutável para o modelo) e `Workflow.NodeTiers` (tier/modelo por nó do plano congelado).

### 2.5 Perfis de QoS

Cinco perfis nomeados em `dds-contract/src/qos.rs`: `QoS_LowCost`, `QoS_Balanced`, `QoS_Critical`, `QoS_Failover`, `QoS_StreamLike`; cada entidade DDS usa o perfil do seu tópico (`qos::profiles::*`). Hot-swap só de `transport priority` e `ownership strength`.

### 2.6 Semântica de execução

- **At-least-once.** Claim `PENDING(0) → ASSIGNED(1) → RUNNING(2) → DONE(3)/FAILED(4)`.
- **Exclusive Ownership ≠ mutex**; `retry_count` não é fencing fim a fim; dedup `(task_id, seq_num)` não torna efeitos externos idempotentes.
- Estado do workflow: `2` = aguardando plano, `3` = executando, `4` = concluído, `5` = falhou, `6` = cancelado, `7` = in-doubt.

---

## 3. Caminho ativo: responsabilidades

| componente | responsabilidade | não faz |
|---|---|---|
| `baselines/py/baselines/driver.py` | orquestra os três braços do piloto/ensaio, mede tempo e correlaciona telemetria | não decide QoS nem plano |
| `baselines/py/baselines/systems/dds_active.py` | braço DDS: lança `luna-run` por run (journal limpo), lê o journal sqlite, anexa tokens/custo da telemetria do agente | não roda inferência |
| `frontier-runtime` (`luna-run`) | monta o adaptador do planejador, assina os espaços, publica a semente, roda o laço do engine | não materializa tasks sozinho |
| `workflow-engine` | admissão (intent + decisão), plano, journal, scheduler, watch de tasks, timeouts, aprovação | não chama o provedor |
| `agent` | clama tasks, chama o OpenRouter, publica chunks e o terminal, telemetria por inferência | não planeja |
| `openrouter` | catálogo de modelos por tier, budget com reserva atômica, SSE, erros tipados | não escolhe tier |
| `luna-planner` | tags `#qos`, request v1/v2, proposta v2, compilador v2, projeções PlanMeta/NodeTiers | não executa nós |

---

## 4. Diagramas de sequência

### 4.1 Admissão do workflow (com a correção da semente)

```mermaid
sequenceDiagram
    autonumber
    participant CLI as luna-run
    participant RT as run_frontier
    participant V1 as Workflow v1<br/>(Intent, Decision)
    participant V2 as Workflow v2<br/>(Request, PlanMeta, Approval)
    participant V3 as Workflow v3<br/>(TierDirective)
    participant ENG as EngineRuntime
    participant J as Journal (sqlite)

    CLI->>RT: run_frontier(cfg, Some(seed))
    RT->>V1: subscribe_intents / subscribe_decisions
    RT->>V2: subscribe_requests / subscribe_approvals
    RT->>V3: subscribe_tier_directives
    Note over RT: a semente é republicada DENTRO do laço,<br/>no máx. 1 publicação / 200 ms, até a admissão ou 30 s
    loop cada iteração do laço
        RT->>V2: write_request(seed.wire_request)
        RT->>V3: write_tier_directive(tier do usuário)
        RT->>V1: write_intent
        ENG-->>RT: on_intent (duplicata ignorada)
        alt intenção já registrada no runtime
            RT->>V1: write_decision
            ENG-->>RT: on_decision → admit_workflow
            ENG->>J: reserve(planner) + record_planner_call
        end
        RT->>RT: planner_call(wf,1).is_some() → encerra a republicação
    end
```

Por que dentro do laço: `on_intent` só é chamado ali. Fora dele o runtime nunca registra a intenção, `pending_intent_for` não casa a decisão e nada é admitido (foi o defeito que produziu 6/6 falhas). `on_decision` sai cedo em `AdmitOutcome::Replay` e os caches v1 aceitam replay idêntico reemitindo a amostra — republicar é idempotente. Teste: `frontier-runtime/tests/seed_republish.rs` (com controle negativo verificado).

### 4.2 Execução de um nó: claim → inferência → stream → artefato

```mermaid
sequenceDiagram
    autonumber
    participant ENG as EngineRuntime
    participant T as Tasks
    participant AG as Agente (--engine cloud)
    participant OR as OpenRouter
    participant OUT as TaskOutput
    participant J as Journal

    ENG->>T: publish_task (PENDING) + outbox publish_task
    AG->>T: stream_tasks → fila bounded (4×slots, mín. 16)
    AG->>AG: revalida no cache (cancelada / vencida / já clamada)
    AG->>T: write ASSIGNED (assigned_agent = eu)
    AG->>T: readback após CONFIRM_DELAY (confirma o dono)
    AG->>T: write RUNNING
    AG->>OR: chat/stream (modelo do catálogo, budget reservado antes de abrir conexão)
    OR-->>AG: SSE: chunks + chunk final retido (usage, generation id, custo)
    loop cada chunk
        AG->>OUT: write TaskOutput (task_id, seq_num, is_final, finish_reason)
    end
    AG->>T: write DONE (ou FAILED com causa observável)
    ENG->>OUT: tick_watch_tasks lê os outputs
    ENG->>ENG: assemble_task_output (todos os chunks, dedup, ordem, contiguidade)
    ENG->>J: save_artifact (conteúdo + sha256)
    ENG->>J: on_done → publish_state (3 executando / 4 concluído / 5 falhou)
```

Falha tipada em vez de truncar: se o stream ficar incompleto (buraco de `seq_num`) ou o artefato não fechar após 20 ticks, o nó falha com causa e o workflow recebe estado 5.

### 4.3 Workflow A→B→C completo

```mermaid
sequenceDiagram
    autonumber
    participant RT as run_frontier
    participant ENG as EngineRuntime
    participant AG as Agente
    participant J as Journal
    participant PM as PlanMeta / NodeTiers

    RT->>ENG: on_intent + on_decision (admissão)
    ENG->>J: plano compilado + reserva do planner
    ENG->>PM: publish_plan_meta + publish_node_tiers (W4)
    ENG->>AG: Tasks do nó A (PENDING)
    AG-->>ENG: TaskOutput A → artefato "analysis"
    ENG->>AG: Tasks do nó B (input_refs → artefato de A)
    AG-->>ENG: TaskOutput B → artefato "review"
    ENG->>AG: Tasks do nó C (input_refs → artefato de B)
    AG-->>ENG: TaskOutput C → artefato "final"
    ENG->>J: todos os nós done → estado 4 (concluído)
    RT-->>RT: workflows_summary → terminal sem falha → encerra
```

### 4.4 Braço DDS no piloto (driver + dois processos)

```mermaid
sequenceDiagram
    autonumber
    participant D as driver (Python)
    participant LG as LangGraph
    participant MAF as MAF
    participant LR as luna-run (processo)
    participant AG as agent (processo externo)
    participant TEL as telemetria JSONL

    D->>LG: run(caso-04, seq) → tempos + tokens + custo
    D->>MAF: run(caso-04, seq)
    D->>LR: subprocess (--journal-dir limpo, --max-tokens agregado = N×nós+64)
    LR-->>D: rc + journal sqlite por workflow
    AG-->>TEL: uma linha por inferência (allowlist, sem chave/prompt/conteúdo)
    D->>D: read_journal(artefatos, tentativas, plano) + attach_telemetry(por request_id)
    D-->>D: linha JSONL do run + manifesto
```

O journal **não** carrega tokens nem custo: por isso o total por workflow sai da telemetria do agente correlacionada por `request_id`.

### 4.5 Recuperação, timeout e in-doubt

```mermaid
sequenceDiagram
    autonumber
    participant MON as tick_timeouts / monitor
    participant ENG as EngineRuntime
    participant T as Tasks
    participant AG as Agentes

    MON->>ENG: task estagnada em ASSIGNED/RUNNING
    MON->>T: requeue → PENDING (+ retry_count)
    Note over MON,T: o reaper relê a malha e não reatribui terminal nem task de dono vivo
    MON->>ENG: deadline do workflow estourado
    ENG->>ENG: publish_state(7) — WS_IN_DOUBT na primeira ocorrência
    AG->>T: (O-4b) republisher do terminal — default OFF, é no-op no caminho medido
```

### 4.6 Plano `plan_only` e aprovação

```mermaid
sequenceDiagram
    autonumber
    participant RT as run_frontier
    participant ENG as EngineRuntime
    participant V2 as Workflow.Approval
    participant T as Tasks

    ENG->>ENG: plano compilado com status plan_only
    ENG-->>T: ZERO tasks materializadas
    RT->>V2: subscribe_approvals
    V2-->>RT: WorkflowApproval (decision = 0)
    RT->>ENG: approve_workflow(wf)
    ENG->>T: tasks liberadas e publicadas
```

---

## 5. Detalhe dos componentes

### 5.1 `frontier-runtime` (`luna-run`)

- `run_frontier` (lib.rs): monta o adaptador (`MockV1` legado, `MockV2` offline, `Luna` pago com dupla chave), assina `intents/decisions/tasks/approvals`, drena `TaskOutput` numa task dedicada (sem isso o watch vê zero outputs), publica a semente (§4.1) e roda o laço: `select!` nos streams + `tick` de 250 ms, depois `tick_scheduler`, `tick_watch_tasks`, `tick_timeouts`, e encerra quando `expect` workflows estão terminais sem falha.
- Flags relevantes: `--planner luna|mock|mock-v1`, `--calibration-pin`, `--catalog-revision`, `--tier`, `--max-tokens` (**agregado**), `--max-retries`, `--max-prompt-bytes`, `--max-parallelism`, `--allow-paid-api`, `--budget-micro-usd`, `--journal-dir`, `--timeout-s`, `--expect`.
- `--max-tokens` é aplicado à política do intent **e** à do adaptador: sem isso o validador do DAG rejeita ("orçamento agregado excedido").

### 5.2 `workflow-engine`

- `on_intent` (duplicata ignorada; `command == 1` cancela), `on_decision` (exige intent pendente; `AdmitOutcome::{Admitted, Replay, Conflict}`; decisão em shadow não materializa nada).
- Journal sqlite com **outbox** (`publish_task`, `publish_state`), reserva transacional do planner, `planner_calls`, artefatos imutáveis por (workflow, nó, saída), lock de instância por `File::try_lock`.
- `tick_scheduler` publica as tasks dos nós prontos; `tick_watch_tasks` monta o artefato com `assemble_task_output` (concatena **todos** os chunks, dedup/ordem/contiguidade, falha tipada) e salva com sha256; `tick_timeouts` marca in-doubt.
- Recuperação: `recover_from_journal` reidrata workflows sem chamar o planejador de novo.

### 5.3 `agent`

- Claim loop: ingestão do stream de `Tasks` numa fila bounded (`4×slots`, mínimo 16), revalidação contra o cache antes do claim, `write ASSIGNED → CONFIRM_DELAY → readback`, guard RAII, `RUNNING`, chunks em `TaskOutput`, `DONE`/`FAILED` com causa.
- Heartbeat de `AgentState` a cada 5 s (lease 10 s); sweeper local de tasks terminais a cada 15 s.
- Engines: `cloud` (padrão), `dds`/`http` só com `--allow-local-inference`.
- `--telemetry-jsonl`: uma linha por inferência com allowlist (`request_id`, `generation_id`, `model_resolved`, tokens, custo, TTFT, ITL, chunks, falha) — sem chave, sem prompt, sem conteúdo.
- `--max-retries` (paridade com o driver).

### 5.4 `openrouter`

- Catálogo versionado (`config/models.openrouter.toml`): `low` = `deepseek/deepseek-v4.1-flash-1017`, `medium` = `z-ai/glm-5.3`, `advanced` = `moonshotai/kimi-k3.1-pro`, `ultra` = alias móvel com `resolved_model` fixado, `planner` = `openai/gpt-6-luna`.
- O modelo de cada nó **nunca** vem do texto do LLM: o tier é proposto e o Rust resolve pelo catálogo; tier do usuário é imutável e não há fallback entre tiers.
- Budget com reserva atômica antes de abrir conexão; custo ausente é desconhecido e cobra a reserva (nunca zero).
- Stream SSE: o chunk final fica **retido** e sai no `[DONE]` com o `usage` acumulado (tokens e custo por chamada); tolera fim abrupto.
- Dupla chave de opt-in: `--allow-paid-api` (com teto > 0) **e** `openrouter.live_requests_enabled` no catálogo.

### 5.5 `luna-planner`

- Parser de tags (`#qos` obrigatório; sem tag bloqueia), `WorkflowRequest` v1/v2, `AdminPolicy`, proposta `plan-proposal.v2` com tier por nó, compilador v2 e adaptador v2.
- **Teto por nó:** `(agregado − tokens do planner) / nós`. Com `512 × 3 + 64 = 1600` e 20 tokens do planner, o teto por nó é **526** — é a origem da assimetria com os braços Python (512 por chamada) registrada no G19.
- Projeções W4: `to_plan_meta` e `to_node_tiers`.

### 5.6 `dds-dataspace`

- `DataSpaceApi` com backend DDS real e `InMemoryDataSpace` (ablação EXP1a); espaços de workflow v1/v2/v3 com backend in-memory e DDS.
- Caches por tópico: `MAX_CHUNKS_PER_KEY = 8192` (era 256 — elevado em 2026-12-09 porque respostas reais têm 121–474 chunks e o cap antigo abria buraco de `seq_num`), `MAX_TASKS_IN_CACHE = 2048`, presenças do Studio = 256.
- Admissão fail-closed: `Stale`, `Conflict`, `CapacityFull`, `CacheBudgetExceeded` — nunca truncar nem descartar em silêncio.

---

## 6. Testes

### 6.1 Gate do workspace (Linux, VM .63, 2026-12-09) — VERDE

46 seções, **1505 testes**, 0 `FAILED`, `WS_TEST_FAIL=0`, `WS_TEST_ENV_BLOCKED=0`. Log: `evidence/WS_TEST_LINUX_2026-12-09.log`.

| crate | default | dds | research-openai |
|---|---|---|---|
| agent | 36 | 32 | — |
| benchmarks | 20 | 23 | — |
| client | 3 | 7 | — |
| context-store | 17 | 18 | — |
| control-panel | 33 | 33 | — |
| dds-contract | 24 | 52 | — |
| dds-dataspace | 14 | 22 | — |
| decision-router | 38 | 37 | — |
| det-responder | 7 | — | — |
| frontier-openai | 21 | — | — |
| frontier-runtime | 0 (lib gated) | 26 | — |
| llm-gateway | 22 | 22 | — |
| luna-planner | 112 | 102 | 113 |
| mcp-gateway | 27 | 31 | — |
| observability | 19 | 19 | — |
| openrouter | 37 | — | — |
| orch-common | 10 | — | — |
| orchestrator | 30 | 49 | — |
| orchestrator-studio | 32 | 40 | — |
| policy-engine | 40 | 41 | — |
| qos-nfcm | 45 | — | — |
| spike-interop | 0 | 0 | — |
| studio-core | 11 | — | — |
| studio-node | 53 | 55 | — |
| studio-ssh | 16 | — | — |
| workflow-engine | 70 | 46 | — |

Por que por crate: `cargo test --workspace` unifica features entre pacotes e quebra os testes escritos para o mock — daí `tools/ws_test.sh` (`ws_test.ps1` no Windows) e o espelho `tools/ws_clippy.sh`.

### 6.2 Gates de promoção (G01–G24)

**22 PASS**, **0 FAIL**, **2 BLOCKED**.

- BLOCKED **G19** — paridade entre frameworks: a comparação cloud existe (piloto 4, três braços 8/8), mas com teto de tokens assimétrico (526 × 512), montagem de prompt estruturalmente diferente e n = 8 com planner `mock`; não é campanha confirmatória.
- BLOCKED **G20** — emenda experimental: o autor liberou a coleta cloud, mas faltam a aprovação formal do orientador e as margens TOST.
- PASS **G23** — CI: `rust.yml` verde no GitHub Actions em `f06de83` e `1f67ffd`. O `security.yml` falha em todos os runs (decisão pendente).
- PASS **G24** — gate de testes do workspace no Linux (acima). No Windows restam 3 bloqueios de ambiente (`aws-lc-sys`/NASM em `orchestrator-studio` default/dds e `studio-ssh`).

### 6.3 Integração DDS (domínio ≤ 232, `--test-threads=1`)

- `agent`: `agent_e2e` (claim → RUNNING → DONE + 30 outputs + heartbeat, domínio 90), `engine_overhead`, `writer_reuse`, `cloud_e2e` (task → CloudEngine → SSE local mockado → `TaskOutput` → DONE, domínio 91, com generation id e custo).
- `dds-dataspace`: round trip entre dois participants do `WorkflowSpaceV2` (domínio 94).
- Testes de processo real do O-4b (orquestrador e agente em processos separados).

### 6.4 Paridade e pilotos (evidências)

| evidência | o que mostra |
|---|---|
| `PARITY_OFFLINE.json` | LangGraph × MAF byte-idênticos nas três etapas, mesmo modelo |
| `PARITY_DDS_ARM.json` | braço DDS contra o mesmo mock: workflow admitido, plano persistido, 3 tentativas `done`, 3 artefatos |
| `PARITY_CROSS_ARM.json` | `same_model_per_stage=true`, `dds_artifacts_match_mock_reply=true`, `dds_versus_python_byte_identical=false` (diferença estrutural de prompt) |
| `THREE_ARM_DRY_RUN_*` | ensaio offline dos três braços com tokens e custo por chamada |
| `CLOUD_PILOT_SUMMARY.md` (piloto 1) | LangGraph 7/8, MAF 6/8, **DDS 0/8** — quatro defeitos reais do caminho ativo |
| `DDS_ADMISSION_FIX.md` | causa raiz da não admissão + correção + verificação 5/5 |
| `CLOUD_PILOT4_SUMMARY.md` | **os três braços 8/8**, 30 inferências sem falha, gasto medido US$ 0,050 |
| `WS_TEST_LINUX_2026-12-09.log` / `WS_TEST_LOCAL_2026-12-09.log` | logs dos gates de teste |

### 6.5 Como rodar

```powershell
$env:CARGO_TARGET_DIR="$env:USERPROFILE\.cache\tese-rust-target"
$env:CYCLONEDDS_STATIC='1'
Set-Location src\rust
cargo fmt --all -- --check
cargo clippy -p openrouter -p luna-planner -p workflow-engine -p agent -p frontier-runtime --all-targets --features dds -- -D warnings
cargo test -p openrouter -p luna-planner -p workflow-engine
cargo test -p agent -p frontier-runtime --features dds -- --test-threads=1
bash tools/ws_test.sh        # gate do workspace (Linux)
```

```bash
cd src/rust/baselines/py
python -m unittest tests.test_openrouter_provider tests.test_dds_active
```

---

## 7. Limitações conhecidas e pendências

1. **O-4b (parcial, 2026-12-09)** — o republisher do terminal deixou de ser no-op (republicação incondicional) e sua regressão foi **isolada com vermelho → verde** (`republish_isolated`: sem ele o cliente recebe o chunk final mas nunca o DONE). Continuam abertos: o requeue **sem ownership** (strength 10) ainda trava a task e a identidade de tentativa (item 11).
2. **Teto de tokens por nó** — 526 no DDS contra 512 por chamada nos braços Python; falta um campo explícito de teto por nó na política (decisão do autor; muda a semântica do intent).
3. **Orçamentos separados** — `--budget-micro-usd` (planner) e `--cloud-budget-microusd` (agente) são por processo.
4. **`LLM.InferenceRequest/Result/Error` e `ServerStatus`** sem writer no caminho cloud.
5. **Lock do journal (resolvido, 2026-12-09)** — o lock passou a ser por handle de arquivo (`File::try_lock`), sem heurística de PID; verificado no Windows entre processos (`second_process_cannot_open_a_locked_journal`).
6. **`content` nulo do provedor (decidido, 2026-12-09)** — semântica comum aos dois lados: tool call ou raciocínio sem texto são respostas válidas; vazio sem nada disso é erro tipado (`RC_NULL_CONTENT` / `OpenRouterNullContentError`).
7. **RBAC** — o SDD pede, mas não há modelo de papéis.
8. **Custo por workflow dentro do engine** — o journal não carrega tokens/custo; hoje sai da telemetria do agente no driver.
9. **Windows** — `orchestrator-studio` e `studio-ssh` exigem NASM (`aws-lc-sys`) ou troca de backend.
10. **CI (parcial, 2026-12-09)** — o `security.yml` passou a rodar os gates canônicos por crate (`tools/ws_clippy.sh` / `tools/ws_test.sh`) e a política de workflow exige esses comandos; **falta um run real do CI** para confirmar. O job `dependencies` (cargo-audit/cargo-deny) não foi tocado.
11. **Identidade de tentativa no requeue (FIX09)** — `TaskOutput` é chaveado por `(task_id, seq_num)` e não carrega `retry_count`: duas tentativas do MESMO agente ainda colidem. Desenho documentado (`seq_num` por tentativa), **não aplicado** — decisão reservada ao autor.
12. **Memória do cache de `TaskOutput` (FIX12)** — tetos explícitos por task (32 MiB) e por processo (256 MiB), com rejeição tipada e métrica de pico; falta o limite **por workflow** (o cache é chaveado por `task_id`).

---

## 8. Índice de arquivos

| caminho | conteúdo |
|---|---|
| `src/rust/README_CLOUD_ONLY.md` | build, run, orçamento, privacidade, toggles e rollback do caminho ativo |
| `src/rust/AGENTS.md` | manual SDD, comandos canônicos, Definition of Done |
| `src/rust/config/models.openrouter.toml` | catálogo tier → modelo |
| `src/rust/tools/ws_test.sh`, `ws_clippy.sh` (+ `.ps1`) | gates do workspace por crate |
| `src/rust/.github/workflows/rust.yml` | CI do caminho Rust |
| `src/rust/baselines/py` | driver e braços LangGraph/MAF/DDS ativo |
| `src/rust/specs/frontier-dag-luna/CLOUD_MIGRATION_GATES.json` | 24 gates com comando, evidência e status |
| `src/rust/specs/frontier-dag-luna/PROMOTION_STATE.json` | estado de promoção e pendências |
| `src/rust/specs/frontier-dag-luna/BENCHMARK_CLOUD_PROTOCOL.md` | protocolo de campanha |
| `src/rust/specs/frontier-dag-luna/evidence/` | paridade, pilotos, logs de gate |
| `notes.md` (raiz do workspace) | Parte I: estado vivo, §I.11–I.17 |
