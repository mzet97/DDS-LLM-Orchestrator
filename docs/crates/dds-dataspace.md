# `dds-dataspace` — camada DDS de coordenação (`cyclonedds =3.2.0`)

> Crate: `src/rust/crates/dds-dataspace/` · Substitui `src/orchestrator/dds_backend/` (Python, ~3,4k LOC) ·
> Pinado em `cyclonedds = "=3.2.0"` (`cyclonedds-rust-sys = "=1.2.3"`).

## Propósito

Implementar o plano de dados DDS em Rust com 1 participante por componente, os **19 tópicos canônicos** (mais tópicos opt-in `workflow_v1`/`v2`/`v3`), readers/writers tipados, `SharedWaitSet` sem busy-spin, caches concorrentes `DashMap` + `ahash`, loans zero-copy (`write_output_loan`) e limpeza explícita do histórico WHC (`dispose`/`unregister_instance`).

| Gargalo legado / Fase 914 | Solução implementada |
|---|---|
| Poll loop 20 ms + busy-spin (63% CPU) | `SharedWaitSet` dirigido a eventos (**0,000% CPU idle** em `--release`) |
| Barreira de 2.048 instâncias + RSS crescente | `TopicCaches` com eviction/TTL + GC WHC (`dispose`/`unregister_instance` — Fase 916) |
| Alocação por amostra no hot path | Loans zero-copy (`write_output_loan` + `Loan::last` da `cyclonedds 3.2.0`) |
| Thread única de escrita | `WriterPool` MPMC (`crossbeam-channel`) com `submit_with_ack` |
| Lock global de cache | `DashMap` sharded com `ahash` + tipos imutáveis (`Arc<Task>`) |
| Corrida estrutural de claim | `Ownership::Exclusive` + pool de 64 writers roteados por `fnv1a64(task_id)` + `read_task_mesh` |

## API Pública (`DataSpaceApi` e Espaços de Workflow)

- **`DataSpaceApi`:** famílias `write_*`/`read_*`/`subscribe_*` para os 19 tópicos canônicos (`Tasks`, `AgentRegistry`, `TaskOutput`, `SystemMetrics`, `ServerStatus`, `LLM.InferenceRequest/Result/Error`, `Context.Snapshot/Update`, `ToolCall.Request`, `Security.PolicySnapshot/Update`, `Execution.Trace`, `QoS.*`, `Studio.NodePresence`) + `shutdown`.
- **Sem write-through:** `TopicCaches` reflete a visão do mesh; confirmação de ownership usa sempre `read_task_mesh` / `read_tool_call_mesh` (RHC arbitrado).
- **Expiração e proteção de dono vivo (Fase 914 T03/T04):** transições `PENDING → FAILED(DEADLINE_EXCEEDED)` sem finais fantasmas e sem sobrescrever dono vivo.
- **`WorkflowSpaceApi` / `V2` / `V3`:** traits para os tópicos opt-in de planejamento DAG (`Workflow.Intent`, `Routing.Decision`, `Agent.Capabilities`, `Workflow.Plan`, `Workflow.State`, `Workflow.Request`, `Workflow.PlanMeta`, `Workflow.Approval`, `Workflow.TierDirective`, `Workflow.NodeTiers`).
- **`InMemoryDataSpace`:** implementação em memória para testes unitários, ablação `EXP1a` e validação A/B de contrato.

## QoS por Tópico (Resumo)

- `Tasks`: `Reliable` + `TransientLocal` + `KeepLast(50)` + `Ownership::Exclusive` + liveliness 10 s + `transport_priority = 8` (com `dispose`/`unregister_instance` em terminais).
- `TaskOutput`: `Reliable` + `KeepLast(64)` + deadline 10 s.
- `AgentRegistry` & `Studio.NodePresence`: `Reliable` + `TransientLocal` + `KeepLast(1)` + `Ownership::Shared` + `ManualByTopic` 10 s.
- `LLM.InferenceResult`: `Reliable` + `TransientLocal` + `KeepLast(256)` + `durability_service` (e suporte `KeepLast(128) + Volatile` no gateway).
- `Security.PolicySnapshot/Update`: `Reliable` + `TransientLocal` + `KeepLast(1)` + `Ownership::Exclusive` + `transport_priority = 9`.
- `SystemMetrics` / `ServerStatus`: `BestEffort` + `Volatile` + `KeepLast(1)`.

## Testes e Benchmarks

```bash
cargo test -p dds-dataspace                                                # mock + unit
CYCLONEDDS_STATIC=1 cargo test -p dds-dataspace --features dds -- --test-threads=1
CYCLONEDDS_STATIC=1 cargo test -p dds-dataspace --features dds,security --test security_smoke -- --test-threads=1
cargo bench -p dds-dataspace --bench cache_hasher
```

Validado com ThreadSanitizer (0 data races), AddressSanitizer (0 leaks/UAF) e Miri (código pure-Rust).

## Limites

- Sem `--features dds`, `DataSpace` compila como stub; código genérico deve usar `InMemoryDataSpace`.
- Em SMB/CIFS, use sempre `CYCLONEDDS_STATIC=1` e `CARGO_TARGET_DIR` em disco local.
- Ajuste a quente via `apply_tasks_knobs` suporta `transport_priority` e `ownership_strength` (`latency_budget` permanece não suportado pelo CycloneDDS upstream).
