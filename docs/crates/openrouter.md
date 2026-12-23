# `openrouter` — egress cloud único, catálogo M1 e Ledger SQLite

> Crate: `src/rust/crates/openrouter/` · Biblioteca central do plano de inferência cloud M1 ·
> Catálogo versionado: `src/rust/config/models.openrouter.toml`.

## Propósito

Fornecer o **único egress externo de inferência** do DDS-LLM-Orchestrator (`POST /chat/completions` via OpenRouter), combinando catálogo versionado de modelos, reserva financeira atômica em SQLite (fail-closed) e telemetria auditável de uso e custo.

## Módulos Principais

| Módulo | Responsabilidade |
|---|---|
| `catalog.rs` | `ModelCatalog::from_toml` — carrega planner (`openai/gpt-6-luna`, `plan-proposal.v2`), 4 tiers (`low`/`medium`/`advanced`/`ultra`), limites (`max_parallel_nodes`, `max_input_tokens`, `max_output_tokens`, `require_budget`) e flags fail-closed (`live_requests_enabled`, `allow_model_fallback`, `verify_tls`) |
| `client.rs` | `OpenRouterClient`, `OpenRouterConfig`, `ChatRequest`, `ChatResponse`, `ChatStream` (SSE), `ToolDefinition`/`ToolCall`, `ResponseFormat::JsonSchema`, `ProviderRouting`, `Budget` e `OpenRouterError` (erros tipados com redação de `OPENROUTER_API_KEY`) |
| `ledger.rs` | `Ledger` SQLite WAL multi-processo: pré-reserva atômica antes da chamada (`reserve`), reconciliação pós-chamada com custo real (`reconcile`), cancelamento em falha (`release`) e auditoria (`CallRecord`, `LedgerStatus`) |
| `discovery.rs` | Parse de `/models` e `/endpoints` (`ModelCapabilities`, `EndpointInfo`) e suporte a `ExperimentalLockfile` para congelar versões/preços de campanha |

## Garantias Fail-Closed (Validadas em EXP10-B e EXT2)

- **Dupla chave de opt-in:** nenhuma chamada real sai sem `live_requests_enabled = true` **e** chave `OPENROUTER_API_KEY` presente.
- **Orçamento autoritativo:** `Budget::with_ledger` rejeita chamadas acima do teto antes do envio HTTP (`402/budget_exceeded`).
- **Sem fallback silencioso:** `allow_model_fallback = false` impede troca implícita de modelo pelo provedor.
- **Segredo protegido:** `OPENROUTER_API_KEY` nunca aparece em logs, erros ou serializações.

## Testes

```bash
cargo test -p openrouter
```

Cobre parse de catálogo, reserva/reconciliação concorrente no `Ledger` SQLite, streaming SSE, tool calling e erros tipados 100% offline.

## Limites

- Exige `OPENROUTER_API_KEY` no ambiente (ou `.env` local não versionado) para chamadas live.
- Modelos de raciocínio (ex.: `openai/gpt-6-luna`) rejeitam `temperature` sob `require_parameters=true`; configure `reasoning` e `max_tokens` adequados (`≥ 2048` para modelos com thinking interno como `deepseek-v4.1-flash-1017`).
