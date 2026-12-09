# ADR-08 — Contabilização do custo do planejador

**Data:** 2026-12-08 · **Status:** aceito · **Fase:** F0/F3/F5

## Contexto

`#budget-usd` do pacote é "teto de custo da API, convertido para micro-USD
inteiros no Rust". Hoje `PlanCandidate` carrega `planner_tokens` (que entram
no orçamento agregado de tokens), mas **não há custo**: o journal só reserva
`microunits` por tentativa com `RuntimeConfig.per_attempt_microunits`
constante (1), e a tabela de preços de `qos_mapper` cobre modelos executores
(`gemma-4-12b-it`, `tiny-fast`, `free-local`), não o planejador.

## Decisão

1. `#budget-usd` → `budget_microusd` e vira **teto da API do planejador**:
   pré-checagem antes de cada chamada e bloqueio quando o gasto acumulado
   atinge o teto (nunca chamada com orçamento estourado).
2. Nova tabela `planner_calls(workflow_id, call_id, model, input_tokens,
   output_tokens, cost_microusd, latency_ms, status, created_ns)` com
   `call_id` idempotente; o custo é reservado no journal com
   `purpose = "planner"` (a tabela `reservations` já aceita esse purpose) e
   liberado com medição.
3. O custo do planejador é **separado** do orçamento dos executores
   (`intent.max_cost_microunits`, que continua vindo de política
   administrativa). `planner_tokens` continua entrando no teto agregado de
   tokens de `dag::validate_candidate`.
4. O preço por token do planejador é configuração versionada do
   `luna-planner`, nunca vindo do modelo nem do prompt; preço desconhecido
   com orçamento estrito ⇒ rejeição (mesmo espírito de `UnknownPrice`).
5. Auditoria JSONL registra tokens, custo e latência por chamada, com
   `prompt_hash` e nunca o texto do prompt nem a chave.

## Consequências

- `#budget-usd:0` ⇒ nenhuma chamada paga (orçamento zero é zero, não
  ilimitado).
- Rollback e operação continuam possíveis sem gastar.
- Decisão em aberto #2: se o autor quiser que `#budget-usd` também limite o
  custo dos executores, é uma mudança aditiva na política do mapper.

## Alternativas descartadas

- **Usar a `PriceTable` do `qos_mapper` para o planejador**: mistura o
  orçamento de API externa com o de inferência local.
- **Não reservar no journal**: perderia a rastreabilidade do gasto por
  workflow.
