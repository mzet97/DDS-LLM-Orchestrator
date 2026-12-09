# Tasks (SDD) — estado em 2026-12-08

- [x] M0 inventário/baseline (AS_IS.md, RISK_REGISTER.md) — workflow de auditoria, sem edição
- [x] M1 freeze lógico do legado (LEGACY_FREEZE_MANIFEST.json, LEGACY_LAYA_INVENTORY.md, MIGRATION_MATRIX.md) — sem mover/apagar; tag git pendente de saneamento da árvore pelo autor
- [x] M2 SDD/ADR (spec/requirements/design + ADR-001..004) — zero mudança de IDL
- [x] M3 POLICY_V7 Rust (policy.rs; digest pin + 10 invariantes verdes)
- [x] M4 cliente OpenAI (provider/openai.rs; mocks HTTP locais; erros tipados)
- [x] M5 integração DDS (wire/router/dds; loopback real domínio 229 verde)
- [x] M6 build/CI local (fmt/clippy/test offline + DDS; ver REPORT.md)
- [ ] M7 cutover — BLOQUEADO: aprovação do orientador + A1 adjudicado + orçamento de API
- [ ] M8 A1 Pareto — harness pronto (`eval.rs`); gold humano PENDENTE (não inventado)
- [ ] M9 release — aguardando M7; esta entrega é candidata não promovida
- [ ] M10 tese (O-4b, EXP1–EXP4) — fora desta crate; registrado no REPORT como caminho crítico
