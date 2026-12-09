# ADR-001 — Mapeamento Q12 v2 → RoutingDecision (sem mudar a IDL)

## Contexto

O contrato DDS (`WorkflowPlanning.idl:250-277`) não possui campos
complexity/urgency/needs_planning. O worker Python resolve isso em
`decide.py:188-224`: `priority_score = urgency_expected`,
`priority_probabilities` = distribuição de urgency,
`requires_planning_probability` = probabilidade de planning,
probabilidades discretas do modelo viram distribuições no wire.

## Decisão

Mapeamento determinístico do roteador (saída Q12 discreta e validada):

| Q12 | Wire |
|---|---|
| `qos_profile` (índice na ordem QOS_PROFILES) | `qos_profile` = ordinal QosIntent; `qos_probabilities` = one-hot nos 5 perfis (escolhido 1.0, demais 0.0, cada perfil 1×) |
| `needs_planning` | `requires_planning_probability` = 1.0 / 0.0 |
| `urgency` 0..2 | `priority_probabilities` = one-hot [LOW, NORMAL, HIGH]; `priority_score = urgency as f64` |
| `complexity` 1..3 | NÃO vai ao wire (não existe campo); registrado no audit e no `evidence_digest` |
| `cap__<label>` (8, ordem do catálogo v1) | `capability_probabilities` = 8 entradas, probability 1.0/0.0, `answer_confidence` 1.0 |
| — | `confidence = answer_confidence = 1.0` (codificação discreta, NÃO probabilidade calibrada — documentado no audit como `discrete_encoding`) |

`decision_id = "dec-" + request_id` (truncado com sufixo hash se > 64),
`producer_id = "decision-router-rust"`, `model_id` = modelo reportado,
`checkpoint_revision` = eco da intent, `valid_until = min(now+ttl, deadline)`,
`payload_hash` = digest documental (ADR-004).

## Alternativas rejeitadas

- Alterar a IDL para adicionar complexity/urgency: viola o freeze de
  contrato e exige lockstep C++/Python; ganho científico nulo.
- Derivar prioridade de `max(urgency, complexity-1)`: inventa semântica que
  o worker histórico não tinha e muda o argmax 1/5/10 sem evidência.
- Enviar probabilidades "suaves" fabricadas (ex.: 0.9/0.1): finge calibração
  que não ocorreu; proibido pelo prompt mestre.

## Consequências

O validador aceita (somas = 1, argmax consistente, limiar 0.5 separa
capabilities). Complexity continua avaliável no A1 (eixo próprio) e
auditável, mas não afeta prioridade — igual ao caminho histórico.
