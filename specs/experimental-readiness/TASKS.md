# TASKS

## M0 — Auditoria
- [x] Matriz AS-IS × TO-BE por componente
- [x] Mapa de testes (gate Linux 1505 testes, 46 seções)
- [x] Limitações confirmadas (idlc ausente, Windows NASM, O-4b, CI)

## M1 — SDD
- [x] README, SPEC, REQUIREMENTS, ARCHITECTURE, CONTRACTS
- [x] TOKEN_POLICY, CLOUD_BUDGET_POLICY, PARITY_REQUIREMENTS
- [x] FAILURE_MODEL, QOS_EVALUATION, EXPERIMENTAL_PROTOCOL
- [x] STATISTICAL_ANALYSIS_PLAN, DATA_MANAGEMENT_PLAN, SECURITY_REQUIREMENTS
- [x] BENCHMARK_ADAPTERS, ACCEPTANCE_CRITERIA, TRACEABILITY_MATRIX
- [x] IMPLEMENTATION_PLAN, TASKS, RUNBOOK, gates.json
- [ ] LITERATURE_VERIFICATION, BENCHMARK_SELECTION, BENCHMARK_INTEGRATION_MATRIX (em andamento)

## M2 — Modelos e tokens
- [x] Campos de limite em `AdminPolicy` + `policy_revision`
- [x] Teto por nó explícito no compilador v2 (fim da derivação)
- [x] Perfis de geração
- [x] Cálculo do limite efetivo + recusa quando os braços divergem (limite efetivo; a recusa entre braços é do harness, M5/M7)
- [x] Descoberta de capacidades (endpoints públicos) + snapshot
- [x] Lockfile experimental com hash e revisão
- [x] Testes de política, compilador e perfis

## M3 — Controle financeiro
- [x] Ledger SQLite (esquema, migração, abertura)
- [x] Reserva atômica + invariante
- [x] Reconciliação e custos desconhecidos
- [x] Fail-closed
- [x] Perfis `development/smoke/pilot/confirmatory` (autorização por perfil no ledger; sem autorização o perfil não reserva)
- [~] Sub-reservas para planner e agente (ponte `Budget::with_ledger` pronta; falta ligar ao CLI do agente e do `luna-run`)
- [ ] Estimador com cenários
- [x] Testes de ledger, reserva, reconciliação e fail-closed

## M4 — Streaming e resiliência
- [x] Auditoria de `ResourceLimits`/histórico (TaskOutput KeepLast(64) estrutural + cache 8192/chave)
- [x] Estimativa de memória (relatório; limite por workflow ainda não implementado)
- [ ] Backpressure e limites por workflow/globais (fila bounded existe; limites de memória não)
- [x] Testes 1K–128K, >8 192 chunks, integridade, cancelamento, reinício
- [ ] Observador instrumentado do O-4b
- [ ] Teste de regressão do O-4b **ou** bloqueio documentado (bloqueio documentado; causa raiz aberta)

## M5 — Paridade
- [ ] Representação canônica (Python + espelho Rust)
- [ ] Hash das requisições enviadas por braço
- [ ] Configuração comum e teste diferencial
- [ ] Subgates G19.a e G19.b

## M6 — Benchmarks
- [x] Verificação bibliográfica dos 8 candidatos
- [x] Auditoria técnica e proveniência
- [ ] Seleção e adaptadores com dry-run offline (seleção recomendada documentada; adaptadores não implementados; licenças pendentes — ER18 BLOCKED)

## M7 — Harness
- [ ] Perfis e manifestos
- [ ] `plan`, `validate`, `dry-run`, `run-offline`, `estimate`, `report`
- [ ] Retomada e cancelamento seguro
- [ ] Integração com o ledger

## M8 — Validação final
- [ ] `ws_test.sh` verde
- [ ] `gates.json` ER01–ER28 preenchido
- [ ] Relatórios finais e `REMAINING_BLOCKERS.md`
