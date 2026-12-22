# tasks — marcos F0–F8 (M0–M7)

Status: `[x]` feito com evidência · `[ ]` pendente · `[~]` parcial

## F0 — Descoberta, congelamento e ADRs (M0)
- [x] AS_IS.md com gaps verificados no código
- [x] RISK_REGISTER.md (R1 materializado: sem idlc)
- [x] LEGACY_INVENTORY.md + MIGRATION_MATRIX.md
- [x] LEGACY_FREEZE_MANIFEST.json (hashes SHA-256)
- [x] ADR-01..ADR-08
- [x] requirements.md / design.md / tasks.md / tests.md / traceability.md
- [x] Verificação de idlc, Python, geradores de mock/digest

## F1 — Contratos v2
- [x] `idl/WorkflowPlanningV2.idl` (módulo `dds_llm_workflow_v2`, 4 tópicos)
- [x] `WorkflowPlanningV2.schema.json` + `.digest_vectors.json` (18 vetores)
- [x] `build.rs` (compilar + listas de tipos)
- [x] `workflow_mock_v2.rs` (gerado) + `lib.rs` (módulo/typenames/tópicos)
- [x] `tests/workflow_planning_v2_fixture.rs` (IDL↔fixture↔mock↔digest)
- [x] `dds-dataspace`: `WorkflowSpaceV2Api` (InMemory + DDS)
- [x] Gate: testes de `dds-contract` e `dds-dataspace` verdes; clippy/fmt verdes

## F2 — Parser de tags, WorkflowRequest e política (M1)
- [x] `crates/luna-planner` (esqueleto, deps do lock)
- [x] `tags`: parser estrito com linha/coluna
- [x] `request`: WorkflowRequest v1 + gate + projeções v1/v2
- [x] Decisão determinística passando `decision::validate`
- [x] Gate: testes de parser/política (35 testes verdes)
- [x] Catálogo revisão 2 em `capability_catalog.rs` + `decision.rs` +
      `eligibility.rs` + `dag.rs` + `announce_self` (ADR-03)
- [x] Validação das 4 fixtures do pacote contra os tipos —
      `luna-planner/tests/package_fixtures.rs` (4 testes): os dois
      `workflow-request.v1` (auto_dag e user_dag) passam no gate de politica, a
      `plan-proposal.v1` **compila** contra o request do pacote e o
      `execution-plan.v1` deserializa estrito. O pacote vive fora de `src/rust`;
      sem ele no ambiente, o teste avisa e sai.

## F3 — Backend Luna e prompt (M2)
- [x] `crates/frontier-openai` (research-only): usada pelo `decision-router`
      (migrado em B1) e pelo `luna-planner` apenas com a feature
      `research-openai` (`OpenAiLunaBackend` + bin `luna-probe`); o caminho
      ativo usa `openrouter`
- [x] `prompt`: system prompt versionado (hash) + RUNTIME_CONTEXT
- [x] `proposal`: plan-proposal.v1 estrito (deny_unknown_fields)
- [x] `backend`: `PlannerBackend`, `OpenAiLunaBackend`, `MockBackend`
- [x] `audit`: JSONL sem texto de prompt nem chave
- [x] Carregador opcional de `.env` (autorizado pelo autor; `.env` no gitignore)
- [x] Testes de fake server (200/429/401/500/budget/refusal/incomplete/
      timeout/schema/SSRF) — 21 testes, zero rede
- [x] Gate: zero chamada paga

## Cloud-only OpenRouter (plano P0–P10) — 2026-12-08

- [x] **P1** — catalogo Rust (`crates/openrouter/src/catalog.rs` +
      `config/models.openrouter.toml`) com os 5 IDs literais validados;
      preflight `GET /models` executado (sem inferencia paga): **452 modelos**,
      os 5 IDs presentes, `catalog_hash=c844cba2e638…b3bd4`; auditoria em
      `specs/frontier-dag-luna/evidence/MODEL_CATALOG_AUDIT.json`.
