# Tests — evidência executada em 2026-12-08 (custo de API: zero)

Ambiente: Windows, `CARGO_TARGET_DIR=%USERPROFILE%\.cache\tese-rust-target`,
`CYCLONEDDS_STATIC=1` para os gates DDS.

| Gate | Comando | Resultado |
|---|---|---|
| Unit + fake HTTP | `cargo test -p decision-router` | 33 unit + 5 integração, 0 falhas |
| Loopback DDS real | `cargo test -p decision-router --features dds --test dds_loopback -- --test-threads=1` | 1 passed (domínio 229) |
| Clippy offline+DDS | `cargo clippy -p decision-router --all-targets [--features dds]` | 0 warnings (`-D warnings`) |
| Fmt | `cargo fmt -p decision-router -- --check` | ok |
| Build DDS | `cargo build -p decision-router --features dds` | ok |
| Smoke binário | `--intent-json` (mock) | DECIDED; audit com digest pin correto |
| Sem Python | `cargo tree -p decision-router` | nenhum hit python/torch/unsloth |
| Vizinhos | `cargo test -p dds-contract` | 20 passed |
| Vizinhos | `cargo test -p workflow-engine` | 30/31 — falha pré-existente Windows (`/proc`, journal.rs:521) |

Cobertura por requisito: digest pin e vetor golden (paridade Python),
validador real aceitando shadow/active, DS_ERROR de timeout, revisão
errada → schema mismatch, expirada sem chamar provider, duplicada abstém,
429→retry→sucesso, 401 sem retry, 500 esgota retries, budget bloqueia a
2ª chamada, segredo ausente tipado, schema estrito sem `caps_agg`.

Não executado: chamada live (`LIVE_API_NOT_TESTED` — sem autorização/orçamento
nesta sessão), A1 Pareto (gold humano pendente), EXP1–EXP4 (intocados).
