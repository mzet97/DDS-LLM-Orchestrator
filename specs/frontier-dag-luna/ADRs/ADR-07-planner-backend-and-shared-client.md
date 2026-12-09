# ADR-07 — `PlannerBackend` e cliente OpenAI compartilhado

**Data:** 2026-12-08 · **Status:** aceito · **Fase:** F0/F2/F3

## Contexto

O pacote pede uma trait `PlannerBackend` desacoplada de provider, com
`gpt-6-luna` como implementação inicial e `store:false`, Structured Outputs
estrito, sem tools. O repositório já tem:

- `workflow_engine::engine::Planner` — trait **síncrona**
  (`plan(&PlanRequest) -> Result<PlanCandidate, String>`), chamada de dentro do
  runtime tokio; `LlmHttpPlanner` resolve isso com uma thread dedicada e um
  runtime `current_thread` (`block_on` no reactor panica);
- `decision-router::provider::openai` — cliente da Responses API já testado
  (retries, budget, refusal/incomplete, SSRF, redação de segredo, audit).

## Decisão

1. Nova crate `crates/frontier-openai` com o cliente da Responses API
   (transporte, retries, budget, erros tipados, redação, SSRF), **extraído** de
   `decision-router`; `decision-router` passa a depender dela e **deve
   continuar com seus 38 testes + loopback verdes**.
2. Nova crate `crates/luna-planner` com o domínio:
   `tags`, `request`, `prompt`, `backend`, `compiler`, `audit`, `catalog`,
   e o binário `luna-submit`.
3. `PlannerBackend::propose(PlannerInput) -> Result<PlanProposal, PlannerError>`
   é **assíncrona** e independente de provider; `OpenAiLunaBackend` e
   `MockBackend` implementam.
4. Um adaptador `LunaPlannerAdapter` implementa a trait **síncrona**
   `workflow_engine::engine::Planner`, convertendo `PlanProposal` em
   `PlanCandidate` — ou seja, `PlannerBackend` não é a trait do engine; é a
   seam interna do planejador, e o engine continua vendo `Planner`.
5. `PlanRequest` ganha campos **aditivos** (diretivas, revisão do catálogo,
   limites, budget, chaves de entrada disponíveis). `PlanCandidate` permanece
   o tipo de saída do engine; `planner_tokens` continua alimentando o
   orçamento agregado.
6. O adaptador usa thread dedicada + runtime `current_thread` (mesmo padrão de
   `planner_http.rs`) para não bloquear o reactor.
7. Nenhuma chamada de rede em teste; `base_url` só HTTPS, exceto loopback.

## Consequências

- Um segundo cliente HTTP pago no workspace é evitado.
- Trocar de provider depois não toca em contratos nem no compilador.
- `decision-router` fica acoplado a `frontier-openai` (aceitável: está
  estacionado, e seus testes continuam sendo o gate).

## Alternativas descartadas

- **Fazer `luna-planner` depender de `decision-router`**: acoplaria um
  artefato estacionado ao caminho de produção.
- **Tornar `Planner` assíncrona**: muda a trait do engine e todos os seus
  implementadores, sem necessidade para o MVP.
