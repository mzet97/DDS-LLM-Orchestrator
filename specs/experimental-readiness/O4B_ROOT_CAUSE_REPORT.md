# O4B_ROOT_CAUSE_REPORT — perda de resultados terminais (2026-12-09, revisado)

## 1. Pergunta

Quando um agente é interrompido durante a inferência e outro assume a task, o
cliente **não recebe** o estado terminal nem o chunk final em parte das
execuções. Qual é a causa?

## 2. Método

Observador instrumentado (`crates/agent/tests/o4b_observer.rs`, domínio 92):
participant próprio lendo `Tasks` e `TaskOutput` com o QoS de produção e
registrando por amostra `publication_handle` e `source_timestamp` — isto é,
**quem venceu a arbitragem de Exclusive Ownership naquele reader**. Cenário:
agente A clama e fica com a inferência pendurada (writer **vivo** e dono);
depois o orquestrador injeta requeue. Inferência simulada, zero gasto.

## 3. Evidência (quatro variantes)

### 3.1 `none` (sem requeue) — controle

```text
status=1 assigned=o4b-a -> status=2 (RUNNING) -> OUTPUT seq=0 final=false
VEREDITO: DONE=false chunk_final=false requeue_injetado=false
```

### 3.2 `requeue200_persistent` — strength 200, writer vivo (caminho LEGADO)

```text
... OUTPUT seq=0 final=false agent=o4b-a
t=5662ms TASKS status=0 assigned= retry=1     (requeue aceito)
VEREDITO: DONE=false chunk_final=false requeue_injetado=true
```

O requeue é aceito e **toma o ownership**; B (strength menor) nunca clama. A
task congela em PENDING. **Este caminho não é mais o do orquestrador** — ver §4.

### 3.3 `requeue200_ephemeral` — strength 200, writer morto logo após

```text
... OUTPUT seq=0 final=false agent=o4b-a
t=5669ms status=0 retry=1 -> status=1 assigned=o4b-b -> status=2 -> status=3 (DONE)
t=5770ms OUTPUT seq=1 final=false agent=o4b-b
t=5770ms OUTPUT seq=2 final=true  agent=o4b-b
VEREDITO: DONE=true chunk_final=true
```

O cliente recebe — mas o stream **mistura as duas tentativas** (seq=0 é do
agente morto A; seq=1,2 são de B) porque o requeue reutiliza o task_id.

### 3.4 `requeue_client_persistent` — caminho ATUAL (sem ownership, strength 10, writer vivo)

```text
t=2521ms status=0 -> t=2622ms status=1 assigned=o4b-a -> status=2 (RUNNING)
t=2623ms OUTPUT seq=0 final=false agent=o4b-a
VEREDITO: DONE=false chunk_final=false requeue_injetado=true
```

**Nenhuma amostra de requeue aparece na linha do tempo.** O write do requeue
(com strength de cliente) é **rejeitado pelo RHC**: o dono anterior (writer do
agente A, strength 100+) continua registrado e vence a arbitragem. A task fica
em RUNNING com o agente pendurado e o cliente só sai por **timeout**.

## 4. Causas demonstradas (revisadas)

1. **Agente pendurado com writer vivo bloqueia a recuperação.** O reaper do
   orquestrador recusa reatribuir quando o dono está vivo
   (`decide_requeue` -> `SkipLiveOwner`) — correto para não roubar de quem está
   progredindo, mas **não há critério de progresso**: um agente vivo e parado
   trava a task para sempre. Quando o requeue é tentado, ele ainda perde a
   arbitragem para o writer anterior. Resultado: o cliente nunca recebe estado
   terminal (só timeout).
2. **O caminho legado (strength 200) congelava a task em PENDING** ao tomar o
   ownership dos agentes. O orquestrador atual já publica o requeue **sem
   ownership** (`write_task_without_ownership`, strength 10) — o problema
   residual é o do item 1, não o do item 2.
3. **Contaminação entre tentativas**: o requeue reutiliza o `task_id` e
   `TaskOutput` é chaveado por `(task_id, seq_num)`; execuções diferentes caem
   na mesma sequência. O contrato **não carrega identidade de tentativa** no
   caminho de requeue.

## 5. Correção implementada nesta etapa (consumidor)

Em `workflow-engine/src/runtime.rs`:

- `validate_attempt_outputs(outputs, assigned_agent)`: com `assigned_agent`
  preenchido, qualquer chunk de **outro** agente é tentativa obsoleta ->
  `OutputIncomplete::MixedAttempts` e **falha tipada imediata** (nunca artefato
  contaminado).
- `is_obsolete_retry`: DONE com `retry_count` menor que o já observado para
  o `task_id` é ignorado como obsoleto.
- Caminho legado sem `assigned_agent` continua aceitando (compatibilidade).

Testes: 4 novos; suíte 50 lib + 9 streaming, verde.

## 6. O que **não** está resolvido (próximos passos de M2)

1. **Critério de progresso no reaper**: distinguir dono vivo progredindo de dono
   vivo parado (último TaskOutput/status) e produzir desfecho terminal —
   reatribuir com identidade de tentativa nova, ou declarar FAILED(STALLED) com
   ownership para que o cliente receba estado terminal em vez de timeout.
2. **Identidade de tentativa no requeue**: task_id por tentativa (o engine já
   deriva por tentativa; o requeue legado não).
3. **Confirmação terminal durável pelo engine** (journal + outbox), para que o
   cliente não dependa exclusivamente do DONE do agente nem da retenção
   TransientLocal.

FIX08/FIX09/FIX10 permanecem BLOCKED.
