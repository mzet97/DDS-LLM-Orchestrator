# TRACEABILITY_MATRIX

| Requisito | Gate | Teste | Evidência | Estado |
|---|---|---|---|---|
| REQ-ARCH-001..004 | ER01, ER02 | suítes `agent`/`frontier-runtime`; revisão | `README_CLOUD_ONLY.md` | ATENDIDO |
| REQ-BUDGET-001,003,004 | ER27 | teste fail-closed do `openrouter` | catálogo + `client.rs:383` | ATENDIDO |
| REQ-BUDGET-002,005 | ER08, ER09, ER12 | testes do ledger e do estimador | `CLOUD_BUDGET_POLICY.md` | PARCIAL/AUSENTE |
| REQ-MODEL-001 | ER04 | teste com resposta fixa | `TOKEN_POLICY.md` | AUSENTE |
| REQ-MODEL-002 | ER05 | teste de hash/revisão | `catalog.rs:232` | PARCIAL |
| REQ-TOKEN-001..004 | ER06 | testes de política e compilador | `compiler_v2.rs:253-255` | AUSENTE |
| REQ-TOKEN-005 | ER07 | teste diferencial | `PARITY_REPORT.md` | PARCIAL |
| REQ-FINOPS-001..005 | ER08..ER12 | testes do ledger, reserva, reconciliação, fail-closed, estimador | `CLOUD_BUDGET_POLICY.md` | PARCIAL/AUSENTE |
| REQ-STREAM-001..004 | ER13, ER14, ER15 | fixtures 1K–128K, >8 192 chunks, integridade | `STREAMING_VALIDATION_REPORT.md` | PARCIAL/AUSENTE |
| REQ-PARITY-001..005 | ER07, G19.a/b | teste de hash canônico; diferencial | `evidence/PARITY_*` | PARCIAL |
| REQ-LIT-001..002 | ER17 | — | `LITERATURE_VERIFICATION.md` | EM_ANDAMENTO |
| REQ-BENCH-001..002 | ER18, ER19 | dry-run por adaptador | `BENCHMARK_*` | EM_ANDAMENTO |
| REQ-HARNESS-001 | ER20 | CLI offline | `RUNBOOK.md` | AUSENTE |
| REQ-TELEM-001, REQ-REPRO-001 | ER21, ER22 | schema + manifesto | `DATA_MANAGEMENT_PLAN.md` | PARCIAL |
| REQ-STAT-001 | ER24 | scripts parametrizados | `STATISTICAL_ANALYSIS_PLAN.md` | PARCIAL |
| REQ-SEC-001 | ER25, ER27 | auditoria + regressão | `SECURITY_REQUIREMENTS.md` | PARCIAL |
| REQ-O4B-001 | ER16 | teste de regressão | `specs/905-otimizacao/o4b/` | PARCIAL |
