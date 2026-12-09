# M0 — AS-IS (auditoria 2026-12-08, somente leitura)

Método: 7 auditores em paralelo + crítico adversarial + follow-up, todos
read-only, citando corpo de código (não busca). Nenhum arquivo alterado,
nenhum Python executado, nenhuma chamada de API, nenhum `cargo` executado
pelos auditores (sandbox UNC). Verificação local posterior: `git status`.

## Contrato DDS real

- 2 IDLs canónicos (`OrchestratorDDS.idl`, `OrchestratorV4.idl`, 19 tópicos
  congelados) + `WorkflowPlanning.idl` opt-in (5 tópicos fase 900):
  `Workflow.Intent`, `Routing.Decision`, `Agent.Capabilities`,
  `Workflow.Plan`, `Workflow.State` (`dds-contract/idl/WorkflowPlanning.idl:9-13,215-357`).
- Chaves: Intent`{request_id}`, RoutingDecision`{request_id,decision_id}`,
  Capabilities`{agent_id}`, Plan/State`{workflow_id,plan_revision}`.
- `RoutingDecision` (idl:250-277): sem campos complexity/urgency;
  `priority_score` é a esperança de urgency do worker (`decide.py:193`).
- Enums `long` ordinais (Emenda 3): QosIntent BALANCED=0, CRITICAL=1,
  STREAM_LIKE=2, LOW_COST=3, FAILOVER=4; ReasonCode 0..14 congelado.
- Codegen: `build.rs:34-67` resolve o snapshot LOCAL `idl/` (o comentário
  `lib.rs:8-9` que aponta `third_party/` está stale); anti-drift não cobre
  WorkflowPlanning; `cyclonedds-build 3.0.1` perde bounds `string<N>`.

## Validador (autoridade final)

`workflow-engine/src/decision.rs:116-394`, ordem first-reject:
schema=1 → correlação → pinos de revisão (checkpoint só se intent não-vazio)
→ janela de validade (skew 5 s) → status×reason → distribuição QoS
(soma 1±1e-6, argmax = `qos_profile`) → prioridade ([0,2], 3 probs →
1/5/10) → capabilities (catálogo v1 fechado, limiar 0.5) → confiança.
`shadow_only = calibration_pin.map(|p| rev != p).unwrap_or(true)`.

Runtime (`runtime.rs:212-289`): shadow Aceito não materializa nada;
`Error`/`Reject` NÃO são terminais — caem em `map_fallback` pré-autorizado
e podem gerar trabalho. Orçamento NÃO está em `validate()`: tokens no DAG
(`dag.rs`), custo parcial em `qos_mapper.rs` (só LOW_COST tem teto positivo)
e reserva em `journal.rs` (SQLite WAL, schema v2, `laya1-` = sha256).

## POLICY_V7 / QUESTIONS_V2

Fonte: `_dataset_builds/unified_candidate_v5/scripts/policy_v7.py` importa
`src/rust/workers/laya-worker/src/laya_worker/questions.py` (a cópia
`tools/colab_gen/questions.py` é V1-only, NÃO portar).
`POLICY_VERSION="v7"`, `ACTIVE_QUESTIONS_REVISION=2`, GOLD12 = 4 eixos +
8 `cap__*`. Invariantes em `verify_policy_q12_invariants` (exit 2).
Digest: `questions.py:217-220` SHA-256 de `json.dumps(q12, sort_keys=True,
ensure_ascii=False)` com separadores default Python. O pin
`3f8d…ad35a` NÃO foi recomputado na auditoria (sem executar Python) —
é assertado no primeiro teste Rust (REQ-FR-007).
Armadilha: complexity `0` é válido no Q12/label, mas o gold curado v5.1
rejeita `0` (`INVALID_COMPLEXITY_ZERO`). Ver ADR-002.

## Legado ativo vs histórico

Ativo (importado/Popen/validado hoje): único worker
`src/rust/workers/laya-worker/` (`laya_worker.cli:main`, backends
laya|unsloth, default laya; publica SÓ `Routing.Decision`,
`tasks_written=0`); starters apenas harnesses `run_shadow_t904.py`/
`run_e2e.py` (Popen). Nenhum systemd/CI/docker de produção encontrado
dentro do worker (negativa repo-wide não provada — busca limitada).
Histórico congelado: `specs/912-dose-capabilities/` (PREREG 2026-11-18),
`src/laya_t900_handoff/t9*/`, `_dataset_builds/unified_candidate_v4*/`
(superado), bundle v5.1 A1 (400 prompts, revisão dupla-cega no ar).
Runtime ainda fixa T900 `35813054…` em shadow; T905–T912 não estão wired.

## Git (observado, read-only escalado)

Repo é `src/rust` (a raiz `Z:\tese` não é repo). Branch
`t912-dose-capabilities`, HEAD `d58d1fd`, árvore SUJA pré-existente:
6 modificados (`workflow-engine/tests/decision_validator.rs`,
`laya-worker/{adapter,cli,decide,questions}.py`, `harness/py_workflow_pub.py`)
+ 3 não rastreados (`dataset_builds/`, `harness/smoke_shadow_v2.py`,
`tests/test_questions_v2.py`). Proveniência dessa sujeira vs instrução de
congelamento: não explicada nos documentos — P1 em RISK_REGISTER.md.
Por isso esta entrega NÃO commita: misturar sujeira alheia violaria o freeze.

## OpenAI (só documentação oficial, 2026-12-08)

Verificado em developers.openai.com (HTTP 200): modelo `gpt-6-luna`
(1 050 000 ctx, 128k out), Responses suportado, Structured Outputs via
`text.format{type:json_schema,strict:true}`; `reasoning.effort`
none|low|medium|high|xhigh|max; omitir `temperature`/`top_p` quando
effort != none; `store:false` válido; refusal = content `{type:"refusal"}`;
incomplete = `status:"incomplete"` + `incomplete_details.reason`;
429: seguir `Retry-After` e backoff só para rate-limit temporário
(`slow_down`), nunca quota/billing. Preço Standard: US$ 0,10/1M entrada,
US$ 0,01 cache, US$ 0,125 escrita de cache, US$ 0,50/1M saída.
Sem snapshot datado (`Snapshots=[gpt-6-luna]`) — drift não fixável por pin.
Nenhuma chamada live feita; disponibilidade por conta/tiers não verificada.

## Decisões do autor já registradas

Opção A (frontier router, sem retreino antes da defesa) decidida pelo autor
em `HANDOFF_FRONTIER_ROUTER_2026-12-08.md:11-24`; aprovação do orientador
ainda pendente em `REUNIAO_ORIENTADOR_2026-12-08.md:156-168`. O prompt
mestre 2026-12-08 fixa o provider em OpenAI `gpt-6-luna` (substitui os
candidatos Gemini/GPT-4o-mini/Claude Haiku do handoff).
