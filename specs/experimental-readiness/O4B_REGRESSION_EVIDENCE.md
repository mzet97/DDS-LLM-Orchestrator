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

- Regressão para a **task travada** (variante persistente) — no caminho do
  orquestrador REAL há agora uma variante com desfecho afirmado que passa
  (§9); o requeue **sem ownership** (strength 10) do observador continua
  travando a task.
  **Tentativa de 2026-12-09:** foi escrito um teste dedicado (agente A
  pendurado com heartbeat abortado e writer vivo + reaper real em processo
  separado, esperando o terminal `FAILED(REASSIGN_NOT_VISIBLE)`/
  `MAX_RETRIES_EXCEEDED` após o TTL de 60 s). A execução **não completou em
  300 s** e o teste foi **revertido** — sem evidência, não entra no repositório.
  O item continua aberto: falta confirmar se o terminal chega dentro da janela
  e por que a execução excedeu o tempo.

  **Segunda tentativa (mesma data):** o teste foi reescrito com a LIMPEZA
  (kill do orquestrador + shutdown) **antes** das asserções — para uma
  falha não deixar processo órfão — e executado em segundo plano com limite
  de 900 s. O clippy passou e o teste chegou a entrar no laço de espera
  (imprimiu "A pendurado…" e "reaper real…"), mas **ficou sem saída por
  mais de dois minutos dentro do laço de observação**, isto é, antes do
  deadline de 100 s: a travagem está na observação (`all_tasks`/`drain`
  com o orquestrador externo no ar), não na asserção nem na limpeza.
  Interrompido, processos encerrados, teste **revertido** de novo.

  **Hipótese a investigar:** com o reaper real em processo separado, o
  `all_tasks()` do cliente pode bloquear esperando o waitset enquanto o
  orquestrador publica — os outros variantes do observador não passam por
  isso porque o requeue é injetado em processo. Uma próxima tentativa deve
  observar por `subscribe_tasks`/stream em vez de `all_tasks()` em laço,
  ou usar o harness de processo (`o4b_process`) com A **vivo** em vez de
  morto.

### 5.1 Semântica esperada, lida do código (2026-12-09)

O que o reaper faz está em `crates/orchestrator/src/dds.rs` +
`state_machine.rs`: `owner_is_alive` compara o `last_seen` do
`AgentRegistry` com a janela de staleness, e `decide_requeue` devolve
`SkipLiveOwner` quando o dono está vivo, `SkipTerminal` quando o mesh já
mostra terminal, e `Requeue` nos demais casos. O requeue é escrito **sem
ownership** (strength 10) e a entrada vai para `pending_reassignment`;
passado o TTL de 60 s sem visibilidade, o orquestrador publica
`FAILED(REASSIGN_NOT_VISIBLE)` **com ownership**.

| Situação | Comportamento esperado | Verificado? |
|---|---|---|
| Dono **vivo** (heartbeat na janela) | reaper **não** reatribui (`SkipLiveOwner`): a task fica com o agente pendurado e o cliente espera — é o agente que deve publicar o terminal ou perder o liveliness | não exercitado |
| Dono **stale** (heartbeat parado) com writer vivo | requeue sem ownership pode perder; após o TTL de 60 s, `FAILED(REASSIGN_NOT_VISIBLE)` com ownership — o cliente tem de sair do hang | **não confirmado** (as duas tentativas não chegaram ao desfecho) |
| Dono **morto** (processo encerrado) | ownership liberado; o requeue ganha; outro agente claima e publica o terminal | **sim** — `reaper_asserted` (DONE + chunk final, ~47 s) |

A regressão que falta afirmar é a do **meio** (dono stale com writer vivo),
com janela de ~120 s (staleness + TTL de 60 s + margem) e observação por
**stream**. Se o terminal não chegar ali, é defeito; se chegar, o item fecha.

