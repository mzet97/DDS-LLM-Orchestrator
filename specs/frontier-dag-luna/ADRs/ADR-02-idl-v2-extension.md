# ADR-02 — Extensão do contrato: módulo `dds_llm_workflow_v2` com tópicos novos

**Data:** 2026-12-08 · **Status:** aceito · **Fase:** F0/F1

## Contexto

O contrato v1 (`WorkflowPlanning.idl`, módulo `dds_llm_workflow_v1`) não tem
onde carregar: diretivas do usuário (modo, paralelismo, formato de saída,
aprovação, privacidade), QoS por nó, `final_node_id`, `source` de
`input_refs`, tipos de saída, estado de aprovação, nem o resultado final.
Todas as structs v1 são `@final`, consumidas pelo worker Python e pela
barreira do agente; alterar campos muda TypeIds e quebra leitores.

O autor autorizou mudança de IDL "do que precisa". O prompt mestre exige
extensão **versionada, sob ADR, com testes de compatibilidade**, e proíbe
alterar IDL em silêncio.

## Decisão

1. **Nenhum struct, enum ou ordinal v1 é alterado.** `WorkflowPlanning.idl`,
   `WorkflowPlanning.schema.json` e `WorkflowPlanning.digest_vectors.json`
   permanecem byte-idênticos (hashes em `LEGACY_FREEZE_MANIFEST.json`).
2. Novo arquivo `idl/WorkflowPlanningV2.idl`, módulo **`dds_llm_workflow_v2`,
   autocontido** (sem referência a tipos v1, porque cada IDL é compilado
   separadamente), com **4 tópicos novos**:
   - `Workflow.Request` (chave `request_id`) — projeção de
     `workflow-request.v1`;
   - `Workflow.PlanMeta` (chaves `workflow_id`, `plan_revision`) — o que v1
     não carrega: `final_node_id`, `plan_hash`, `prompt_hash`, `policy_hash`,
     `catalog_hash`, `planner_model`, `approval_state`, e por nó
     `effective_qos_profile`, `endpoint_profile_id`, `input_refs` com
     `source`, `output_types`;
   - `Workflow.Approval` (chaves `workflow_id`, `plan_revision`);
   - `Workflow.Result` (chaves `workflow_id`, `plan_revision`) — projeção de
     `workflow-result.v1`.
3. **Campos enum-like usam `long` com ordinal documentado**, seguindo a
   emenda 3 do v1; nenhum enum novo é declarado (evita colisão de literais
   entre módulos e simplifica o gerador).
4. `build.rs` passa a compilar o novo IDL e a incluir os tipos v2 nas listas
   de `qualify_type_names`/`inject_type_metadata`.
5. Fixtures próprias: `WorkflowPlanningV2.schema.json` e
   `WorkflowPlanningV2.digest_vectors.json`, com teste próprio
   (`tests/workflow_planning_v2_fixture.rs`) que reproduz os vetores em Rust e
   trava IDL↔fixture↔mock. O invariante `vectors.len() == 16` e
   `cases.len() == structs.len()` do v1 **não** é tocado.
6. `Workflow.Plan`/`Workflow.State` v1 continuam sendo a fonte da barreira
   do agente; `PlanMeta` é superconjunto correlacionado por
   `(workflow_id, plan_revision)` e amarrado por `plan_hash`. O engine
   permanece o único writer.

## Consequências

- **Sem idlc neste host** (F0): `inject_type_metadata` não encontra blobs
  `.c` para os tipos v2 e emite `cargo:warning`, sem falhar o build. Os
  tópicos v2 ficam restritos a pares Rust; nenhum leitor C++/Python os
  consome. Se um dia forem consumidos por C++/Python, é obrigatório regenerar
  os `.c` com idlc e revalidar o matching XTypes.
- Adicionar struct v2 exige um vetor golden v2 no mesmo commit (invariante
  análogo ao v1).
- `dds-dataspace` ganha uma **trait separada** (`WorkflowSpaceV2Api`) em vez
  de estender `WorkflowSpaceApi`, para não quebrar implementadores v1.

## Alternativas descartadas

- **Campos aditivos em structs v1**: quebra `@final`/TypeIds e o worker Python.
- **Reutilizar `Workflow.Plan` para tudo**: perde QoS por nó, `final_node_id`
  e `source` de `input_refs`, que são requisitos do pacote.
