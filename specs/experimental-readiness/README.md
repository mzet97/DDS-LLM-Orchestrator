# Prontidão experimental (cloud-only) — índice da especificação

**Criada em 2026-12-09.** Esta pasta é a especificação SDD da **preparação** da
infraestrutura experimental do DDS-LLM-Orchestrator. Ela **não** duplica a fonte
de verdade existente: referencia `specs/frontier-dag-luna/` (AS_IS, requirements,
tests, traceability, design, BENCHMARK_CLOUD_PROTOCOL, BASELINE_CLOUD_PARITY,
POLICY_COST_SECURITY_GATES, OBSERVABILITY_COVERAGE, RISK_REGISTER) e
`specs/880-campanha/` (definições vigentes de EXP0–EXP4, EXP1a/1b e EXP-C).

## Estado desta etapa

| Item | Valor |
|---|---|
| Gasto autorizado | **US$ 0** |
| Inferência paga | **desabilitada** (`live_requests_enabled = false`, sem `--allow-paid-api`) |
| Campanha confirmatória | **não iniciada** |
| G19 / G20 | permanecem **BLOCKED** |
| Branch | `candidate/cloud-only-2026-12` |

## Como ler

1. `SPEC.md` — escopo, fases A–D e modos A/B.
2. `REQUIREMENTS.md` — requisitos com ID, aceitação, dependências, testes, evidência e estado.
3. `ARCHITECTURE.md` — matriz AS-IS × TO-BE e arquitetura alvo.
4. `CONTRACTS.md` — representação canônica, migração de tokens e esquema do ledger.
5. `TOKEN_POLICY.md`, `CLOUD_BUDGET_POLICY.md`, `PARITY_REQUIREMENTS.md`, `FAILURE_MODEL.md`, `QOS_EVALUATION.md`.
6. `EXPERIMENTAL_PROTOCOL.md`, `STATISTICAL_ANALYSIS_PLAN.md`, `DATA_MANAGEMENT_PLAN.md`, `SECURITY_REQUIREMENTS.md`.
7. `BENCHMARK_SELECTION.md`, `LITERATURE_VERIFICATION.md`, `BENCHMARK_ADAPTERS.md`, `BENCHMARK_INTEGRATION_MATRIX.md`.
8. `ACCEPTANCE_CRITERIA.md` + `gates.json` (ER01–ER28).
9. `TRACEABILITY_MATRIX.md`, `IMPLEMENTATION_PLAN.md`, `TASKS.md`, `RUNBOOK.md`.
10. `evidence/` — evidências verificáveis produced nesta etapa.

## Regras não negociáveis (resumo)

Cloud-only; Rust-first; DDS preservado; sem fuzzy/FCM no caminho científico;
US$ 0 agora; sem `--allow-paid-api`; sem renumeração de experimentos; sem
operações destrutivas; sem force-push; sem tocar em `.tex` ou credenciais.