- Regressão para **identidade de tentativa no requeue** — ainda não corrigida.
- Regressão para **confirmação terminal durável pelo engine** — implementada
  em 2026-12-09 (ver §6), com teste de ponta a ponta e com **kill real**.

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

**Teste de ponta a ponta (2026-12-09):**
`runtime::tests::outbox_drain_publishes_pending_state_after_recovery`
(feature `dds`) simula o crash: um journal é populado com admissão + plano
persistido + uma entrada `publish_state` **pendente** e depois fechado; um
`EngineRuntime` novo (com `InMemoryDataSpace` + `InMemoryWorkflowSpace`)
recupera o workflow, verifica que **nada** foi publicado antes do drain,
drena (1 entrada publicada), confirma que a projeção de estado existe no
espaço de workflow e que o segundo drain retorna 0 (at-least-once, sem
republicar). Evidência: `cargo test -p workflow-engine --features dds --lib`
→ 58 testes, 0 falhas; clippy limpo.

**Kill real (2026-12-09):** `runtime::tests::outbox_drain_recovers_after_a_real_process_kill`
fecha a ressalva anterior — um processo filho grava admissão + plano + entrada
`publish_state` pendente, sinaliza e **nunca termina**; o pai o mata com `kill`
(sem destructors, sem flush, sem unlock explícito), reabre o journal (o lock de
instância é por handle, então o SO libera), confirma que a entrada pendente
sobreviveu, recupera o workflow, verifica que nada foi publicado antes do drain,
drena 1 entrada e confirma que o segundo drain retorna 0. Evidência:
`cargo test -p workflow-engine --features dds --lib` → 59 testes, 0 falhas;
clippy limpo.

## 8. Variante com desfecho afirmado e o limite do republisher (2026-12-09)

**Nova variante** `O4B_VARIANT=terminal_after_liveliness_expiry`: o heartbeat
de A é abortado (o liveliness de A expira em ~10 s e o writer continua vivo)
e o requeue é efêmero (strength 200, writer descartado logo após). É a
primeira variante da suíte que **afirma** o desfecho: o cliente tem de
receber `DONE` **e** o chunk final.

Resultado medido (domínio 92, inferência simulada, ~51 s): `DONE=true`,
`chunk_final=true`, `requeue_injetado=true` — **PASS**.

**Controle negativo (importante).** A mesma variante foi rodada com
`AGENT_ENSURE_TERMINAL=0` (republisher desligado) e **também passou**. Logo
esta variante **não isola o republisher**: o requeue em strength 200
transfere o ownership da instância e, com o writer do orquestrador
descartado, B fica dono — o terminal de B vence sem republicação.

Consequência: **a regressão do caminho do republisher continua aberta**
(FIX08 BLOCKED). Para isolar o republisher é preciso um cenário em que o
terminal de B perca a arbitragem para um writer **mais forte** que o de B
(por exemplo, um writer com strength de orquestrador que seja dono da
instância e cujo liveliness expire depois do write de B) — o harness atual
não o produz.

## 9. Harness de PROCESSO: reaper real com desfecho afirmado (2026-12-09)

**Nova variante** `O4B_VARIANT=reaper_asserted` em `o4b_process`: o agente A
é um processo real **morto com `kill`** no meio da inferência, e o **reaper
real** (binário do orquestrador, em processo separado) decide a
reatribuição. A variante **afirma** o desfecho: o cliente tem de receber
`DONE` **e** o chunk final.

Resultado medido (domínio 93, provedor mock em loopback, ~47 s):
`DONE=true`, `chunk_final=true`, `requests_mock=2` — **PASS**.

**Controle negativo.** A mesma variante com `AGENT_ENSURE_TERMINAL=0`
(republisher desligado; o processo filho herda a variável) **também
passou**. Portanto o republisher **não é isolado em nenhum dos dois
harnesses** (observador, §8; processo, aqui).

