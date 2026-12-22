# M8 — Cobertura de observabilidade, custos e segurança

Data: 2026-12-08. Escopo: verificar o que o M8 pede contra o que o caminho
ativo **realmente** emite, e registrar o que falta. Nenhuma alteração de
contrato.

## 1. Correlação

| Campo | Onde é produzido | Como correlacionar |
|---|---|---|
| `workflow_id` / `node_id` | engine: `Workflow.Plan`/`Workflow.State` v1, `Workflow.PlanMeta` v2, journal | `Workflow.State.nodes[].task_id` liga nó ↔ task |
| `task_id` | `Task.task_id` (`laya1-…`, determinístico por workflow/revisão/nó/tentativa) | chave em `TaskOutput` e na Task |
| `request_id` | agente: `InferRequest.request_id` (== `task_id` por contrato) | `CloudTelemetry` + `LLM.*` legados |
| `generation_id` | provedor: `CloudTelemetry.generation_id` (inferência) e `planner_calls.generation_id` (planner) | permite `/api/v1/generation?id=…` se autorizado |
| `model_resolved` | `CloudTelemetry.model_resolved` (alias móvel pode diferir do pedido) | `PlanMeta`/`ExecutionPlan` trazem o pedido |

## 2. Métricas

| Métrica | Fonte | Status |
|---|---|---|
| Tempo de planejamento | `planner_calls.latency_ms` (journal) | PASS (fechado nesta rodada) |
| Custo do planejamento | `planner_calls.cost_microusd` (`None` = desconhecido) | PASS (fechado nesta rodada) |
| RTT cloud (inferência) | `CloudTelemetry.total_ms` | PASS |
| TTFT | `CloudTelemetry.ttft_ms` | PASS |
| ITL (inter-token latency) | `CloudTelemetry.itl_max_us` / `itl_mean_us` (microssegundos entre chunks consecutivos) | PASS (fechado em 2026-12-09) |
| Tokens e custo da inferência | `CloudTelemetry.{prompt,completion}_tokens`, `cost_microusd` | PASS |
| Execução por nó / total | `Workflow.State` (`started_at_ns`/`completed_at_ns` por nó, `created/updated` do workflow) | PASS (B3.6) |
| Espera DDS / transporte / fila do agente | campos `t_*` da `Task` (contrato) | PASS com escopo declarado — `t_agent_queue_ns` e `t_inference_ns` são preenchidos pelo agente (janelas locais ao processo); os quatro de transporte/serialização ficam de fora **por design** (cruzam processos; o protocolo de medição os deriva por diferença a partir do total observado no cliente). Auditado em 2026-12-09 com asserções no `cloud_e2e` |
| Custo total por workflow | — | **PENDENTE** (não agregado; hoje é por chamada) |
| Falhas | `CloudTelemetry.failure`, `Workflow.State.reason_code`, erros tipados do gateway | PASS |

## 3. Segurança de log

- O evento estruturado de inferência usa **allowlist** de campos
  (`request_id`, `generation_id`, `model_resolved`, tokens, custo, TTFT,
  RTT, chunks, falha) — sem chave, sem header, sem prompt e sem conteúdo.
- A chave vem só do ambiente/`.env`; erros do cliente passam por `redact`.
- `cost_microusd` ausente é `None` (desconhecido) — nunca zero.

## 4. Evidência

- `evidence/OBSERVABILITY_TRACE_EXAMPLE.jsonl` — uma linha gerada por
  **execução real** do `CloudEngine` contra um servidor SSE em loopback
  (zero rede externa, zero inferência paga), com `WRITE_TRACE_EXAMPLE=1`.
- Testes: `agent::engine_cloud::tests::telemetry_captures_generation_usage_and_latency`,
  `itl_is_measured_between_consecutive_chunks`,
  `stream_fallback_to_another_model_is_rejected`;
  `agent/tests/cloud_e2e.rs` (auditoria dos campos `t_*` no DONE, com DDS real
  e OpenRouter mockado);
  `openrouter`: `sse_reports_usage_and_settles_the_real_cost`,
  `sse_without_usage_charges_the_reservation`,
  `sse_fallback_to_another_model_is_forbidden`;
  `workflow_engine`: `planner_call_is_recorded_once_per_plan_revision`;
  `frontier-runtime`: `planner_call_telemetry_is_recorded`.

## 5. Defeitos corrigidos nesta rodada

1. **Reserva de orçamento vazava no streaming** — `BudgetSettle` era
   descartado sem efeito: a reserva nunca era fechada. Agora `ChatStream`
   fecha a reserva no drop, com o custo real quando o stream reporta
   `usage.cost` e com a reserva integral quando o custo é desconhecido.
2. **Streaming não recebia `usage`/`generation id`** — o pedido passou a
   incluir `stream_options.include_usage` e o parser expõe `id`/`usage`
   por chunk.
3. **Streaming não verificava fallback de modelo** — o `chat` não-streaming
   já barrava; o stream agora também barra (exceção: alias móvel com til).
4. **Telemetria do planner não era persistida** — `planner_calls` ganhou
   `latency_ms`, `cost_microusd` e `generation_id` (com migração
   best-effort para bancos antigos).

## 6. Pendências

- **Agregação de custo por workflow** (hoje o custo é por chamada). O custo
  real da inferência é medido no agente (`CloudTelemetry.cost_microusd`) e o
  engine só conhece a reserva por tentativa; **não há campo de custo no
  contrato** (`Task`/`TaskOutput`), então agregar por workflow exige mudança de
  contrato — decisão, não implementação silenciosa. Enquanto isso, o custo por
  workflow é reconstituível por `request_id` (`task_id#retry`) a partir dos
  eventos de telemetria do agente.
- `/api/v1/generation` só se necessário e autorizado (não usado).

## 7. Fechado em 2026-12-09

1. **ITL por chunk** — `CloudTelemetry.itl_max_us` / `itl_mean_us` (microssegundos
   entre chunks consecutivos; 0 com menos de dois chunks), no evento estruturado
   e na telemetria; teste com servidor SSE que espaça os deltas.
2. **Auditoria dos campos `t_*`** — o agente preenche `t_agent_queue_ns` e
   `t_inference_ns`; `t_serialization_ns`, `t_transport_send_ns`,
   `t_transport_return_ns` e `t_deserialization_ns` permanecem zerados por
   design (cruzam processos). Verificado por asserção no `cloud_e2e` (DDS real,
   OpenRouter mockado).
