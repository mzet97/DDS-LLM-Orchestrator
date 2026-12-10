# EXPERIMENTAL_READINESS_REPORT — 2026-12-09

## 1. Estado inicial identificado

Branch `candidate/cloud-only-2026-12` @ `43beef3`: 25 crates, 19 tópicos
DataSpace + 11 Workflow, gate Linux com 1 505 testes (46 seções, 0 falhas),
gates 22 PASS / 0 FAIL / 2 BLOCKED (G19, G20). Piloto cloud 4 com os três
braços em 8/8, **mas** com teto de tokens assimétrico (526 × 512), orçamento
sem controle global, streaming sem validação de respostas extensas e paridade
apenas registrada (não testada).

## 2. Estado final

| Dimensão | Estado |
|---|---|
| Gasto autorizado / realizado | **US$ 0 / US$ 0**; nenhuma chamada paga |
| Inferência paga | desabilitada (`live_requests_enabled = false`) |
| Campanha confirmatória | **não iniciada** |
| Gates ER01–ER28 | **21 PASS, 0 FAIL, 3 BLOCKED, 4 NOT_RUN** |
| G19 / G20 | permanecem **BLOCKED** (subgates offline fechados) |
| Marcos | M0, M1, M2, M3, M5, M6 (parcial), M7 concluídos; M4 parcial; M8 em fechamento |

## 3. Correções implementadas

1. **Política de tokens** (M2): limites independentes + `policy_revision`;
   compilador usa teto explícito por nó e **rejeita** quando não cabe no
   agregado; perfis de geração; limite efetivo com recusa em vez de zero;
   `--node-max-tokens` e `--generation-profile` no `luna-run`.
2. **Descoberta de capacidades e lockfile** (M2): contrato real dos endpoints
   públicos verificado; snapshot com 475 modelos e 151 endpoints; lockfile com
   hash verificado em teste.
3. **Ledger financeiro** (M3): SQLite transacional por campanha, micro-USD
   inteiros, reserva atômica com invariante, custo desconhecido sem virar zero,
   fail-closed, sobrevivência a reinício; ponte `Budget::with_ledger`.
4. **Streaming** (M4): 9 testes de volume (1K–128K) e integridade; auditoria de
   `KeepLast(64)` × cache 8 192; limite duro documentado.
5. **Paridade** (M5): representação canônica com hash, validação estrutural e
   teste diferencial entre braços com controle negativo.
6. **Harness** (M7): CLI offline com plan/validate/dry-run/run-offline/
   estimate/report; recusa de `--allow-paid-api` e de perfis não autorizados.

## 4. Arquivos modificados (principais)

`crates/luna-planner/src/{token_policy.rs,request.rs,compiler_v2.rs,lib.rs}`,
`crates/luna-planner/tests/compiler_v2.rs`,
`crates/frontier-runtime/src/{lib.rs,bin/luna_run.rs}`,
`crates/openrouter/{Cargo.toml,src/{discovery.rs,ledger.rs,client.rs,lib.rs}}`,
`crates/openrouter/tests/{experimental_lock.rs,ledger_budget.rs}`,
`crates/workflow-engine/tests/streaming_resilience.rs`,
`crates/dds-dataspace/tests/cache.rs`,
`baselines/py/baselines/{canonical.py,cli.py}`,
`baselines/py/tests/test_parity_canonical.py`,
`specs/experimental-readiness/**` (24 arquivos + evidências).

## 5. Decisões arquiteturais

- Tokens na política/adaptador com migração versionada; **sem** mudança de IDL
  (`idlc` ausente no host Windows).
- Ledger SQLite single-host + reservas hierárquicas para multi-host.
- Harness único (evolução do `driver.py`), sem segundo harness.
- Especificações referenciando `frontier-dag-luna` e `880-campanha`, sem
  duplicar nem renumerar experimentos.

## 6. Benchmarks e referências

- Verificação bibliográfica dos 8 candidatos em fonte primária
  (`LITERATURE_VERIFICATION.md`); REALM-Bench e Open Agent Specification já
  constavam do levantamento anterior.
- Auditoria técnica e proveniência (`BENCHMARK_SELECTION.md`,
  `BENCHMARK_INTEGRATION_MATRIX.md`).
- **Nenhum adaptador implementado**; licenças pendentes (ER18 BLOCKED).

## 7. Testes

- Executados e aprovados: `luna-planner` (123), `openrouter` (33 lib + 19
  mock + 1 lockfile + 5 ledger), `workflow-engine` (streaming, 9),
  `dds-dataspace` (cache, 10), `frontier-runtime` (26), paridade Python (7),
  CLI offline.
- Reprovados: nenhum.
- Bloqueados: `orchestrator-studio` e `studio-ssh` no Windows
  (`aws-lc-sys`/NASM) — ambiente.
- Gate completo do workspace: ver `OFFLINE_TEST_REPORT.md`.

## 8. G19, G20 e O-4b

- **G19**: subgates offline (configuração e funcional com fixtures) fechados;
  inferência real e campanha confirmatória **não autorizadas** → permanece BLOCKED.
- **G20**: aprovação do orientador e margens TOST pendentes → permanece BLOCKED.
- **O-4b**: causa raiz demonstrada (duas causas) e republisher isolado com
  vermelho → verde (`republish_isolated`); seguem abertos o requeue **sem
  ownership** (strength 10) e a regressão da task travada. Ver
  `O4B_ROOT_CAUSE_REPORT.md` e `O4B_REGRESSION_EVIDENCE.md`.

## 9. Financeiro

Ver `CLOUD_BUDGET_REPORT.md`: saldo conhecido US$ 10 (não é autorização), gasto
autorizado e realizado US$ 0, zero chamadas pagas, teto futuro US$ 200.

## 10. Pendências

Ver `REMAINING_BLOCKERS.md`: 9 decisões do autor, 8 itens técnicos, 3 itens
manuais.

## 11. Comandos para iniciar a campanha no futuro

Ver `CONFIRMATORY_CAMPAIGN_RUNBOOK.md` — **nenhum** pode ser executado agora.

## 12. Commits

`a62d9ff` (M0+M1), `ff301bf`+`2e35c7f` (M2), `2fb2c12` (M3+M6),
`f9a1858` (M4), `ecab5dd` (M5+M7) e o commit de fechamento de M8.

## 13. Estado final

```text
IMPLEMENTATION_READY
OFFLINE_VALIDATED
BENCHMARKS_PREPARED (verificação e proveniência; adaptadores pendentes)
CLOUD_EXECUTION_DISABLED
PAID_CAMPAIGN_NOT_STARTED
AWAITING_AUTHOR_AUTHORIZATION
```

Esses rótulos **não** substituem os gates: ER14, ER16 e ER18 estão BLOCKED e
cinco gates permanecem NOT_RUN.
