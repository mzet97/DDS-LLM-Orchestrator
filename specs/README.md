# `specs/` — Spec-Driven Development do DDS-LLM-Orchestrator (Rust)

Índice dos dossiês SDD (`spec.md`, `plan.md`, `tasks.md`, `REPORT.md`) que governam a implementação, otimização e avaliação experimental do workspace Rust (`src/rust/`).

## Documentos Base
1. [`CONSTITUTION.md`](./CONSTITUTION.md) — regras não-negociáveis (precedência máxima).
2. [`CONTEXT.md`](./CONTEXT.md) — contrato DDS, tópicos, gargalos e hardware.
3. [`DISSERTACAO.md`](./DISSERTACAO.md) — arquitetura de referência da dissertação.
4. [`ROADMAP.md`](./ROADMAP.md) — fases e critérios de saída.
5. [`../AGENTS.md`](../AGENTS.md) — manual operacional do executor SDD.

## Índice de Fases

| Fase | Pasta | Escopo | Estado |
|---|---|---|---|
| 0a | [`000-dds-contract/`](./000-dds-contract/) | Contrato IDL + 19 tópicos + QoS | ✅ Concluída |
| 0b | [`010-interop-spike/`](./010-interop-spike/) | Interop wire + benchmark (ganho 58×–156×) | ✅ Concluída |
| 1 | [`100-agent/`](./100-agent/) | Agente Rust (`agent`) | ✅ Concluída |
| 2 | [`200-dds-dataspace/`](./200-dds-dataspace/) | `dds-dataspace` (`SharedWaitSet`, loans, `DashMap`) | ✅ Concluída |
| 3 | [`300-control-plane/`](./300-control-plane/) | `orchestrator`, `client`, `llm-gateway` | ✅ Concluída |
| 4 | [`400-baselines/`](./400-baselines/) | Paridade `qos-nfcm` + subsistemas (`policy-engine`, `context-store`, `mcp-gateway`, `observability`, `benchmarks`) | ✅ Concluída |
| 800–890 | `800..890-*` | `orchestrator-studio`, `studio-node`, `studio-core`, `studio-ssh` + 19º tópico `Studio.NodePresence` | ✅ Concluída |
| 900–908 | `900..908-*` | `workflow-engine`, `luna-planner`, `frontier-runtime`, `openrouter` M1, `control-panel`, baselines full-framework | ✅ Concluída (histórico congelado) |
| **914** | [`914-dds-e2-correcoes/`](./914-dds-e2-correcoes/) | Review Rust + `cyclonedds 3.2.0`, eliminação de busy-spin (`0,000%` CPU) e barreira 2048, `dds-bench` v2 | ✅ Concluída (PR #16) |
| **915–917** | [`915-dissertacao-experimentos/`](./915-dissertacao-experimentos/) | Campanha completa da dissertação (`EXT0`–`EXT4`, `EXP5` 870 runs `tc netem`, `EXP8` multi-host, Figs. 23–25), otimizações Fase 916 (HRW Fast-Confirm, `submit-daemon`, `DashMap`, WHC GC) e campanha cloud OpenRouter Fase 917 (`EXP10-B`, `EXP13-B`, `EXT2`, `EXP6-B`, US\$ 0,2466) | ✅ Concluída (PRs #17 e #18) |

## Regras de Imutabilidade

- Dossiês concluídos (`000`–`917`) preservam seus relatórios e evidências sem reescrita retroativa.
- Qualquer nova fase abre nova pasta `specs/NNN-<slug>/` seguindo o ciclo `spec.md → plan.md → tasks.md → REPORT.md`.
