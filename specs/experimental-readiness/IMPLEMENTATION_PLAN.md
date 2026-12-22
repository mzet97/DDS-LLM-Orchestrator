# IMPLEMENTATION_PLAN

Execução incremental; **não** avançar ocultando falha de etapa anterior.

| Marco | Entregas | Critério de saída |
|---|---|---|
| **M0 — Auditoria** | matriz AS-IS × TO-BE (`ARCHITECTURE.md`), mapa de testes, limitações confirmadas | matriz publicada; nenhum item sem evidência |
| **M1 — SDD** | esta pasta completa | cada requisito com ID, aceitação, testes, evidência e estado |
| **M2 — Modelos e tokens** | descoberta de capacidades, lockfile, limites independentes, perfis, limite efetivo, paridade de parâmetros | testes offline verdes; lockfile com hash e revisão; nenhum limite implícito |
| **M3 — Controle financeiro** | ledger, reserva atômica, reconciliação, custos desconhecidos, fail-closed, perfis, estimador | invariante testada; ledger sobrevive a reinício; `development` com US$ 0 |
| **M4 — Streaming e resiliência** | auditoria de limites, backpressure, integridade, testes 1K–128K e de chunks, O-4b | testes de stream extenso verdes; O-4b corrigido **ou** bloqueio documentado |
| **M5 — Paridade** | representação canônica, contratos de prompt, configuração comum, testes diferenciais, subgates do G19 | subgates offline PASS; G19 global BLOCKED |
| **M6 — Benchmarks** | verificação bibliográfica, auditoria de código, seleção, adaptadores, workloads, dry-runs | proveniência e licença registradas; adaptadores validados offline; zero chamadas pagas |
| **M7 — Harness** | perfis, manifestos, coleta, planejamento, estimativas, relatórios, retomada, cancelamento seguro | `plan/validate/dry-run/run-offline/estimate/report` offline |
| **M8 — Validação final offline** | testes, regressão, integração DDS, segurança, evidências, documentação | `gates.json` com ER01–ER28 preenchidos |

## Ordem sugerida dentro de cada marco

1. Especificação e critério de aceitação (M1) antes do código.
2. Teste primeiro (TDD), depois implementação mínima.
3. `cargo fmt` + `clippy -D warnings` + testes da crate afetada.
4. Evidência em `evidence/` e atualização de `gates.json`.
5. Commit incremental na branch `candidate/cloud-only-2026-12`.

## Decisões em aberto

1. `security.yml` × gates por crate (investigar raiz; emenda só com aprovação).
2. Tokens no wire ou só na política (hoje: política, por falta de `idlc`).
3. Ledger multi-host (hierarquia vs serviço central).
4. Seleção final de benchmarks (autor + orientador).
5. Margens TOST e aprovação metodológica (G20).
6. O-4b pode terminar em bloqueio documentado.
