# FAILURE_MODEL

## 1. Semântica preservada

**At-least-once.** Não se afirma exactly-once. `Exclusive Ownership` não é
mutex distribuído; `retry_count` não é fencing token; dedup `(task_id,
seq_num)` não garante idempotência de efeitos externos.

## 2. Taxonomia de falhas

### Infraestrutura

- interrupção de um agente; interrupção simultânea de agentes;
- falha do workflow engine; reinicialização de processos;
- perda temporária de conectividade; retorno de participantes;
- falha durante claim; durante execução; durante publicação de resultado;
- falha antes da persistência do artefato.

### Serviços de LLM

- HTTP 429, 500, 503; timeout; desconexão; SSE interrompido;
- resposta truncada; resposta inválida; conteúdo nulo; latência artificial.

**Nesta etapa só há injeção offline** — nenhum teste provoca indisponibilidade
real em provedor externo.

## 3. Métricas de recuperação (com início e fim definidos)

| Métrica | Início | Fim |
|---|---|---|
| Fault detection time | injeção da falha | primeira detecção pelo monitor |
| Task reassignment time | detecção | task novamente `ASSIGNED` a outro agente |
| Recovery time | injeção | workflow terminal sem falha |
| Recovery success rate | — | proporção de workflows recuperados |
| Task loss rate | — | tasks sem terminal |
| Duplicate execution rate | — | execuções repetidas do mesmo nó |
| Duplicate output rate | — | artefatos duplicados |
| Throughput degradation | — | vazão durante a falha ÷ vazão normal |
| Recovery amplification | — | trabalho extra gerado pela recuperação |
| Custo adicional | — | custo das reexecuções |
| Estado in-doubt | — | workflows marcados `WS_IN_DOUBT` |

## 4. O-4b (REQ-O4B-001)

> **Atualização 2026-12-09.** O texto abaixo descreve o estado **anterior** à
> correção. Hoje o republisher **não é mais no-op** (republica o terminal de
> forma incondicional; `AGENT_ENSURE_TERMINAL=0` desliga), a causa raiz foi
> demonstrada em `O4B_ROOT_CAUSE_REPORT.md` (duas causas) e a regressão do
> republisher foi **isolada com vermelho → verde** (`republish_isolated`).
> O que continua aberto está em `O4B_REGRESSION_EVIDENCE.md`.

Fato verificado (na época): o republisher de estados terminais é **no-op** no cenário real
— o readback do próprio agente já aceita o DONE dele na primeira checagem. A
perda está **adiante**: o leitor do cliente não recebe o DONE **ou** o chunk
final (a condição de término exige **ambos**). Hipótese principal: o requeue do
orquestrador com `ownership strength 200` sobre uma instância que outro agente
já processa, mudando o dono arbitrado nos demais readers.

Plano de investigação:

1. Observador instrumentado em processo dedicado: imprimir, a cada 500 ms, o
   `(status, assigned_agent, writer inferido)` da instância e **todos** os
   chunks de `TaskOutput` com `seq_num` — resolve quem é o dono arbitrado em
   cada reader ao longo do tempo.
2. Cenário com reaper desligado (recuperação só por histórico TransientLocal):
   se o cliente passar a receber, o conflito é o write de requeue.
3. Reavaliar a condição dupla do cliente (DONE + chunk `is_final`).

Critério: teste de regressão reproduzível com **falha antes, causa raiz,
alteração, resultado depois e controles negativos**. Se o teste apenas deixar de
reproduzir o problema sem explicar a causa, a pendência **não** é declarada
resolvida — vira bloqueio documentado.

## 5. Contenção distribuída (EXP-C)

2, 4, 8, 16 e 32 agentes (quando viável); claim simultâneo; falha após claim;
reatribuição; retorno de agente desatualizado; publicação tardia; resultados e
efeitos externos duplicados. Métricas: duplicate execution/output rate, claim
conflicts, tempo de claim, distribuição de tarefas, consistência de estado,
eficiência e recuperação.
