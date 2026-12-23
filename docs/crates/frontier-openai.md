# `frontier-openai` — cliente da OpenAI Responses API (research-only)

> Crate: `src/rust/crates/frontier-openai/` · Biblioteca pura (sem binário) ·
> **Uso:** research-only (feature `research-openai`). O egress ativo de produção do orquestrador é exclusivamente o crate [`openrouter`](openrouter.md).

## Propósito

Cliente HTTP tipado para a OpenAI Responses API (`/v1/responses`) voltado a experimentos controlados de saída estruturada (`text.format = json_schema`, `strict: true`, `store: false`, `reasoning.effort`).

## Garantias de Segurança e Custo

- **Sem `temperature`, `tools`, memória ou web search** no corpo da requisição (compatível com modelos de raciocínio como `gpt-6-luna`).
- **Proteção contra SSRF:** `validate_base_url` aceita apenas `https://` ou loopback (`127.0.0.1` / `localhost` para servidores fake em testes); redirecionamentos HTTP desabilitados (`Policy::none()`).
- **Orçamento pré-chamada:** `budget_micro_usd` bloqueia antes de enviar a requisição com `ResponsesError::BudgetExceeded`; `PriceTable` versionada calcula custo em micro-USD (incluindo tokens em cache).
- **Retries seletivos:** retenta apenas `429` temporário (`Retry-After` / `rate_limit` / `slow_down`), `5xx` e timeouts; nunca retenta `400`/`401`/`403` ou quota esgotada.
- **Erros distintos:** separa `Refusal`, `Incomplete`, `EmptyOutput`, `Auth`, `RateLimit` e `BudgetExceeded` com códigos estáveis (`RC_*`) e redação/truncamento de mensagens (`redact`, sem ecoar `OPENAI_API_KEY`).

## API Pública

`ResponsesClient::{from_env, from_env_or_dotenv, with_key, validate_base_url, call, spent_micro, config}`, `ResponsesConfig`, `ResponsesOutput`, `ResponsesError`, `PriceTable`, `Usage`, `parse_response`, `redact`, módulo `dotenv`.

## Testes

```bash
cargo test -p frontier-openai
```

100% offline usando servidor fake em loopback — nenhuma chamada de rede externa em testes.

## Limites

- Research-only: não acoplado ao `Ledger` SQLite multi-processo do `openrouter`.
- Sem streaming SSE; focado em respostas JSON estruturadas completas.
