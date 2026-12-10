# RESILIENCE_VALIDATION_REPORT — M4 (2026-12-09)

## 1. O que foi validado offline

Ver `STREAMING_VALIDATION_REPORT.md`: 9 testes de integridade de stream
(dedup, ordem, contiguidade, chunk final, corte por reinicialização, streams
concorrentes) e 10 testes de cache. Nenhum consumiu crédito.

## 2. O-4b — estado: **BLOQUEADO com causa raiz aberta**

Fatos verificados (histórico em `specs/905-otimizacao/o4b/`):

1. O republisher de estados terminais é **no-op** no cenário real: o readback do
   próprio agente já aceita o `DONE` dele na primeira checagem.
2. A perda está **adiante**: o leitor do cliente não recebe o `DONE` **ou** o
   chunk final — a condição de término do cliente exige **ambos**.
3. Hipótese principal: o requeue do orquestrador com `ownership strength 200`
   sobre uma instância que outro agente já processa, mudando o dono arbitrado
   nos demais readers.
4. O fix atual está **default OFF** (`AGENT_ENSURE_TERMINAL=1` ativa) e não
   provou benefício.

> **Atualização 2026-12-09.** Os itens 1 e 4 deixaram de valer: o republisher
> passou a republicar de forma **incondicional** (o default agora é ligado;
> `AGENT_ENSURE_TERMINAL=0` desliga) e a sua regressão foi **isolada com
> vermelho → verde**. A causa raiz (duas causas) está em
> `O4B_ROOT_CAUSE_REPORT.md`; o que continua aberto — requeue sem ownership e
> regressão da task travada — está em `O4B_REGRESSION_EVIDENCE.md`.

**Não houve execução nesta etapa.** A investigação exige observador
instrumentado em processo dedicado (dono arbitrado por reader ao longo do tempo
+ todos os chunks com `seq_num`), que não foi construído.

## 3. Injeção de falhas offline

O plano previa injeção de falhas de infraestrutura e de serviço LLM (429, 500,
503, timeout, desconexão, SSE interrompido, resposta truncada, inválida,
conteúdo nulo, latência artificial). **Nenhum cenário foi executado nesta
etapa**; o que existe é:

- suíte do `openrouter` com servidor mock (`tests/mock_server.rs`, 19 testes)
  cobrindo retry, erro de servidor e corte de stream;
- testes de falha tipada na montagem do artefato.

## 4. Semântica preservada

At-least-once; `Exclusive Ownership` ≠ mutex; `retry_count` ≠ fencing token;
dedup `(task_id, seq_num)` ≠ idempotência de efeitos externos. Nenhuma
afirmação de exactly-once foi feita.

## 5. Pendências

- Observador instrumentado do O-4b e teste de regressão com causa raiz.
- Harness de injeção de falhas offline (infraestrutura e serviço LLM).
- Métricas de recuperação com início e fim definidos (ver `FAILURE_MODEL.md`).