- [x] **P2 (W2)** — cliente OpenRouter + **14 testes de integracao** contra
      mock server local (loopback, zero rede): 200 com custo/generation_id,
      429 com retry, 402 sem retry, 5xx com retry e falha, recusa vs
      `finish_reason=length`, **fallback proibido**, alias movel aceito,
      custo ausente = `None` (reserva cobrada), `live_requests_enabled=false`
      recusando antes de abrir conexao, budget bloqueando antes da chamada,
      SSE com chunks e **um unico `is_final`**, SSE sem `[DONE]` = corte
      tipado, preflight `GET /models` com orcamento zero, e **limite de
      concorrencia** (semaforo) respeitado. Total da crate: 32 testes.
- [x] **W0 (R2 fechado)** — probe da Luna via OpenRouter:
      `openai/gpt-6-luna` **aceita** `response_format` json_schema estrito com
      `provider.require_parameters=true` e `allow_fallbacks=false`.
      `model_resolved=openai/gpt-6-luna`, `generation_id=gen-1796776758-EOhwapwsM4WhAS6y3AI0`,
      upstream `OpenAI`, 412 tokens de entrada / 1021 de saida,
      `cost_microusd=552`, latencia 10 631 ms, `content_is_json=true`.
      Evidencia: `specs/frontier-dag-luna/evidence/LUNA_PROBE_OPENROUTER.json`.
      **Nao e necessario o ramo alternativo de parser de texto.**
- [~] **W3 (parcial)** — `plan-proposal.v2` (schema + tipos + validacao de
      tier), tag `#tier` no parser, e `compiler_v2` com **tier -> modelo pelo
      catalogo** (pedido x efetivo, pin do ultra, tier do usuario imutavel).
      luna-planner: **92 testes** (64 lib + 21 compilador v1 + 7 compilador v2).
      **Pendente:** `SYSTEM_PROMPT_LUNA_PLANNER_v2_CLOUD.md`,
      `workflow-request.v2` + normalizador, `OpenRouterLunaBackend`.
- [x] **W1 (M0)** — inventário de inferência local + ADR + freeze:
      `specs/frontier-dag-luna/M0_INVENTORY.md` (caminho -> papel ->
      desativar/arquivar/substituir/manter histórico),
      `ADRs/ADR-09-cloud-inference-openrouter-v1.md` e
      `CLOUD_ONLY_FREEZE.json` (hashes SHA-256 dos contratos, testes verdes,
      resíduos). Achados: A1 — `LLM.InferenceRequest/Result/Error` e
      `ServerStatus` ficam sem writer no caminho cloud (impacto na emenda
      metodológica); A2 — `--provider-constraint` default `local-only` com
      `--engine cloud` (sem efeito funcional; corrigir doc/CLI em M9);
      A3 — sem metadado Git neste host (baseline por hash de arquivo).
- [x] **W4** — PlanMeta + aprovação durável (ver abaixo) e **tier/modelo no wire**: `WorkflowPlanningV3.idl` (módulo `dds_llm_workflow_v3`, overlay aditivo: `Workflow.TierDirective` + `Workflow.NodeTiers`), mock v3, `WorkflowSpaceV3` (in-memory + DDS), publicação/consumo no `frontier-runtime` e diretiva publicada pelo `luna-run`; a diretiva do wire prevalece sobre `--tier`.
- [x] **W5 (M5)** — `POLICY_COST_SECURITY_GATES.md`: tabela de gates de QoS/tier,
      custo e seguranca com evidencia no codigo + casos adversariais.
      Fechados nesta rodada: anexos a terceiros exigem autorizacao explicita
      (`AdminPolicy::allow_attachments_to_third_party`, default negado); dupla
      chave de opt-in para chamadas reais (`openrouter.live_requests_enabled`);
      `limits.max_parallel_nodes` como teto de paralelismo no `luna-run`.
      Divergencias registradas: G1 (override de QoS ignorado em vez de
      rejeitado), G2 (flags de `[experiments]` sao declarativas), G3 (custo por
      tier desconhecido), G4 (orcamentos separados por processo), G5/G6 (achados
      A1/A2 do M0).
- [x] **W8 (M8)** — `OBSERVABILITY_COVERAGE.md` + `evidence/OBSERVABILITY_TRACE_EXAMPLE.jsonl`
      (gerado por execucao real contra mock local). Telemetria de inferencia
      (`CloudTelemetry`: generation id, modelo resolvido, tokens, custo, TTFT,
      RTT, chunks, falha) e do planner (`planner_calls.latency_ms`,
      `cost_microusd`, `generation_id`). Defeitos corrigidos: reserva de
      orcamento vazava no streaming; stream nao recebia usage/generation id;
      stream nao barrava fallback de modelo.
      Pendencias: ITL, agregacao de custo por workflow, auditoria dos campos
      `t_*` da Task.
