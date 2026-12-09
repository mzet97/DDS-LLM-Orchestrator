# ADR-01 — Autoridade de QoS é a tag do usuário; destino do decision-router

**Data:** 2026-12-08 · **Status:** aceito (ratificação do autor pendente) · **Fase:** F0

## Contexto

Dois artefatos de 2026-12-08 se contradizem no eixo mais sensível do sistema:

- `HANDOFF_DECISION_ROUTER_RUST_2026-12-08.md` (16:44) entrega uma crate em
  que **o modelo escolhe o QoS**: `RoutingDecision.qos_profile` é descrito no
  IDL como "escolha única do Laya" e o ADR-001 do roteador mapeia a saída de
  Luna para as distribuições desse campo.
- `PACOTE_SDD_FRONTIER_LUNA_DAG_QOS_RUST` (19:13, posterior) determina que
  **o modelo nunca escolhe QoS**: `#qos` vem da tag do usuário, o system
  prompt proíbe o campo e o documento afirma que Q12/POLICY_V7 deixa de
  governar a seleção de QoS.

O autor confirmou o pacote como fonte da verdade.

## Decisão

1. **QoS é do usuário e da plataforma.** A tag `#qos` é obrigatória para
   executar; o Rust valida, aplica autoridade administrativa e anexa os
   perfis ao plano compilado. Nenhum caminho de produção publica QoS
   escolhido por modelo.
2. **A admissão continua usando `Routing.Decision`**, mas publicada por um
   **produtor Rust determinístico** derivado da tag: `qos_probabilities`
   one-hot no perfil escolhido, `qos_profile` = argmax, `priority_probabilities`
   one-hot em NORMAL (o mapper já força `admission_priority=10` em CRITICAL),
   `requires_planning_probability=1.0`, `confidence`/`answer_confidence`=1.0
   (codificação discreta, não probabilidade calibrada),
   `capability_probabilities` vazio (capabilities passam a ser por nó),
   `model_id="policy:user-tag:v1"`, `producer_id="rust-policy-gate"`.
3. `decision-router` fica **estacionado**: não apagado, não promovido, sem
   commit, fora do caminho de produção. Permanece disponível como braço de
   comparação na avaliação Pareto sobre o A1 humano (RQ5), que é experimento
   separado de EXP1–EXP4.
4. `questions.py` e `policy_v7.py` permanecem congelados e não são
   reaproveitados pelo planejador.

## Consequências

- O caminho `on_decision` → `validate` → `qos_mapper` → `admit_workflow`
  é reutilizado sem alteração de forma; muda apenas **quem** publica a decisão.
- `validate()` continua exigindo `calibration_pin` para sair de shadow: o
  operador precisa iniciar `wf-run` com o pin determinístico (ADR-03 do
  roteador, mesma mecânica de interlock).
- O capítulo de roteamento adaptativo da tese passa a descrever o roteador
  como artefato de pesquisa/comparação, não como componente de produção.
- Risco: `DecisionPolicy.catalog_revision` precisa aceitar a revisão 2
  (ADR-03) sem quebrar o caminho Q12 em revisão 1.

## Alternativas descartadas

- **Estender `RoutingDecision` com um campo "escolhido pelo usuário"**: mudaria
  struct `@final` v1 e quebraria o worker Python e a barreira.
- **Novo caminho de admissão sem `Routing.Decision`**: criaria um segundo
  scheduler/fluxo de admissão, proibido pelo pacote.
