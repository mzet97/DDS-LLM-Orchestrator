# design — arquitetura da entrega (F0)

## Visão geral

```text
usuário (texto + tags)
  → luna-planner::tags            (parser estrito do bloco ---)
  → luna-planner::request         (WorkflowRequest v1 + gate de política)
  → luna-submit                   (publica Workflow.Intent v1 + Routing.Decision
                                   determinística v1 + Workflow.Request v2)
  → wf-run (EngineRuntime)
      on_intent / on_decision     (validate → qos_mapper → journal.admit)
      planner = LunaPlannerAdapter
        → luna-planner::backend   (OpenAiLunaBackend / MockBackend)
        → luna-planner::compiler  (proposal → candidate → ExecutionPlan)
        → dag::validate_candidate (autoridade final)
      publish_plan (v1) + publish_plan_meta (v2) + publish_state (v1)
      gate de aprovação / plan_only
      tick_scheduler  (input_refs + EffectiveQos + max_parallelism)
      tick_watch_tasks (todas as saídas → artifacts)
  → Workflow.State (v1) + Workflow.Result (v2) + artefato final + auditoria
```

## Crates

| Crate | Estado | Papel |
|---|---|---|
| `frontier-openai` | nova | cliente Responses API compartilhado (extraído do `decision-router`) |
| `luna-planner` | nova | tags, request, prompt, backend, compiler, audit, catalog, `luna-submit` |
| `workflow-engine` | adaptada | catálogo v2, `PlanRequest` aditivo, journal, runtime, `wf-run` |
| `dds-contract` | adaptada | IDL v2 + fixtures + mocks + typenames |
| `dds-dataspace` | adaptada | `WorkflowSpaceV2Api` (trait separada) |
| `agent` | adaptada | catálogo por revisão no anúncio/barreira |
| `decision-router` | estacionada | passa a depender de `frontier-openai`; testes seguem verdes |

## Contratos

- **v1 intocado**: `Workflow.Intent`, `Routing.Decision`,
  `Agent.Capabilities`, `Workflow.Plan`, `Workflow.State`.
- **v2 novo** (módulo `dds_llm_workflow_v2`): `Workflow.Request`,
  `Workflow.PlanMeta`, `Workflow.Approval`, `Workflow.Result`.
- **JSON Schemas do pacote**: `workflow-request.v1`,
  `plan-proposal.v1`, `execution-plan.v1`, `workflow-result.v1` — os
  dois últimos são artefatos internos do Rust; `plan-proposal.v1` é a saída
  do modelo e a entrada do compilador.

## Fronteiras de autoridade

| Decisão | Autoridade |
|---|---|
| QoS | usuário (tag) + política admin no Rust |
| Decomposição em DAG | Luna (proposta) |
| Validação do DAG | `dag::validate_candidate` |
| Campos de execução (`max_tokens`, `priority`, `deadline`, attempts) | compilador Rust |
| Aprovação | operador + política |
| Publicação de Tasks | engine |
| Claim | agente, com barreira Plan+State+Task |

## Modos de operação

| Modo | Comportamento |
|---|---|
| `plan_only` | plano publicado, 0 Tasks |
| `external`/`always` | materialização segura até aprovação |
| shadow | sem `--calibration-pin`, a decisão é observada e nada é materializado |
| ativo | `--calibration-pin` casando + plano válido |

## Não-objetivos do MVP

Loops dinâmicos, agentes auto-criados, tools com efeitos colaterais (gate V10),
mini-sintaxe `@step`, backend local de planejamento, UI nova obrigatória,
extensão de `WorkflowStatus`/`ReasonCode` v1.