- [x] **W9 (M9)** — `CLOUD_MIGRATION_GATES.json` (23 gates com comando e
      evidencia; 18 PASS, 1 FAIL, 4 BLOCKED). Fechados nesta rodada:
      **G06** — smoke DDS real com OpenRouter mockado em loopback
      (`agent/tests/cloud_e2e.rs`: task -> CloudEngine -> SSE local ->
      TaskOutput -> DONE, com telemetria e custo conferidos); **G23** — job
      `rust` no CI (fmt do workspace, clippy das crates ativas, testes sem e
      com DDS serializados).
      **O-4b: ABERTO** (G22 FAIL) — o republisher e no-op e a perda esta
      adiante (condicao dupla DONE+chunk final no cliente, ou requeue
      strength-200 do orchestrator); o fix segue default OFF e o harness usa
      inferencia local, precisando ser refeito com `--engine cloud` antes do
      teste de falha confirmatorio.
- [x] **W6 (M6)** — `BASELINE_CLOUD_PARITY.md`: provider OpenRouter dos
      baselines (`providers/openrouter.py` + `OpenRouterPort` + `--provider
      openrouter` no driver, com `--tier`, `--catalog`, `--allow-paid-api`,
      `--budget-microusd`, `--max-retries`, `--send-seed`), 10 testes sem rede,
      e `evidence/workflow_fixture.json` (DAG congelado + hashes de prompts +
      node -> modelo por condicao + hash do catalogo).
      **Harness de equivalencia offline pronto**: `tools/mock_openrouter.py`
      (provedor deterministico em loopback, validado: resposta por hash de
      modelo+prompt, `usage.cost`, `/v1/models`) e `tools/parity_offline.py`
      (LangGraph x MAF sobre `seq_chain_v1`, comparacao byte a byte).
      **Executada** na VM .62 (venv de campanha instalado com os pins do
      repositorio, autorizado pelo autor): LangGraph x MAF sobre `seq_chain_v1`
      contra o mock deterministico, **byte-identicos nas tres etapas**
      (`evidence/PARITY_OFFLINE.json`).
      **Braco DDS executado** contra o mesmo mock (`tools/parity_dds_arm.py`):
      workflow admitido, plano persistido, 3 tentativas `done`, 3 artefatos —
      agora com o **mesmo modelo** dos bracos Python (tier medium) e **artefatos completos** — o runtime concatenava so os chunks `is_final` e truncava o streaming (corrigido); a comparacao com os bracos Python esta registrada em `evidence/PARITY_CROSS_ARM.json`.
      **Defeitos reais do caminho ativo encontrados e corrigidos:** (1) o
      `luna-run` publicava intencao/decisao ANTES das assinaturas e o runtime
      nao recebia nada (topicos da fase 900 com `KeepLast(1)` sem
      `DurabilityService`) — a semente agora e publicada por `run_frontier`
      depois das assinaturas (`FrontierSeed`); (2) `run_frontier` nao drenava a
      stream de `TaskOutput`.
      **Pendente:** apenas a comparacao cloud (chave, teto e decisao) — a paridade offline esta fechada.
- [x] **W7 (M7)** — `BENCHMARK_CLOUD_PROTOCOL.md` (modos A/B/C, mapa
      EXP0–EXP4, amostragem, freeze, metricas, analise, orcamento, manifests,
      ferramentas) + `EXPERIMENTAL_AMENDMENT.md` v1 (**PROPOSTA: aguarda
      aprovacao do orientador; nenhuma coleta nova antes disso**) +
      `tools/budget_dry_run.py` com exemplos gerados
      (`evidence/BUDGET_DRY_RUN_EXAMPLE.json`: modo B, 1 440 chamadas, teto
      72 000 000 microusd; `BUDGET_DRY_RUN_MODE_C.json`: 1 920 chamadas, teto
      96 000 000 microusd).
      **Pendente:** margens cloud pre-registradas para TOST nos modos B/C,
      metrica de qualidade, autorizacao de teto e de numero de chamadas.
