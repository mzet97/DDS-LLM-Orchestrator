# ARCHITECTURE_UPDATED — deltas em relação a `ARQUITETURA_ATUAL.md`

A arquitetura de referência está em
`specs/frontier-dag-luna/ARQUITETURA_ATUAL.md` (25 crates, 19 tópicos DataSpace
+ 11 Workflow, diagramas de sequência). Esta etapa **não** mudou contratos de
wire nem o substrato DDS; mudou políticas, controles e validação.

## 1. Mudanças

| Área | Antes | Agora |
|---|---|---|
| Teto de tokens por nó | derivado `(agregado − planner)/nós` (526) | campo explícito na política, validado contra o agregado; rejeita se não couber |
| Política | `AdminPolicy` com `executor_max_tokens` | + 10 limites independentes e `policy_revision` |
| Perfis de geração | inexistentes | `standard-16k/32k`, `extended-64k`, `stress-128k`, `model-max` |
| Limite efetivo | inexistente | min(solicitado, endpoint, contexto, agregado, orçamento) com recusa em vez de zero |
| Catálogo | `ModelCatalog` + `ModelCatalogSnapshot` | + descoberta de capacidades (`/models`, `/endpoints`) e lockfile experimental com hash |
| Budget | `openrouter::Budget` em processo | + ledger SQLite por campanha, reserva atômica, reconciliação, fail-closed; `Budget::with_ledger` |
| Harness | `driver.py` | + `baselines.cli` (plan/validate/dry-run/run-offline/estimate/report) e representação canônica |
| Streaming | testes de montagem | + 9 testes de volume e integridade; auditoria de `KeepLast(64)` × cache 8192 |

## 2. O que **não** mudou

- Contratos de wire (19 + 11 tópicos) e perfis de QoS.
- Substrato DDS; caminho ativo em Rust; Python só nos baselines e no harness.
- Semântica at-least-once; `Exclusive Ownership` ≠ mutex; sem exactly-once.
- `live_requests_enabled = false`.
- Identificadores EXP0–EXP4, EXP1a/1b e EXP-C.

## 3. Novos módulos

```text
crates/luna-planner/src/token_policy.rs     política de tokens (perfis, limite efetivo)
crates/openrouter/src/discovery.rs         capacidades + lockfile experimental
crates/openrouter/src/ledger.rs            ledger financeiro da campanha
crates/openrouter/tests/ledger_budget.rs   ponte Budget ↔ ledger
crates/openrouter/tests/experimental_lock.rs  verificação do lockfile
crates/workflow-engine/tests/streaming_resilience.rs  streaming extenso
baselines/py/baselines/canonical.py        representação canônica + diferencial
baselines/py/baselines/cli.py              harness offline
```

## 4. Riscos introduzidos

- Limite de stream (>8 192 chunks por task) continua duro — ver
  `STREAMING_VALIDATION_REPORT.md`.
- O ledger é single-host por design; multi-host exige reservas hierárquicas.
- O lockfile ainda não fixa endpoint (48 provedores para um modelo).
