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

## Remediação (SDD v2) — artefatos de 2026-12-09

Entrada para "o que falta": **`REMAINING_BLOCKERS.md`** (estado verificado de
cada bloqueio) e **`gates_fix.json`** (FIX01–FIX35: 20 PASS / 0 FAIL /
15 BLOCKED / 0 NOT_RUN).

| Documento | Conteúdo |
|---|---|
| `PROBLEMAS_REAIS_ATUALIZADO.md` | matriz de problemas do M0 + estado verificado pós-remediação |
| `O4B_ROOT_CAUSE_REPORT.md`, `O4B_REGRESSION_EVIDENCE.md` | causa raiz do O-4b (duas causas), regressão do republisher isolada com vermelho → verde, drain do outbox validado com kill real |
| `M6_ROBUSTNESS_REPORT.md` | timeouts distintos, lock do journal entre processos, telemetria sem writers no caminho cloud |
| `CI_SECURITY_REPORT.md` | `security.yml` por crate, política de workflow e o que não foi verificado |
| `STREAMING_VALIDATION_REPORT.md` | tetos de bytes, orçamento por workflow, persistência incremental, coalescência medida (200 → 5 chunks) |
| `PARITY_REPORT.md`, `ENDPOINT_LOCK_REPORT.md`, `TOKEN_POLICY_REPORT.md`, `CLOUD_BUDGET_REPORT.md` | paridade offline, lockfile de endpoints, política de tokens, orçamento |
| `BENCHMARK_LICENSES.md` | 71 artefatos com licença individualizada e fonte primária; bloqueios P1 (REALM-Bench, GAIA) |
| `CONFIRMATORY_CAMPAIGN_RUNBOOK.md` | runbook da campanha futura; seção 7 com a verificação offline e a correção de invocação |
| `tools/check_workflow_policy.py`, `tools/discover_models.py` | verificador equivalente da política de workflow (com controles negativos) e descoberta de capacidades |
| `evidence/harness_offline/` | plano (hash canônico) e estimativa do perfil confirmatory, gerados offline |

## Regras não negociáveis (resumo)

Cloud-only; Rust-first; DDS preservado; sem fuzzy/FCM no caminho científico;
US$ 0 agora; sem `--allow-paid-api`; sem renumeração de experimentos; sem
operações destrutivas; sem force-push; sem tocar em `.tex` ou credenciais.