- [x] **W10 (M10)** — `src/rust/README_CLOUD_ONLY.md` (build/run, variaveis,
      setup OpenRouter, modelos e tiers, orcamento, privacidade, feature
      toggles, caminhos da instalacao, rollback, limitacoes),
      `PROMOTION_STATE.json` (**BLOCKED_WITH_IMPLEMENTATION**: 18 PASS,
      1 FAIL, 4 BLOCKED; backlog priorizado P0–P3) e
      `TESE_SECAO_CLOUD_ONLY.md` (rascunho LaTeX com mapa de insercao;
      **o .tex nao foi alterado**).
      **Pendente:** aplicar o rascunho ao .tex (autor), O-4b, aprovacao da
      emenda e execucao da campanha.
- [~] **O-4b (diagnostico avancado, bug ainda ABERTO)** — observador
      instrumentado em `agent/tests/o4b_observer.rs` (publication_handle por
      amostra, 4 variantes via `O4B_VARIANT`) + evidencia em
      `specs/905-otimizacao/o4b/OBSERVER_2026-12-08.md`: o bloqueio e a
      arbitragem de Exclusive Ownership na instancia `Tasks`; com writer do
      orquestrador persistente (strength 200) ou requeue sem ownership
      (strength 10), B nunca clama e o cliente nao recebe terminal; com requeue
      que cede o ownership, B conclui e o cliente ve DONE + chunk final. O
      republisher do agente confirma-se no-op.
      **Medido com processo real** (`agent/tests/o4b_process.rs`, kill de
      verdade, `--openrouter-base-url` adicionado ao agente): B recupera por
      historico, conclui a inferencia e o cliente recebe o chunk final, mas o
      **DONE em `Tasks` nunca chega** (arbitragem contra o writer morto dentro
      do lease) — a metade que falta da condicao dupla do cliente.
      **Metade do agente CORRIGIDA e medida**: `spawn_terminal_republish`
      republica o terminal de forma incondicional, em background, por
      lease + margem (default ON; `AGENT_ENSURE_TERMINAL=0` desliga) —
      3/3 execucoes com DONE + chunk final no harness de processo real
      (antes: DONE=false). Suite do agente com DDS segue verde, sem stall.
      **Metade do reaper IMPLEMENTADA**: `decide_requeue` (regra pura, 4
      testes) + releitura do mesh em `reassign_and_publish` — nao reatribui
      terminal nem task de outro dono vivo, e reatribui a partir da copia do
      mesh (nao do cache).
      **Validado ponta a ponta** com o orquestrador REAL em processo separado
      (variante `reaper`): nenhum requeue clobrou o terminal e o cliente viu
      DONE + chunk final. **O-4b corrigido no caminho medido**; o A/B
      historico (5 runs por braco) deve ser refeito na campanha confirmatoria.
- [x] **G03 (clippy do workspace)** — gate por crate nas duas configuracoes de
      feature (`src/rust/tools/ws_clippy.sh`; `cargo clippy --workspace`
      unifica features e quebra os testes do space v2). `WS_CLIPPY_FAIL=0` na
      VM Linux .62 apos corrigir: 2 avisos reais no `control-panel`, o
      `RequeueDecision` do O-4b (`PartialEq` sobre `Task` gerado),
      `frontier-runtime` sem `dds` (lib gated) e os testes do space v2 que so
      compilavam no mock. O job do CI passou a usar o script.
      **Cobertura do `WorkflowSpaceV2` em modo DDS:** fechada por
      `dds-dataspace/tests/workflow_space_v2_dds.rs` (round trip real entre
      dois participants, dominio 94, quatro topicos).

## Destravamento (plano B1–B8) — 2026-12-08

- [x] **B1** — `decision-router` migrado para `frontier-openai` (reqwest
      removido da crate). Gate: 33 unit + 5 fake server verdes.
- [x] **B2** — compilador `luna-planner::compiler` (proposal -> candidate ->
      `dag::validate_candidate` -> ExecutionPlan + `plan_hash` + `NodeMeta`).
      Gate: 21 testes verdes (fork/join, ciclos, input_refs, tool, user_dag,
      sequential, 1 saida por no, catalogo rev 1 x rev 2, orcamento, schema).