**O que a evidência mostra.** O que destrava a task é o **requeue COM
ownership** (strength 200) feito pelo orquestrador real: com ele, B herda a
task e o terminal chega ao cliente. O requeue **sem ownership**
(strength 10, `write_task_without_ownership`) do observador continua
travando a task — é a causa já descrita em `O4B_ROOT_CAUSE_REPORT.md`.

**Consequência para o FIX08.** A regressão do caminho do republisher
continua aberta: nos dois cenários medidos o terminal vence sem
republicação. Isolar o republisher exige um caso em que o write terminal de
B perca a arbitragem para um writer mais forte que o dele **e** esse writer
só perca o ownership depois (liveliness/participante), de modo que apenas a
republicação posterior torne o terminal visível.

## 10. Cenário que ISOLA o republisher (FIX08) — 2026-12-09

**Variante** `O4B_VARIANT=republish_isolated` (observador, domínio 92):

1. A claima, publica o primeiro chunk e pendura; o participant de A é
   descartado (A sai do mesh).
2. Requeue com strength 200 → PENDING; o writer do requeue é descartado.
3. B claima e infere devagar (3 chunks × 2 s).
4. Um writer **mais forte** (strength 200) toma o ownership da instância
   **sem mudar o status** — o terminal de B vai perder a arbitragem.
5. B conclui e publica o terminal (perde).
6. O writer forte é descartado (`shutdown`): a partir daí **só o
   republisher de B** pode tornar o terminal visível.

| Execução | Resultado |
|---|---|
| Republisher ligado (default) | `DONE=true chunk_final=true` → **PASS** |
| `AGENT_ENSURE_TERMINAL=0` (controle negativo) | `DONE=false chunk_final=true` → **FALHA** na asserção de `DONE` |

Este é o primeiro cenário da suíte com **vermelho → verde** para o caminho
do republisher: sem ele o cliente recebe o chunk final mas **nunca** o
terminal (`DONE=false`) — exatamente a condição dupla que o O-4b descreve.

**Ressalva de tempo.** O cenário depende de três eventos ordenados (claim
de B, tomada de ownership antes do terminal, descarte do writer forte logo
após o chunk final). Medido 1× positivo e 1× negativo em 2026-12-09; a
inferência lenta de B (2 s por chunk) é o que dá margem para a tomada de
ownership.

## 7. Identidade de tentativa (FIX09) — APLICADO em 2026-12-12

**Lacuna que resta.** `TaskOutput` é chaveado por `(task_id, seq_num)` e
**não carrega `retry_count`**. A validação atual (`MixedAttempts`) rejeita
chunks de outro `agent_id`, mas **não distingue duas tentativas do MESMO
agente** no mesmo `task_id`: os chunks colidem na chave e o artefato pode
misturar execuções. O `request_id` por tentativa (`{task_id}#{retry_count}`)
existe no agente, mas não chega ao `TaskOutput`.

**Direção recomendada (não confirmada pelo autor):** `seq_num` por
tentativa, sem mudar o IDL.

| Peça | Mudança |
|---|---|
| Agente | `seq_num = retry_count * ATTEMPT_SEQ_STRIDE + i`, com `ATTEMPT_SEQ_STRIDE` grande o bastante para o teto de chunks por tentativa e cabendo em `unsigned long` (u32) |
| Engine | `assemble_task_output` passa a exigir contiguidade **a partir da base da tentativa** (derivada de `retry_count`), não de 0 |
| Engine | `validate_attempt_outputs` passa a comparar `agent_id` **e** a base de `seq_num` da tentativa |
| Cache | os chunks de todas as tentativas dividem a mesma chave `task_id`: o teto de 8 192 chunks e os tetos de bytes (FIX12) passam a contar todas as tentativas — o despejo dos mais antigos atinge primeiro a tentativa obsoleta, o que é aceitável |
| Consumidores | revisitar quem assume `seq_num` começando em 0: observador do O-4b, driver de benchmarks e testes de dedup |

