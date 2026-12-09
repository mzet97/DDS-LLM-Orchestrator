# CLOUD_BUDGET_REPORT — M3 (2026-12-09)

## 1. Números obrigatórios

| Item | Valor |
|---|---|
| Saldo conhecido no OpenRouter | **US$ 10,00** (não é autorização de gasto) |
| Gasto autorizado nesta etapa | **US$ 0,00** |
| Gasto realizado nesta etapa | **US$ 0,00** |
| Chamadas pagas realizadas | **0** |
| Inferência real executada | **nenhuma** |
| Teto científico futuro | **US$ 200,00** |
| Planejamento de exemplo | US$ 170 operacional + US$ 30 de contingência (contingência só com autorização) |

**Sobre o saldo:** não há evidência externa que comprove a preservação do saldo.
O que esta etapa demonstra é que **nenhum caminho pago foi autorizado ou
executado**: `live_requests_enabled = false` no catálogo, nenhum comando com
`--allow-paid-api`, e o harness recusa a flag.

## 2. O que foi implementado

- **Ledger** (`openrouter/src/ledger.rs`): SQLite transacional por campanha, no
  mesmo host; valores em **micro-USD inteiros**; `WAL` + `BEGIN IMMEDIATE` +
  `busy_timeout`; tabelas de campanhas, autorizações por perfil, reservas e
  chamadas.
- **Invariante**: `confirmado + reservado <= autorizado`, verificado **dentro**
  da transação.
- **Custo desconhecido** nunca vira zero: a reserva vai para o estado `unknown`
  e continua contando como outstanding; liberação exige evidência.
- **Fail-closed**: campanha ausente, perfil sem autorização, ledger indisponível,
  teto atingido ou reserva impossível bloqueiam a chamada.
- **Ponte**: `Budget::with_ledger` torna a reserva no ledger autoritativa
  (`RC_LEDGER`); o controle local continua como teto do processo.
- **Estimador** (`baselines.cli estimate`): cenários otimista/esperado/
  conservador, com preço lido do lockfile; sem preço, o custo é `None`
  (desconhecido), nunca zero.

## 3. Testes

- Ledger: 7 testes — reserva dentro do teto, rejeição acima do autorizado,
  custo desconhecido mantendo outstanding, liberação com evidência, fail-closed
  para campanha/autorização ausentes, **concorrência** (8 threads com conexões
  próprias no mesmo arquivo reservaram exatamente 100 × 100 de um teto de
  10 000) e sobrevivência a reabertura.
- Ponte: 5 testes — reserva e reconciliação, recusa do ledger acima do teto da
  campanha (mesmo com teto local folgado), custo desconhecido, comportamento
  local sem ledger e fail-closed com ledger indisponível.

## 4. Estimativa para a campanha futura

O estimador produz, para uma condição de exemplo (8 runs + 2 warmup, 3 nós,
2 braços Python, 512 tokens por chamada): 60 chamadas e 30 720 tokens de saída;
com o preço de `z-ai/glm-5.3` do lockfile (`1.4e-06` por token de saída), os
cenários ficam em US$ 0,008 (otimista), US$ 0,015 (esperado) e US$ 0,031
(conservador). **São estimativas, não medições**, e não autorizam gasto.

## 5. Pendências

- Ligar o ledger ao CLI do agente e do `luna-run` (hoje a ponte existe, mas os
  binários ainda usam o `Budget` em processo).
- Estimador por modelo/benchmark (hoje usa o papel `tier.medium` do lockfile).
- Reservas hierárquicas multi-host: só se a campanha rodar em hosts distintos.