- [x] **B3 (ciclo resolvido)** — decisao do autor: nova crate
      `frontier-runtime` com o binario `luna-run` (`wf-run` fica para o
      caminho legado). `LunaPlannerAdapter` implementa a trait `Planner` do
      engine; o `Workflow.Request` v2 alimenta o adaptador; politica de
      admissao de fronteira (catalogo rev 2 + pin).
      Gate: `cargo test -p frontier-runtime --features dds` — **4 testes**
      (admissao + plano + 1 task materializada; shadow sem pin nao materializa
      nem chama o planner; sem request canonico falha fechado).
- [x] **B7.1** — `workflow-engine` e `agent` com reqwest rustls
      (sem `openssl-sys`; sem divergencia Windows/Linux).
- [~] B3.3–B3.13 (engine-interno) — **concluidos nesta rodada**:
      `NodeSpec.inputs` + store de artefatos + resolucao de `input_refs` no
      prompt (B3.3/B3.4); conversao checada de string (`try_ws`/`try_seq_n`/
      `try_plain`) + teto de prompt `max_prompt_bytes` (B3.5); `plan_hash`/
      `qos_profile`/`effective_decision_id` reais + `inputs` no `Workflow.Plan`
      e `plan_hash`/`assigned_agent_id`/`outputs`/timestamps reais no
      `Workflow.State` (B3.6); `EffectiveQos` na Task (B3.7); `max_parallelism`
      (B3.8); `InvalidOutput` como falha (B3.9); aprovacao/`plan_only` com
      **zero Tasks** (B3.10); `plans` + recovery sem replanejar + revisao de
      estado duravel no journal (B3.11); `planner_calls` + reserva no orcamento
      (B3.12); telemetria de estado (B3.13).
      **Pendente:** `PlanMeta` v2 (depende de W4).
- [~] B4–B8 — **as definições não estão neste arquivo nem no repositório** (o
      plano B1–B8 veio da conversa; B1, B2, B3.3–B3.13 e B7.1 estão entregues
      acima). Para fechar: colar a lista B4–B8 aqui.

## Rodada cloud-only — 2026-12-08 (sessao atual)

- [x] **Caminho ativo religado para OpenRouter v2** — `luna-planner::adapter_v2`
      (`LunaPlannerAdapterV2`: workflow-request.v2 + plan-proposal.v2 +
      compilador v2 com tier -> modelo pelo catalogo) e `frontier-runtime`
      passou a construir `OpenRouterLunaBackend` (egress unico
      `https://openrouter.ai/api/v1`); `frontier-openai` saiu do
      `frontier-runtime` (segue research-only para o `decision-router`).
      `luna-run`: `--planner luna|mock|mock-v1`, `--catalog`, `--tier`,
      `--max-prompt-bytes`, `--max-parallelism`.
      Gate: `cargo test -p frontier-runtime --features dds` — **18 testes**
      (13 v1 + 5 v2); `luna-planner` **106**; `workflow-engine` **38**
      (1 falha pre-existente de portabilidade do lock no Windows);
      clippy `--all-targets -- -D warnings` limpo nas tres crates.
- [x] **Residual resolvido:** `luna-planner` nao compila mais `frontier-openai`
      no build padrao: o backend v1 (`OpenAiLunaBackend`) e o bin `luna-probe`
      ficaram atras da feature `research-openai`, e `PlannerError` passou a usar
      `PlannerProviderError` (tipo local, codigos estaveis preservados). Gate:
      build padrao **108** testes, research **109**; `cargo tree` confirma que
      `frontier-openai` so entra com a feature.
- [x] **Residual resolvido:** lock de instancia do journal usava `/proc/{pid}` — no
      Windows uma segunda instancia podia reciclar o lock de um processo vivo
      (o teste `reopen_after_drop_keeps_decisions_and_lock_is_reusable` falhava
      aqui e passava no Linux). **Resolvido:** lock de arquivo do SO
      (`File::try_lock`) em vez de heuristica de PID; o teste passa nas duas
      plataformas (`workflow-engine` 46/46) e o piso do workspace subiu para
      Rust 1.89.
- [x] **Residual resolvido (A2 do M0):** `--provider-constraint` deixou de ter
      default fixo `local-only`: sem valor explicito deriva do `--engine`
      (`cloud` -> `cloud-only`) e `--engine cloud` com `local-only` falha na
      largada (fail-closed).
