# `llm-gateway` — fronteira DDS ↔ Cloud OpenRouter M1 com governança fail-closed

> Crate: `src/rust/crates/llm-gateway/` · Biblioteca + binário `llm-gateway` (`--features dds`) ·
> Substitui `src/orchestrator/llm_gateway/` (~1k LOC Python).

## Propósito

Atuar como a **fronteira única de saída** entre o barramento DDS (`LLM.InferenceRequest` / `LLM.InferenceResult` / `LLM.InferenceError`) e o provedor cloud (`openrouter` M1), garantindo:
- governança **fail-closed** vinculada ao `Security.PolicySnapshot` do `policy-engine` (`403/no_snapshot` quando sem política válida);
- reserva e reconciliação financeira atômica em **SQLite `Ledger`** (`402/budget_exceeded` antes de sair para a rede);
- pool de workers concorrentes (`Semaphore`), cache cross-agent FNV-1a FIFO (`LlmCache`), rate-limit token-bucket (`RateLimiter`) e failover em cascata com `CircuitBreaker` (`FailoverManager`);
- QoS `KeepLast(128) + Volatile` para alta vazão sem retenção de amostras antigas.

## Como rodar

```bash
cd src/rust
export CARGO_TARGET_DIR="$HOME/.cache/tese-rust-target"
export CYCLONEDDS_STATIC=1

# Execução com política fail-closed + catálogo M1 + ledger SQLite
CYCLONEDDS_STATIC=1 cargo run --release -p llm-gateway --features dds --bin llm-gateway -- \
  --dds-domain 170 \
  --catalog config/models.openrouter.toml \
  --ledger /tmp/llm_gateway_ledger.sqlite
```

## Evidências Experimentais (Fase 917)

- **EXP10-B (live OpenRouter):** 30/30 chamadas reconciliadas no ledger SQLite; bloqueio live verificado para `403/no_snapshot` (sem snapshot do `policy-engine`) e `402/budget_exceeded` (teto de orçamento esgotado).
- **EXT2 (live OpenRouter):** 672 chamadas (`deepseek/deepseek-v4.1-flash-1017`, `n=30` × 2 condições), overhead DDS de **4,34 ms (0,107%)** sem ferramentas e **4,90 ms (0,111%)** com MCP filesystem.
- **EXP13-B (live OpenRouter):** reinício real do `llm-gateway` durante execução de DAG com retomada íntegra (6/6 runs, 48/48 P1–P8 PASS).

## Componentes Principais

- **`LlmGateway`:** semáforo de workers, rate-limiter, cache e métricas atômicas (`GatewayMetrics`).
- **`GatewayProviders` & `LlmProvider`:** roteamento por `ProviderConstraint` (`Any`, `LocalOnly`, `CloudOnly`) e `MockProvider` para testes offline.
- **`FailoverManager` / `CircuitBreaker`:** 3 estados (`closed`/`open`/`half-open`, padrão 3 falhas/30 s) e estratégias `Priority` / `RoundRobin`.
- **Runtime DDS (`--features dds`):** assina `LLM.InferenceRequest` e `Security.PolicySnapshot`, valida política/orçamento, chama `openrouter::OpenRouterClient` e publica `LLM.InferenceResult` ou `LLM.InferenceError` correlacionado por `request_id`.

## Testes

```bash
cargo test -p llm-gateway
CYCLONEDDS_STATIC=1 cargo test -p llm-gateway --features dds -- --test-threads=1
```

## Limites

- Chamadas reais ao OpenRouter exigem `OPENROUTER_API_KEY`, `live_requests_enabled = true` no catálogo e `Security.PolicySnapshot` ativo.
- Sem `--features dds`, apenas a biblioteca de roteamento/cache/failover é compilada.
