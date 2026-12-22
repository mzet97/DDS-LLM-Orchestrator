# MIGRATION_MATRIX — strangler antes → depois (F0)

| Capacidade | Antes (fase 900) | Depois (Frontier DAG) | Mudança de contrato |
|---|---|---|---|
| Entrada do usuário | `Workflow.Intent` com `prompt` livre | `WorkflowRequest v1` (tags + diretivas) + `Workflow.Intent` projetado | **novo** tópico `Workflow.Request` |
| Escolha de QoS | modelo (Laya/Q12) publica `RoutingDecision.qos_profile` | tag `#qos` → decisão determinística one-hot | sem mudança de IDL |
| Capabilities na admissão | `capability_probabilities` do modelo | vazio na admissão; capabilities por nó no plano | catálogo **rev 2** |
| Plano | `DirectTemplatePlanner` / `LlmHttpPlanner` | `luna-planner` (`PlannerBackend`) | `PlanRequest` aditivo |
| Validação de DAG | `dag::validate_candidate` | **mesma** autoridade | nenhuma |
| Publicação do plano | `Workflow.Plan` v1 | `Workflow.Plan` v1 + `Workflow.PlanMeta` v2 | **novo** tópico |
| Aprovação | inexistente | journal + `Workflow.Approval` | **novo** tópico |
| Execução | Task `laya1-` com `prompt_template` | idem + `input_refs` resolvidos + `EffectiveQos` aplicado + teto de paralelismo | Task v4 inalterada |
| Saídas | primeira saída declarada | todas as saídas declaradas, validadas | sem mudança de IDL |
| Resultado | `Workflow.State` | `Workflow.State` + `Workflow.Result` | **novo** tópico |
| Recuperação | replaneja | reidrata plano persistido | nova tabela `plans` |
| Custo do planner | não contabilizado | reserva + teto em micro-USD | nova tabela `planner_calls` |

## Ordem de strangling

1. Tópicos v2 e `luna-planner` entram **em paralelo** ao caminho v1; nenhum
   leitor v1 é alterado.
2. `wf-run --planner luna` é opt-in; `direct` e `llm` continuam válidos.
3. Rollback é de configuração: parar de usar `--planner luna`. Planos
   persistidos permanecem legíveis.
4. O `decision-router` não é removido do workspace; sai do caminho de
   produção por decisão de arquitetura (ADR-01).