- [x] **Braco DDS do driver no caminho ativo** (pendencia 3 do
      `BENCHMARK_CLOUD_PROTOCOL.md`) — `baselines/systems/dds_active.py` +
      `--dds-mode active`: publica o workflow por `luna-run` contra um
      `agent --engine cloud` externo e le o journal (conteudo/hash por no,
      `task_id`/estado, `plan_hash`, telemetria do planner). Validado na VM .62
      contra o mock: `seq` 2/2, `forkjoin` e `serial` 1/1; evidencia em
      `evidence/DDS_ACTIVE_ARM_*.jsonl`. 6 testes offline novos.
- [~] **Piloto cloud (G19) — 2026-12-09** — executado com emenda aprovada, chave do
      `.env` (SFTP 0600 + `source`) e teto imposto de US$ 4,50: LangGraph 7/8 e
      MAF 6/8 com custo real por chamada; **braco DDS 0/8** (timeout de 180 s).
      Quatro achados reais em `evidence/CLOUD_PILOT_SUMMARY.md`: (1) capacidade de
      stream (`TaskOutput` `KeepLast(64)` + cache 256) insuficiente para respostas
      de 121-474 chunks — a montagem falha o no de forma tipada e o `luna-run`
      nao conclui; (2) `max_tokens` divergente entre bracos (512 x 4096); (3) o
      laco de stream do cliente Rust perde o `usage` final (tokens 0, custo
      desconhecido); (4) `content` nulo no provedor em 3 de 16 execucoes.
      **Pendente:** decidir capacidade, alinhar `max_tokens`, corrigir o `usage`
      do stream, tratar `content` nulo e reexecutar o piloto.
      **Tokens/custo por chamada:** resolvido com `agent --telemetry-jsonl` +
      `--dds-agent-telemetry` no driver (correlacao por `task_id`, total por
      workflow); 2 testes offline novos. Validado na VM: 3 nos, 33/21 tokens,
      1500 microusd.
- [x] **W4 (parcial) — PlanMeta + aprovacao duravel** — `luna-planner::plan_meta`
      projeta o plano compilado v2 em `Workflow.PlanMeta` (nos com
      `input_refs` nomeados e `outputs` tipados; `plan_hash` = digest do
      ExecutionPlan v2, conforme o IDL); `frontier-runtime` publica o PlanMeta
      apos a admissao e consome `Workflow.Approval` (decision=approved libera
      o `plan_only` via `approve_workflow`).
      Gate: `frontier-runtime` **19 testes** (13 v1 + 6 v2); `luna-planner`
      **108** (80 lib + 21 compilador v1 + 7 compilador v2); clippy limpo.
- [x] **W4 (restante)**: tier/modelo no wire entregue pelo overlay v3
      (`idl/WorkflowPlanningV3.idl`: `Workflow.TierDirective` +
      `Workflow.NodeTiers`, com publicação/consumo no `frontier-runtime` e no
      `luna-run`; a diretiva do wire prevalece sobre `--tier`). Ver G16.
- [ ] **Divergencia registrada**: `Workflow.Plan` v1 publica o digest do
      CANDIDATO persistido (verificado no recovery); `Workflow.PlanMeta`
      publica o digest do ExecutionPlan v2. A correlacao forte e por
      (workflow_id, plan_revision); unificar os digests e decisao de contrato.

## Bugs reais encontrados e corrigidos nesta rodada

1. **Deadline por no x deadline do workflow.** O compilador fixava
   `node.deadline_ns = intent.deadline_ns` do intent que o ADAPTADOR recalcula
   (alguns nanossegundos depois do intent do engine) — o `dag.rs` rejeitava com
   "prazo do no > prazo do workflow". Corrigido: deadline de no = 0; o prazo
   efetivo e o do workflow, aplicado na materializacao.
2. **Relogio ficticio em teste.** O runtime valida a janela de validade contra
   o relogio REAL; intent/decision construidos com epoch ficticio expiravam e a
   decisao era rejeitada (com fallback vazio => workflow FAILED silencioso).
   Os testes usam epoch real.
