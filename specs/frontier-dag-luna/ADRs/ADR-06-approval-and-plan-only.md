# ADR-06 — Aprovação e `plan_only`

**Data:** 2026-12-08 · **Status:** aceito · **Fase:** F0/F5

## Contexto

`workflow-request.v1` tem `approval: plan_only | external | always`.
`execution-plan.v1` tem `status: ready_to_execute | waiting_approval`. O
pacote exige `plan_only` com **0 Tasks** em DDS real e aprovação durável e
auditável para efeitos externos. Não existe gate de aprovação no
`workflow-engine` (grep `approval|approve`: zero). Os ordinais de
`WorkflowStatus` v1 são congelados.

## Decisão

1. `plan_only` ⇒ o engine publica `Workflow.Plan` + `Workflow.PlanMeta` +
   `Workflow.State` e **nunca materializa**: `tasks_written = 0`, sem
   `journal.reserve`, sem entrada em `attempts`. O workflow fica não-terminal
   e auditável, com `approval_state = "plan_only"` no `PlanMeta`.
2. `external`/`always` ⇒ o engine **segura a materialização** até existir um
   registro durável de aprovação: tabela `approvals(workflow_id, plan_revision,
   approved_by, decision, reason, created_ns)` e publicação do tópico
   `Workflow.Approval`. `external` exige aprovação apenas quando o plano
   declara efeitos externos (nós `action=tool` ou política de side effect); no
   MVP, como `tool` é rejeitado (gate V10), `external` equivale a `always`
   na prática — registrado, não escondido.
3. Como `WorkflowStatus` v1 não pode ganhar ordinal novo, o estado de
   aprovação vive em `PlanMeta.approval_state`; o `Workflow.State` v1 fica em
   `WS_WAITING_PLAN (2)` enquanto pendente. Nenhum agente consegue claim sem
   Task publicada, então a barreira permanece consistente.
4. Aprovação negada ⇒ workflow FAILED com `RC_POLICY_DENIED`; aprovação é
   idempotente por `(workflow_id, plan_revision)`.

## Consequências

- `plan_only` é testável em DDS real: `tasks_written=0` com plano publicado.
- O operador aprova por CLI/Studio publicando `Workflow.Approval`; o engine
  consome e destrava a materialização no tick seguinte.
- Nenhuma mudança em `WorkflowStatus`/`ReasonCode` v1.

## Alternativas descartadas

- **Novo ordinal `WS_WAITING_APPROVAL`**: estende enum congelado e quebra
  leitores v1.
- **Aprovação só em memória**: não é durável nem auditável.
