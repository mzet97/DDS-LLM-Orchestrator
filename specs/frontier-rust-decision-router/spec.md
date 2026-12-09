# Frontier Rust Decision Router — Spec (SDD próprio, sem GitHub Spec Kit)

Data-base: 2026-12-08. Prazo de defesa: 03/03/2027.
Estado: `BLOCKED_WITH_IMPLEMENTED_CANDIDATE` até os gates M6; promoção nunca automática.

## Objetivo

Substituir SOMENTE a decisão semântica do roteamento adaptativo (hoje worker
Python Laya/Unsloth) por um roteador 100% Rust que chama `gpt-6-luna` via
OpenAI Responses API, valida a resposta no contrato Q12 v2 / `POLICY_V7` e
publica `Routing.Decision` nos contratos DDS já existentes
(`WorkflowPlanning.idl`, módulo `dds_llm_workflow_v1`).

Fora de escopo: treinar modelos (T913/T914 suspensos), alterar IDL, criar
tópicos, duplicar `workflow-engine`, tocar claim/monitor/recovery, usar a API
externa em EXP1–EXP4, multi-provider, UI.

## Fatos auditados (M0, ver AS_IS.md)

- Não existe tipo `WorkflowDecision`; o tipo canónico é `RoutingDecision`
  (tópico `Routing.Decision`).
- `RoutingDecision` NÃO tem campos `complexity`/`urgency`/`needs_planning`:
  tem `requires_planning_probability`, `priority_score [0,2]`,
  `priority_probabilities [3]`, distribuições de QoS e de capabilities.
- As 8 capabilities são o catálogo FECHADO rev 1 de
  `workflow-engine/src/capability_catalog.rs` (= `questions.py::CAPABILITY_CATALOG`).
- O validador Rust (`workflow-engine::decision::validate`) é a autoridade
  final; decisão com `calibration_revision` divergente do pin é `shadow_only`
  e não materializa Tasks.
- `POLICY_V7` (`policy_v7.py:38-44`): `POLICY_VERSION="v7"` →
  `policy_revision: u32 = 7` (confirmado no vetor golden
  `decision-full`, `policy_revision=7`); `QUESTIONS_REVISION=2`.

## Requisitos

- REQ-FR-001: binário Rust sem Python/PyTorch/Unsloth no processo nem na
  cadeia de startup; testes offline sem rede e sem `OPENAI_API_KEY`.
- REQ-FR-002: saída Q12 v2 com os 12 eixos individuais (nunca `caps_agg`):
  `qos_profile` (5), `needs_planning`, `complexity 1..3`, `urgency 0..2`,
  8 × `cap__*`. Ver ADR-002 sobre complexity `0`.
- REQ-FR-003: Structured Outputs estritos (`text.format=json_schema`,
  `strict=true`, `additionalProperties=false`, 12 chaves obrigatórias).
- REQ-FR-004: mapeamento Q12 → `RoutingDecision` determinístico (ADR-001),
  aceite pelo `validate` existente sem alterar o validador.
- REQ-FR-005: fail-closed — timeout/429/5xx/401/403/refusal/incomplete/JSON
  inválido/violação de política/orçamento nunca fabricam decisão OK;
  publicam `DS_ERROR` tipado (ReasonCode existente) ou abstêm localmente.
- REQ-FR-006: `payload_hash` pelo digest documental do contrato
  (preimage exclui `payload_hash`), igual ao `digest.py` do worker.
- REQ-FR-007: `questions_digest(2)` byte-idêntico ao Python
  (`json.dumps(sort_keys, ensure_ascii=False)`, separadores `, `/`: `),
  pin `3f8d8974f77130ce58899bdf98ce33d5ef41753022bb455cfaa8cca7418ad35a`
  assertado em teste (falha = fail-fast).
- REQ-FR-008: modos `shadow` (calibration_revision vazia → engine não
  materializa; `tasks_written=0` pelo engine) e `active` (exige
  `--calibration-revision` explícita que o operador fixa como pin no
  `wf-run`); exatamente um publicador de decisões por domínio.
- REQ-FR-009: segredo só via `OPENAI_API_KEY` (ambiente); nunca em log,
  audit, config file ou erro. Audit JSONL grava `prompt_hash`, não o texto.
- REQ-FR-010: custo configurável/versionado (tabela de preços como config,
  default = página oficial consultada em 2026-12-08), teto por campanha,
  custo USD/1000 decisões calculável do audit.
- REQ-FR-011: chamada paga só com `--allow-paid-api` + chave + orçamento;
  default offline/mock. `LIVE_API_NOT_TESTED` enquanto não autorizado.
- REQ-FR-012: legado T900–T912 intacto (ver LEGACY_LAYA_INVENTORY.md);
  rollback por configuração (voltar ao worker histórico em shadow) sem
  desbloquear treino.

## Critérios de aceite

Os gates do §12 do prompt mestre, verificados em REPORT.md com comandos e
saídas reais. Sem promoção automática: o estado final desta entrega é
candidato implementado, não cutover.
