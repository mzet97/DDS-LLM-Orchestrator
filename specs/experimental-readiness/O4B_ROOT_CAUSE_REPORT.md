# O4B_ROOT_CAUSE_REPORT — perda de resultados terminais (2026-12-09)

## 1. Pergunta

Quando um agente é interrompido durante a inferência e outro assume a task, o
cliente **não recebe** o estado terminal nem o chunk final em parte das
execuções, embora o agente reporte `DONE`. Qual é a causa?

## 2. Método

Observador instrumentado existente (`crates/agent/tests/o4b_observer.rs`,
domínio 92) com participant próprio lendo `Tasks` e `TaskOutput` com o QoS de
produção, registrando por amostra `publication_handle` e `source_timestamp` —
isto é, **quem venceu a arbitragem de Exclusive Ownership naquele reader**.
Cenário: agente A clama e fica com a inferência pendurada (writer vivo e dono);
depois o orquestrador injeta requeue. Três variantes, inferência simulada,
nenhuma chamada paga.

## 3. Evidência (linhas do tempo reais)

### 3.1 Variante `none` (sem requeue) — controle

```text
t=2522ms TASKS  status=0 assigned=        retry=0
t=2623ms TASKS  status=1 assigned=o4b-a   retry=0   (ASSIGNED)
t=2623ms TASKS  status=2 assigned=o4b-a   retry=0   (RUNNING)
t=2623ms OUTPUT seq=0 final=false agent=o4b-a
VEREDITO cliente: DONE=false chunk_final=false requeue_injetado=false
```

Esperado: sem requeue, a task fica com A. Confirma que o veredito do cliente
exige **DONE e chunk final**.

### 3.2 Variante `requeue200_persistent` (requeue com strength 200, writer vivo)

```text
t=2519ms TASKS  status=0 assigned=        retry=0
t=2620ms TASKS  status=1 assigned=o4b-a   retry=0
t=2620ms TASKS  status=2 assigned=o4b-a   retry=0
t=2620ms OUTPUT seq=0 final=false agent=o4b-a
t=5662ms TASKS  status=0 assigned=        retry=1   (requeue do orquestrador)
VEREDITO cliente: DONE=false chunk_final=false requeue_injetado=true
```

**B nunca clama.** O requeue com `ownership strength 200` e writer **vivo**
toma o ownership da instância; o claim de B (strength menor) perde a
arbitragem. A task fica **sem dono efetivo** e o cliente nunca recebe nada.
Este é o modo de falha que produz a perda.

### 3.3 Variante `requeue200_ephemeral` (requeue com strength 200, writer morto logo após)

```text
t=2524ms TASKS  status=0 assigned=        retry=0
t=2626ms TASKS  status=1 assigned=o4b-a   retry=0
t=2626ms TASKS  status=2 assigned=o4b-a   retry=0
t=2626ms OUTPUT seq=0 final=false agent=o4b-a
t=5669ms TASKS  status=0 assigned=        retry=1
t=5669ms TASKS  status=1 assigned=o4b-b   retry=1
t=5770ms TASKS  status=2 assigned=o4b-b   retry=1
t=5770ms TASKS  status=3 assigned=o4b-b   retry=1   (DONE)
t=5770ms OUTPUT seq=1 final=false agent=o4b-b
t=5770ms OUTPUT seq=2 final=true  agent=o4b-b
VEREDITO cliente: DONE=true chunk_final=true requeue_injetado=true
```

Aqui o cliente **recebe** — mas o stream de `TaskOutput` mistura as duas
tentativas: `seq=0` é do agente **morto** (A) e `seq=1,2` são de B. Como o
`task_id` é o mesmo, a montagem do artefato aceitaria as duas execuções.

## 4. Causas demonstradas

1. **Perda do terminal**: requeue com `Ownership Strength` superior ao dos
   agentes, com writer do orquestrador **vivo**, retira o ownership dos agentes
   e trava a task — ninguém clama, ninguém publica `DONE`, o cliente não recebe.
2. **Contaminação entre tentativas**: o requeue **reutiliza o `task_id`** e
   apenas incrementa `retry_count`; `TaskOutput` é chaveado por
   `(task_id, seq_num)`, então chunks de execuções diferentes caem na mesma
   sequência. O contrato **não carrega identidade de tentativa** no caminho de
   requeue.

Ambas as hipóteses do `specs/905-otimizacao/o4b/README.md` foram confirmadas
com `publication_handle` por reader.

## 5. Correção implementada nesta etapa (consumidor)

Em `workflow-engine/src/runtime.rs`:

- `validate_attempt_outputs(outputs, assigned_agent)`: se o `DONE` tem
  `assigned_agent`, qualquer chunk de **outro** agente é tratado como tentativa
  obsoleta → `OutputIncomplete::MixedAttempts` e **falha tipada imediata** do nó
  (esperar não resolve; nunca aceitar artefato contaminado).
- `is_obsolete_retry`: um `DONE` com `retry_count` **menor** que o já
  observado para o `task_id` é ignorado como resultado obsoleto.
- Caminho legado sem `assigned_agent` continua aceitando (compatibilidade), sem
  inventar identidade.

Testes: 4 novos (`workflow-engine`: 50 lib + 9 streaming, verdes).

## 6. O que **não** está resolvido

1. **A task travada na variante persistente**: com writer de requeue vivo e
   strength maior que o dos agentes, nenhum agente consegue clamar. Correção
   possível: o requeue **não** deve tomar o ownership de instância em
   processamento (o reaper já relê a malha e não reatribui dono vivo — falta
   garantir isso no caminho de requeue), e/ou a confirmação terminal deve ser
   publicada pelo **engine** a partir de registro durável.
2. **Identidade de tentativa no requeue**: o caminho de requeue precisa produzir
   um `task_id` por tentativa (o engine já deriva `task_id` por tentativa via
   `laya1_task_id`; o requeue legado não).
3. **Confirmação terminal durável pelo engine** (journal + outbox), para que o
   cliente não dependa exclusivamente do `DONE` do agente nem da retenção
   `TransientLocal`.

Esses três itens permanecem como FIX08/FIX09/FIX10 BLOCKED.
