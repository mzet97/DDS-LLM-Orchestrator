# ADR-003 — calibration_revision, modos shadow/active e interlock

## Contexto

No validador, `calibration_revision` vazia ou divergente do pin resulta em
`shadow_only=true` e o engine não materializa Tasks. Para um modelo de API
não existe "payload de calibração do SDK" como no Laya; inventar um hash de
calibração seria falso.

## Decisão

- `calibration_revision` do router identifica a CONFIGURAÇÃO de decisão,
  não uma calibração probabilística:
  `frontier:v7:q2:<policy_sha256[..16]>:<questions_digest[..16]>`
  (determinístico, < 64 chars, recomputável do audit).
- Modo `shadow` (default): publica com `calibration_revision = ""`
  (observação pura; engine não materializa; gate `wf-observe tasks_seen=0`).
- Modo `active`: exige `--calibration-revision` igual ao valor calculado E
  o operador deve iniciar o `wf-run` com `--calibration-pin` idêntico.
  Sem os dois lados, permanece shadow — fail-closed por construção.
- Interlock de publicador único: um router por domínio DDS; o router
  registra `producer_id` fixo e deduplica por `request_id` (replay
  TransientLocal não republica nem contradiz).

## Consequências

Promoção shadow→active é ato explícito e auditável do operador, nunca
automático (prompt mestre §12). Rollback = voltar o `--calibration-pin`
(ou parar o router e subir o worker histórico em shadow).
