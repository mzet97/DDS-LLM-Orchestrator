# OFFLINE_TEST_REPORT — 2026-12-09

## 1. Testes executados nesta etapa (todos gratuitos, sem inferência)

| Alvo | Comando | Resultado |
|---|---|---|
| Política de tokens | `cargo test -p luna-planner` | **123 verdes** (88 lib + 21 compilador v1 + 10 compilador v2 + 4 fixtures) |
| Descoberta + ledger + Budget | `cargo test -p openrouter` | **58 verdes** (33 lib, 19 mock_server, 1 lockfile, 5 ledger_budget) |
| Streaming extenso | `cargo test -p workflow-engine --features dds --test streaming_resilience` | **9 verdes** |
| Cache de chunks | `cargo test -p dds-dataspace --test cache` | **10 verdes** |
| Runtime de fronteira | `cargo test -p frontier-runtime --features dds` | **26 verdes** |
| Paridade (Python) | `python -m unittest tests.test_parity_canonical` | **7 verdes** |
| Harness (Python) | `python -m baselines.cli plan/validate/dry-run/estimate/report` | **OK** (sem execução paga) |
| Formatação | `cargo fmt --all -- --check` | limpo |
| Lint | `cargo clippy -p openrouter -p luna-planner -p frontier-runtime --all-targets --features dds -- -D warnings` | limpo |

## 2. Gate do workspace

- **Linux (VM .63, 2026-12-09, antes desta etapa):** 46 seções, 1 505 testes,
  `WS_TEST_FAIL=0`, `WS_TEST_ENV_BLOCKED=0` —
  `evidence/WS_TEST_LINUX_2026-12-09.log`.
- **Windows (host local, após as mudanças desta etapa):** gate completo
  (`tools/ws_test.ps1`) com **`WS_TEST_FAIL=0`** e
  **`WS_TEST_ENV_BLOCKED=3`** (saída 2). Os 3 bloqueios são
  `orchestrator-studio` (default e dds) e `studio-ssh`, todos por
  `aws-lc-sys`/NASM — ambiente, fora do caminho ativo. As suítes alteradas
  nesta etapa aparecem verdes no log (`workflow-engine (dds)` com os 9 testes
  de streaming, `openrouter`, `luna-planner`, `dds-dataspace`).

## 3. Testes reprovados

Nenhum.

## 4. Testes bloqueados

`orchestrator-studio` (default e dds) e `studio-ssh` no Windows, por
`aws-lc-sys`/NASM — bloqueio de ambiente, fora do caminho ativo.

## 5. O que **não** foi executado

- Nenhum teste com inferência real (nenhuma chamada paga).
- Nenhum adaptador de benchmark (M6 parcial).
- Nenhum cenário de injeção de falha de infraestrutura ou de serviço LLM
  (ver `RESILIENCE_VALIDATION_REPORT.md`).
- Nenhuma campanha.

## 6. Auditoria de chamadas pagas

Antes de executar, os testes e ferramentas foram auditados: a suíte do
`openrouter` usa servidor mock em loopback; o `baselines.cli` recusa
`--allow-paid-api`; o catálogo está com `live_requests_enabled = false`.
A única chamada de rede desta etapa foi a **consulta de metadados públicos** do
OpenRouter (`GET /models` e `/endpoints`), sem chave e sem inferência.