**Riscos:** muda a semântica de um campo canônico descrito na dissertação
(contiguidade desde 0, T-820-11); exige revisão dos harnesses; e a base por
tentativa interage com o dedup por `(task_id, seq_num)` — duas tentativas
deixam de colidir, que é exatamente o objetivo.

**Estado (2026-12-12):** decisão do autor = `seq_num` por tentativa, sem
mudar o IDL. **Aplicado**:

- `crates/dds-contract/src/lib.rs`: novo módulo `attempt` com
  `ATTEMPT_SEQ_STRIDE = 1 << 20`, `seq_base(retry_count)` e
  `belongs_to_attempt(seq, base)`;
- `crates/agent/src/dds.rs`: os dois pontos de publicação passam a publicar
  `seq_num = seq_base(task.retry_count) + e.seq_num`;
- `crates/workflow-engine/src/runtime.rs`: `assemble_task_output_from` e
  `validate_attempt_outputs_from` exigem contiguidade **a partir da base da
  tentativa** (derivada de `retry_count`) e comparam `agent_id` **e** a base;
  nova variante `OutputIncomplete::WrongAttemptBase`; o ramo DONE deriva a
  base de `task.retry_count`;
- testes unitários: derivação da base, contiguidade a partir da base,
  rejeição de outra base do mesmo agente e compatibilidade com base 0.

**Limitação registrada:** o cenário de integração "mesma task, mesmo agente,
duas tentativas" **não é exercitável** — o republisher incondicional do
terminal vence um requeue emitido logo após um terminal bem-sucedido. A
numeração por tentativa fica coberta por testes unitários; o teste de
integração foi removido por inviabilidade do cenário, não por falha da
implementação.

## 11. Regressão da "task travada" (FIX08) — 2026-12-12

**Cenário.** Dono **stale** (heartbeat abortado) com writer vivo → o reaper real
reatribui sem ownership (strength 10) → passado o TTL de 60 s, o republisher
publica `FAILED(REASSIGN_NOT_VISIBLE)` **com ownership** e o cliente sai do
hang.

**Teste.** `crates/agent/tests/o4b_observer.rs::o4b_stuck_task_gets_a_terminal_instead_of_hanging`
— observação por **stream** (`stream_tasks`), nunca por `all_tasks()` em laço
(foi onde as duas tentativas anteriores travaram); a limpeza (kill do
orquestrador + shutdown) acontece **antes** das asserções.

**Defeito encontrado e corrigido** em `crates/orchestrator/src/dds.rs`: o reaper
de progresso reatribuía a MESMA task estagnada a cada tick (500 ms) e
**reiniciava o relógio do TTL** em `pending_reassignment`; com isso os 60 s
nunca expiravam e o terminal nunca saía (medido: 120 s sem terminal, com
requeue a cada 500 ms). A correção só (re)insere a entrada quando o
`retry_count` muda, preservando o instante original.

**Evidência (VM .63, 2026-12-12).** `TERMINAL: status=4 finish_reason=REASSIGN_NOT_VISIBLE`;
teste ok em 66,26 s (execução isolada do alvo) e 117,05 s (dentro do crate
`agent` completo, `AGENT_EXIT=0`).

## 12. Interferência de domínio DDS entre VMs (ambiente, não código)

Rodando o **mesmo** alvo de teste nas VMs .62 e .63 **simultaneamente**,
`agent_claim_process_complete_e2e` (domínio 90) falhou **nas duas** com
`completed_total` = 4 em vez de 10: os testes usam os mesmos `task_id` e
`agent_id`, e o CycloneDDS das VMs usa multicast na mesma rede — os
participantes se descobrem e os contadores se misturam. O mesmo alvo, rodado
**sozinho** na .63, passa (8,81 s).

**Regra operacional:** um único host com testes DDS por vez. Isso também
explica a falha transitória de `mcp-gateway (dds)` observada no gate de
2026-12-12 (`policy_lifecycle_controls_real_dds_filesystem_side_effects` passou
isolado em 2,16 s e voltou a passar no gate seguinte).
