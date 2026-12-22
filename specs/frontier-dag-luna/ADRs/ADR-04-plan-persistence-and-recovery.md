# ADR-04 — Plano compilado é persistido; recovery nunca replaneja

**Data:** 2026-12-08 · **Status:** aceito · **Fase:** F0/F5

## Contexto

`recover_from_journal` reidrata workflows admitidos chamando
`self.planner.plan()` de novo — o comentário do código assume explicitamente
que `direct` é determinístico. Com um planejador remoto:

- replanejar produz um DAG diferente ⇒ `node_id`s diferentes dos registrados
  em `attempts` ⇒ a tentativa ativa e o `task_id` determinístico
  (`laya1-<sha>`) deixam de casar;
- a barreira do agente exige `Plan` + `State` + `task_id` da **tentativa
  ativa**, então o recovery publicaria um plano incompatível com o journal;
- uma chamada paga poderia ser disparada por um restart.

## Decisão

1. O `ExecutionPlan` compilado (artefato canônico, com `plan_hash`) e o
   `PlanProposal` recebido são persistidos em uma nova tabela `plans`
   (`workflow_id`, `plan_revision`, `plan_hash`, `proposal_json`,
   `plan_json`, `created_ns`), na mesma transação da admissão do plano.
2. `recover_from_journal` passa a **reidratar o grafo a partir de `plans`** e
   a republicar `Workflow.Plan`/`Workflow.State` correspondentes — **sem**
   chamar o planejador. Se não houver plano persistido para um workflow
   admitido, o workflow é marcado FAILED com `RC_INVALID_PLAN` (fail-closed),
   nunca replanejado implicitamente.
3. `plan_revision` permanece 1 no MVP (um plano por workflow); a chave
   `(workflow_id, plan_revision)` já permite revisões futuras.
4. `plan_hash` é SHA-256 sobre o `ExecutionPlan` canônico serializado com
   ordem declarada, excluindo o próprio campo — mesma família de convenção do
   `payload_hash` documental do v1.

## Consequências

- Restart do `wf-run` retoma a mesma tentativa ativa sem custo de API.
- Teste obrigatório: workflow com plano persistido + restart ⇒ mesmo
  `task_id`, mesmo grafo, zero chamadas ao backend.
- IN_DOUBT continua bloqueando re-execução automática.
- `admit_workflow` não muda; a persistência do plano é uma escrita adicional.

## Alternativas descartadas

- **Rechamar o Luna no recovery**: não determinístico, caro e quebra a
  correlação com `attempts`.
- **Guardar só o `PlanCandidate`**: perde `plan_hash`, `final_node_id` e os
  perfis efetivos, necessários para republicar o `PlanMeta`.
