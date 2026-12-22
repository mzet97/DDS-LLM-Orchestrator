# Traceability

| Prompt mestre | Artefato | Prova |
|---|---|---|
| §0/§14 M0 primeiro | AS_IS.md, RISK_REGISTER.md | workflow de 10 agentes, read-only |
| §1 sem treino/apagar | LEGACY_FREEZE_MANIFEST.json, LEGACY_LAYA_INVENTORY.md | hashes 2026-12-08; git status só com adições |
| §2 Q12/POLICY_V7 | contract.rs, policy.rs, schema.rs | digest pin verde; ADR-002 |
| §3 arquitetura | design.md; módulos contract/policy/schema/provider/router/audit/config/dds | cargo build DDS verde |
| §4 OpenAI | provider/openai.rs | docs oficiais em AS_IS.md §OpenAI; fake-server |
| §5 isolamento legado | MIGRATION_MATRIX.md, ROLLBACK.md | strangler; rollback por config |
| §6 port POLICY_V7 | policy.rs (10 invariantes, renderer) | testes policy:: |
| §7 resiliência/observ. | router.rs, audit.rs, wire::reason | testes router::; audit sem segredo |
| §8 testes sem pagar | tests.md | 39 testes, custo zero |
| §9 A1 Pareto | eval.rs | harness pronto; gold PENDENTE |
| §10 EXP1–EXP4 | nenhuma alteração | crates dos experimentos intocadas |
| §11 marcos | tasks.md, DECISION.json | M7–M10 bloqueados/pendentes explícitos |
| §12 aceite | REPORT.md | decisão BLOCKED_WITH_IMPLEMENTED_CANDIDATE |
| §13 relatório | REPORT.md | formato curto com provas |
