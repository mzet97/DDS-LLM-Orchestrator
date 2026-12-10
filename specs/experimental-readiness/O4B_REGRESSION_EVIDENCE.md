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
- Regressão para **confirmação terminal durável pelo engine** — ainda não
  implementada.
