# ACCEPTANCE_CRITERIA

Estados permitidos: `PASS`, `FAIL`, `BLOCKED`, `NOT_RUN`.
**Nenhum gate é marcado PASS sem evidência.** G19 e G20 não podem ser
convertidos em PASS artificialmente.

| Gate | Critério | Validação offline |
|---|---|---|
| ER01 | Caminho cloud-only preservado | inspeção + testes; nenhum modelo local no caminho ativo |
| ER02 | Pipeline DDS em Rust | `cargo tree` sem Python no caminho; binários Rust |
| ER03 | Catálogo validado | testes do catálogo |
| ER04 | Descoberta de capacidades | teste com resposta fixa (sem rede paga) + snapshot versionado |
| ER05 | Lockfile experimental | hash do catálogo, revisão, modelos resolvidos |
| ER06 | Limites de tokens independentes | testes de política e compilador |
| ER07 | Paridade offline de parâmetros | teste diferencial dos três braços com fixture |
| ER08 | Ledger financeiro global | testes do ledger (concorrência, reinício) |
| ER09 | Reserva atômica | teste de invariante sob concorrência |
| ER10 | Reconciliação de custos | teste com custo conhecido, desconhecido e falha |
| ER11 | Bloqueio de chamadas não autorizadas | fail-closed sem `--allow-paid-api` e com ledger indisponível |
| ER12 | Estimador financeiro | dry-run com cenários otimista/esperado/conservador |
| ER13 | Streaming extenso validado offline | fixtures 1K–128K e >8 192 chunks |
| ER14 | Backpressure validado | teste de saturação e fila cheia |
| ER15 | Integridade de artefatos | duplicados, fora de ordem, buracos, final ausente |
| ER16 | O-4b corrigido **ou** bloqueio documentado | teste de regressão com causa raiz |
| ER17 | Benchmarks verificados bibliograficamente | `LITERATURE_VERIFICATION.md` com fonte primária |
| ER18 | Licenças verificadas | proveniência por benchmark |
| ER19 | Adaptadores funcionais offline | dry-run por adaptador |
| ER20 | Harness experimental preparado | CLI offline completo |
| ER21 | Manifestos reproduzíveis | manifesto gerado e validado |
| ER22 | Telemetria padronizada | schema + allowlist testados |
| ER23 | Falhas reproduzíveis offline | injeção de falhas sem provedor |
| ER24 | Infraestrutura estatística preparada | scripts parametrizados, margens vazias |
| ER25 | Testes de regressão aprovados | `ws_test.sh` verde + regressões específicas |
| ER26 | Runbook da campanha | `RUNBOOK.md` |
| ER27 | Nenhuma inferência paga não autorizada | `live_requests_enabled = false` + grep de `--allow-paid-api` |
| ER28 | Estado final documentado | `EXPERIMENTAL_READINESS_REPORT.md` + `REMAINING_BLOCKERS.md` |

## Estado final desejado

```text
IMPLEMENTATION_READY
OFFLINE_VALIDATED
BENCHMARKS_PREPARED
CLOUD_EXECUTION_DISABLED
PAID_CAMPAIGN_NOT_STARTED
AWAITING_AUTHOR_AUTHORIZATION
```

Esses rótulos **não** substituem o resultado real dos gates.
