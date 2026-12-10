# ARCHITECTURE — AS-IS × TO-BE

## 1. Matriz por componente

| Componente | AS-IS (verificado) | TO-BE | Estado |
|---|---|---|---|
| Admissão do workflow | semente republicada dentro do laço até o journal registrar a chamada ao planner | manter; adicionar `policy_revision` na política | ATENDIDO |
| Teto de tokens por nó | `(agregado − planner_tokens)/nós` → 526 com 1600/20/3 | teto explícito por nó na política; agregado só limita o workflow | **AUSENTE** |
| Reserva do planner | entra no agregado e altera o teto dos nós | reserva separada do teto dos nós | PARCIAL |
| Perfis de geração | inexistentes | `standard-16k/32k`, `extended-64k`, `stress-128k`, `model-max` | AUSENTE |
| Limite efetivo | inexistente | min(solicitado, endpoint, contexto, agregado, orçamento) com recusa se os três braços divergirem | AUSENTE |
| Budget | `openrouter::Budget` em processo; tetos separados planner/agente | ledger SQLite transacional + sub-reservas; reservas hierárquicas multi-host | PARCIAL |
| Reconciliação de custo | custo ausente = desconhecido (nunca zero) | manter + reconciliação no ledger | PARCIAL |
| Estimador | `tools/budget_dry_run.py` (chamadas × teto) | cenários otimista/esperado/conservador por benchmark/framework/modelo | PARCIAL |
| Streaming | `MAX_CHUNKS_PER_KEY = 8192`; chunk final retido com `usage`; falha tipada sem truncar | auditoria de limites, backpressure, limites de memória, testes 1K–128K e >8 192 chunks | PARCIAL |
| Paridade | diferença estrutural de prompt registrada; assimetria 526 × 512 medida | representação canônica + comparação das requisições enviadas + subgates | PARCIAL |
| Harness | `driver.py` sem perfil, ledger, benchmark, dry-run ou retomada | CLI `plan/validate/dry-run/run-offline/estimate/report` | AUSENTE |
| Telemetria | JSONL do agente com allowlist; manifesto simples do driver | schema padronizado do SDD §29 + manifestos completos | PARCIAL |
| O-4b | republisher incondicional (não é mais no-op) e regressão isolada com vermelho→verde; restam o requeue sem ownership e a regressão da task travada | observador instrumentado + teste de regressão ou bloqueio documentado | PARCIAL |
| Benchmarks | levantamento de 31 obras; 2 candidatos verificados | verificação dos 8 candidatos + proveniência + adaptadores offline | EM_ANDAMENTO |
| CI | `rust.yml` verde; `security.yml` falha | investigar raiz de `--workspace --all-features` ou propor emenda da política | BLOQUEADO (decisão do autor) |

## 2. Arquitetura alvo (TO-BE)

```text
[campanha/perfil] ──► harness (plan → validate → dry-run → run-offline → estimate → report)
        │
        ├─ Modo A (execução controlada) ── plano congelado + workload publicado
        └─ Modo B (sistema completo) ────── planejamento próprio (aprovação pendente)
        │
        ▼
[ledger financeiro] ◄── reserva atômica ──► [openrouter] (catálogo + lockfile + limites)
        │                                          ▲
        ▼                                          │
[luna-run / run_frontier] ── semente republicada ──► [engine: admissão, plano, journal]
        │                                          │
        ▼                                          ▼
[Tasks DDS] ──► [agente: claim → inferência cloud] ──► [TaskOutput] ──► [artefatos + telemetria]
        │
        └─► manifestos + telemetria padronizada + reconciliação de custo no ledger
```

Nenhuma seta executa inferência paga nesta etapa: `development` roda com
mock/fixture; `smoke`/`pilot`/`confirmatory` ficam desabilitados.

## 3. Fronteiras que não mudam

- DDS continua sendo o substrato; sem HTTP/gRPC/Redis/filas entre agentes.
- O caminho ativo continua Rust; Python só nos baselines, harness, coleta e análise.
- Contratos v1/v2/v3 permanecem byte-idênticos; a política de tokens entra por
  migração versionada na política/adaptador, **sem** mudança de IDL nesta etapa
  (`idlc` ausente no host Windows — risco R1).
- `specs/880-campanha/` e os identificadores EXP0–EXP4, EXP1a/1b e EXP-C são preservados.
