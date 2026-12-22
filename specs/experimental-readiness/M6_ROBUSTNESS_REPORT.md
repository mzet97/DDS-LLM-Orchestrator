# M6_ROBUSTNESS_REPORT — timeouts distintos, lock do journal e telemetria

Data: 2026-12-09. Escopo: os três itens de robustez que restavam em M6,
mais o registro do que continua pendente.

## 1. Timeouts distintos (conexão / primeiro token / inatividade / total)

Antes havia **um único** `timeout` (60 s), aplicado como timeout global do
`reqwest` e repetido em `tokio::time::timeout` no envio. Consequências:
um stream longo era cortado no meio pelo timeout global do cliente HTTP, e
não havia como distinguir "não conectou" de "não veio o primeiro token" de
"parou no meio" — tudo virava `RC_TIMEOUT`.

Agora `OpenRouterConfig` tem quatro limites independentes:

| Campo | Mede | Erro tipado | Código |
|---|---|---|---|
| `connect_timeout` (10 s) | conexão TCP/TLS | `ConnectTimeout` | `RC_TIMEOUT_CONNECT` |
| `first_token_timeout` (30 s) | do início da requisição até o **primeiro byte** do corpo do stream | `FirstTokenTimeout` | `RC_TIMEOUT_FIRST_TOKEN` |
| `idle_timeout` (30 s) | inatividade de rede entre leituras do stream | `IdleTimeout` | `RC_TIMEOUT_IDLE` |
| `timeout` (60 s) | teto **absoluto** da inferência (envio ao último chunk) | `TotalTimeout` | `RC_TIMEOUT_TOTAL` |

Decisões de semântica:

- O timeout global do `reqwest` foi **removido** do builder (passou a
  `connect_timeout`); o total, o primeiro token e a inatividade são
  aplicados explicitamente. Todos os caminhos HTTP do cliente ficaram
  cobertos: `chat` (prazo absoluto em envio + leitura do corpo),
  `chat_stream` (envio limitado pelo primeiro token; corpo pelo adaptador de
  tempo) e `list_models` (prazo absoluto).
- `ConnectTimeout` **não** é consumo incerto (`uncertain_charge() == false`):
  sem conexão estabelecida nada foi enviado, e a reserva fecha com custo
  zero. Os outros três são consumo incerto — cobram a reserva integral,
  como já era o comportamento de `Timeout`.
- Todos os quatro são `retryable()`.
- O `Timeout` antigo continua existindo para o mapeamento de HTTP 408.
- No `ChatStream`, o adaptador de tempo mede **leituras de rede**: o
  `first_token` vale até o primeiro byte do corpo e o `idle` entre leituras
  (não entre chunks emitidos). Se o chunk final já estava retido quando o
  limite estoura, o chunk final é entregue em vez de erro — a resposta já
  estava completa.
- Na telemetria do `CloudEngine`, `failure` passou a registrar o código
  tipado do cliente (`RC_TIMEOUT_IDLE: inatividade de ... ms no stream`),
  não apenas "timeout após Nms".

Evidência (neste host, offline, loopback):

| Verificação | Resultado |
|---|---|
| `cargo clippy -p openrouter --all-targets -- -D warnings` | exit 0 |
| `cargo test -p openrouter --lib` | 43 passed, 0 failed |
| `cargo test -p openrouter --test mock_server` | 24 passed, 0 failed |
| `cargo clippy -p agent -p frontier-runtime --all-targets -- -D warnings` | exit 0 |
| `cargo test -p agent --lib engine_cloud` | 8 passed, 0 failed |

Testes novos em `mock_server.rs`: `first_token_timeout_when_no_body_arrives`,
`idle_timeout_between_chunks` (o primeiro chunk é entregue antes do limite),
`total_timeout_caps_an_active_stream` (stream ativo acima do teto),
`chat_total_timeout_when_the_body_is_late` (caminho não-streaming) e o
controle negativo `stream_within_all_limits_completes`. Em `client.rs`:
`timeout_kinds_are_distinct_and_typed` e `default_timeouts_are_distinct`.

**Não verificado:** o `ConnectTimeout` não é exercitado offline — o
`validate_base_url` só aceita HTTPS ou loopback, e em loopback uma porta
fechada devolve "connection refused" (erro de transporte, não timeout). O
limite é aplicado pelo `reqwest`, mas o disparo real só aparece contra um
endereço que não responde. Nenhum run contra provedor real foi feito
(custo zero nesta etapa).

## 2. Lock do journal no Windows

O `Journal` usa lock de instância por **handle de arquivo** (`File::try_lock`,
Rust ≥ 1.89), não heurística de PID — o motivo está documentado no próprio
módulo: no Windows a heurística reciclava o lock de um processo **vivo**.

Evidência neste host (Windows): `cargo test -p workflow-engine --lib journal
-- --test-threads=1` → **16 passed, 0 failed**, incluindo:

- `reopen_after_drop_keeps_decisions_and_lock_is_reusable` — segunda
  instância no mesmo processo recebe `AlreadyLocked`; após o drop, reabre.
- `orphan_lock_of_dead_process_is_reclaimed` — arquivo de lock órfão não
  bloqueia.
- `second_process_cannot_open_a_locked_journal` (**novo**) — um processo
  filho segura o journal; o pai recebe `AlreadyLocked`; depois que o filho
  termina, o pai abre. É a evidência de que o lock vale entre processos,
  não só entre handles do mesmo processo.

## 3. Telemetria sem writers no caminho cloud

Verificado por inspeção de `crates/agent/src/engine_cloud.rs`: o
`CloudEngine` **não cria nenhum writer DDS** nem publica em tópico de
telemetria. A telemetria por inferência vai para (a) um mapa em memória
indexado por `request_id`, (b) um JSONL opcional (`--telemetry-jsonl`, uma
linha por inferência, allowlist de campos: sem chave, sem prompt e sem
conteúdo) e (c) um evento `tracing`. Os writers DDS do agente existem para
`TaskOutput`/estado do braço DDS — não para telemetria.

## 4. O que continua pendente em M6

- **Run real do CI** (FIX21/FIX22): a mudança do `security.yml` e a política
  de workflow só se confirmam em um run do GitHub Actions.
- `ConnectTimeout` sem exercício offline (ver §1).
