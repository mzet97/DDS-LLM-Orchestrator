# Requirements — Frontier Rust Decision Router

| ID | Requisito | Prova |
|---|---|---|
| REQ-FR-001 | Binário sem Python no processo/startup | `cargo tree -p decision-router` (sem bindings Python); bin sobe offline |
| REQ-FR-002 | Q12 v2 com 12 eixos individuais, complexity 1..3, urgency 0..2 | `contract.rs` + testes `contract::` |
| REQ-FR-003 | Structured Outputs estritos, schema objeto | `schema.rs` + corpo do request em `openai.rs` |
| REQ-FR-004 | Mapeamento determinístico aceite pelo validador real | ADR-001 + `wire::tests` contra `workflow_engine::validate` |
| REQ-FR-005 | Fail-closed com DS_ERROR tipado / abstenção | `router.rs` + testes de timeout/revisão/expirada |
| REQ-FR-006 | payload_hash documental paritário com Python | ADR-004 + vetor golden `decision-full` |
| REQ-FR-007 | questions_digest(2) = pin 3f8d…ad35a | `policy::tests::questions_digest_v2_matches_pin` |
| REQ-FR-008 | shadow default; active exige calibration dos dois lados | ADR-003 + `config::tests` |
| REQ-FR-009 | Segredo só via ambiente; audit com prompt_hash | `openai.rs` (redact) + `audit::tests` |
| REQ-FR-010 | Custo configurável, teto, USD/1000 do audit | `PriceTable` + `audit` + teste budget |
| REQ-FR-011 | Pago só com --allow-paid-api + chave + orçamento | `config::tests::openai_without_allow_paid_is_rejected` |
| REQ-FR-012 | Legado intacto; rollback por config | LEGACY_*; git status inalterado fora de adições |
| REQ-FR-013 | DDS pelos tipos existentes, zero IDL nova | `dds.rs` + loopback `tests/dds_loopback.rs` |
| REQ-FR-014 | EXP1–EXP4 sem API externa | Nenhum caminho dos experimentos importa esta crate |

Invariantes POLICY_V7: as 10 checagens de `verify_policy_q12_invariants`
portadas em `policy::verify_invariants`, assertadas no boot do binário.
Warnings (LOW_COST × urgency 2 etc.) registam, não bloqueiam.
