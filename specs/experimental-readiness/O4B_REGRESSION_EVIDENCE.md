# O4B_REGRESSION_EVIDENCE — 2026-12-09

## 1. Testes que falham antes da correção e passam depois

| Teste | Antes | Depois |
|---|---|---|
| `chunks_from_another_attempt_are_rejected` (runtime) | não existia: a montagem aceitaria `seq=0` de A + `seq=1,2` de B | **rejeita** com `MixedAttempts` |
| `single_attempt_outputs_are_accepted` | — | aceita |
| `empty_assigned_agent_keeps_legacy_behaviour` | — | aceita (compatibilidade) |
| `obsolete_retry_is_detected` | não existia | DONE obsoleto é ignorado |

Suíte: `cargo test -p workflow-engine --features dds` → **50 lib + 9 streaming,
0 falhas**.

## 2. Reprodução (harnesses, sem gasto)

```bash
CYCLONEDDS_STATIC=1 cargo test -p agent --features dds --test o4b_observer -- --test-threads=1 --nocapture
O4B_VARIANT=requeue200_persistent   # task trava; cliente não recebe
O4B_VARIANT=requeue200_ephemeral    # cliente recebe, mas o stream mistura tentativas
CYCLONEDDS_STATIC=1 cargo test -p agent --features dds --test o4b_process -- --test-threads=1 --nocapture
```

Domínios 92 e 93; inferência simulada; nenhuma chamada externa.

## 3. O que a evidência mostra

Ver `O4B_ROOT_CAUSE_REPORT.md` §3 (linhas do tempo completas) e §4 (causas).

## 4. Variante do caminho atual do orquestrador (2026-12-09, revisado)

`requeue_client_persistent` (requeue **sem ownership**, strength 10, writer vivo):
**nenhuma amostra de requeue aparece** — o write perde a arbitragem para o writer
do agente anterior e a task fica em RUNNING; o cliente só sai por timeout. Ver
`O4B_ROOT_CAUSE_REPORT.md` §3.4 e §4.

## 5. Pendências de regressão

- Regressão para a **task travada** (variante persistente) — ainda não corrigida.
- Regressão para **identidade de tentativa no requeue** — ainda não corrigida.
- Regressão para **confirmação terminal durável pelo engine** — implementada
  em 2026-12-09 (ver §6); falta evidência de ponta a ponta.

## 6. Confirmação terminal durável pelo engine (FIX10) — 2026-12-09

**Lacuna encontrada.** `EngineState::on_done`/`on_failed`/`materialize` já
gravavam `record_attempt` + `outbox_append` (`publish_state`, `publish_task`)
no journal, mas o runtime **nunca drenava o outbox**: a publicação era feita
direto por `publish_state`. Um crash entre a decisão terminal (já durável no
journal) e a publicação deixava a entrada pendente para sempre; depois do
restart, `on_done` volta a responder `AlreadyDone` e a projeção terminal
nunca era publicada — o observador ficava sem desfecho.

**Implementado.**

- `Journal::outbox_pending` (seq, workflow_id, kind, payload, em ordem),
  `outbox_mark_published` (marca só depois do publish externo) e
  `outbox_supersede` (uma projeção mais recente supersede as entradas de
  estado pendentes do mesmo workflow).
- `EngineRuntime::drain_outbox`, chamado ao final de `tick_watch_tasks`:
  publica o estado atual do workflow para cada entrada `publish_state`
  pendente (no máximo uma projeção por workflow por drain) e marca as
  entradas `publish_task` **apenas quando a task já está no mesh** — quem
  publica task continua sendo o scheduler. Kind desconhecido fica pendente
  (nada é marcado em silêncio).
- `publish_state` passou a marcar (supersede) as entradas `publish_state`
  pendentes do workflow depois de publicar, para o drain não republicar o
  que a publicação direta já cobriu.

**Evidência (neste host):** `cargo clippy -p workflow-engine --all-targets
-- -D warnings` limpo; `cargo test -p workflow-engine --lib` → **43 passed**
(inclui `outbox_pending_is_ordered_and_mark_published_is_idempotent` e
`supersede_marks_only_the_given_kind_of_the_workflow`); suíte com
`--features dds` → parity 1 + streaming 10, 0 falhas.

**Não verificado:** não existe fixture em processo do `EngineRuntime` (os
testes do runtime cobrem funções puras), então o drain **não tem teste de
ponta a ponta** — falta a injeção de crash entre a decisão terminal e a
publicação. FIX10 segue BLOCKED até essa evidência.