3. **Artefato truncado no streaming (achado na paridade M6/G19).** O runtime
   concatenava apenas os chunks de `TaskOutput` com `is_final`; como os
   engines publicam deltas, toda resposta em streaming era truncada ao ultimo
   delta no artefato e no prompt dos consumidores. Corrigido com
   `assemble_task_output` (dedup por `seq_num`, ordenacao, contiguidade desde
   0, exige `is_final`, concatena todos) + `OutputIncomplete` e falha tipada
   apos 20 ticks sem stream completo. 5 testes unitarios + 2 de integracao
   (`frontier-runtime/tests/output_assembly.rs`); braco DDS reexecutado na VM
   com artefatos = replies completos. Ver `notes.md` §I.11.

## F4 — Compilador (M3) — entregue em B2/W3/W4
- [x] `compiler`: proposal → candidate → ExecutionPlan + `plan_hash` (B2)
- [~] Semântica de modo; `input_refs`; `final_node_id`; budget; QoS (cobertos
      pelo compilador e pelo DAG). **RBAC: não há gate de RBAC no compilador.**
      O SDD do pacote pede "RBAC por `tenant_id` e papel na borda" e "RBAC para
      agentes/ferramentas" sem definir o modelo de papéis; hoje o que existe é
      allowlist global de capabilities (catálogo rev 2), gate de `action=tool`
      e política de anexos/privacidade. Implementar papéis exige decisão de
      contrato.
- [x] Projeções v1 (`Workflow.Plan`) e v2 (`PlanMeta`) (W4)
- [x] Gate: bateria de DAG + `plan_only` com 0 Tasks

## F5 — Integração engine + DDS (M4) — entregue em B3.3–B3.13 / W4
- [x] Journal: `plans`, `artifacts`, `approvals`, `planner_calls` (B3.11/B3.12)
- [x] Runtime: plano com `inputs`/`plan_hash`/`qos_profile`; `EffectiveQos`
      na Task; `max_parallelism`; `input_refs`; `on_done` completo;
      aprovação/`plan_only`; recovery pelo plano persistido; telemetria
- [x] Catálogo v2 em `decision.rs`/`eligibility.rs`/`announce_self` (F2)
- [~] `wf-run`: no caminho ativo os flags vivem no `luna-run`
      (`--planner luna|mock|mock-v1`, `--calibration-pin`, `--catalog-revision`,
      `--tier`, `--catalog`, `--max-prompt-bytes`, `--max-parallelism`);
      `--budget-micro-usd` e `--approval-mode` não foram verificados nesta rodada
- [x] Gate: testes DDS reais (domínio ≤232, `--test-threads=1`)

## F6 — Telemetria e artefatos (M5) — entregue em B3.12/B3.13/M8
- [x] Log estruturado por workflow (telemetria de estado B3.13 + `Workflow.State`)
- [x] Auditoria JSONL por chamada ao planner (`luna_planner::audit` +
      `planner_calls` com latência, custo e generation id)
- [~] Projeção v2 = `Workflow.PlanMeta` (W4); **não há tipo `WorkflowResult` no
      engine** — o resultado é `Workflow.State` + artefatos do journal
- [x] Gate: sem segredo/prompt em log (G18; allowlist da telemetria cloud)

## F7 — Matriz de aceitação (M6)
- [x] Matriz offline completa com status real (`CLOUD_MIGRATION_GATES.json`, 23 gates)
- [~] CI Rust por crate sem regressão: `src/rust/.github/workflows/rust.yml`
      (fmt, `ws_clippy.sh`, testes das crates ativas, `research-openai`,
      `ws_test.sh`) **executou verde no GitHub Actions** em `f06de83` e
      `1f67ffd` (2026-12-09). O `security.yml` (cargo-audit/cargo-deny com
      `--workspace --all-features`) **falha** — decisão do autor pendente
      (ajuste do `ci.yml` do Gitea e do cargo-audit)
- [ ] Campanha live: **não executada** sem teto confirmado (decisão #1)

## F8 — Entrega (M7)
- [~] README (`README_CLOUD_ONLY.md` cobre CLI, variáveis e rollback);
      diagrama e docs do Studio não verificados nesta rodada
- [ ] `DECISION_FRONTIER_DAG.json` (não existe no repositório)
- [x] Rollback documentado (`README_CLOUD_ONLY.md`)
- [ ] Proposta de commit/tag ao autor (não executada)
