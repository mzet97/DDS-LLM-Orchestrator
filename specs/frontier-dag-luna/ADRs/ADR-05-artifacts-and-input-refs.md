# ADR-05 — Store de artefatos e binding de `input_refs`

**Data:** 2026-12-08 · **Status:** aceito · **Fase:** F0/F5

## Contexto

Hoje o runtime **não** passa artefatos entre nós: `publish_plan` grava
`inputs: []` e `tick_scheduler` publica a Task com o `prompt_template` do nó.
`on_done` recebe apenas a primeira saída declarada e seu hash. O pacote exige
que `input_refs` sejam resolvidos sobre artefatos de predecessores, com
`source=user` (chaves `intent`, `attachment_N`) e `source=node`
(predecessor + `output_key` declarado), **sem** `eval`, JSONPath livre ou
shell gerado pelo LLM.

## Decisão

1. Nova tabela `artifacts(workflow_id, node_id, attempt, output_name,
   content_ref, content_hash, byte_count, source_task_id, created_ns)` com
   chave única `(workflow_id, node_id, attempt, output_name)`.
2. Conteúdo gravado de forma endereçada por hash em
   `<journal-dir>/artifacts/<sha256>`, limitado por `max_output_bytes`
   (1 MiB). O conteúdo **não** vai para os tópicos DDS (evita payload
   indiscriminado na malha).
3. `on_done` passa a registrar **todas** as saídas declaradas: as saídas
   `is_final` de `TaskOutput` são concatenadas e mapeadas para o único nome
   declarado quando houver só um; com múltiplos nomes declarados, cada nome
   precisa de uma saída correspondente — a falta é `InvalidOutput` ⇒ nó
   FAILED com `RC_OUTPUT_INVALID` (nunca stall silencioso).
4. Na materialização, o prompt da Task é `prompt_template` + um **bloco
   estruturado e delimitado** com as entradas resolvidas (nome, origem, hash e
   conteúdo/artefato), na ordem declarada. Nenhuma interpolação livre: o
   bloco é texto literal montado pelo Rust.
5. `Workflow.Plan` v1 passa a publicar `inputs` (`InputRef` por predecessor);
   `Workflow.PlanMeta` v2 publica `input_refs` com `source` e
   `output_types`.
6. Referências `source=user` só aceitam chaves efetivamente disponibilizadas
   pelo Rust (`intent`, `attachment_0..N`); qualquer outra é rejeitada na
   compilação.

## Consequências

- O nó de consolidação recebe os artefatos reais dos ramos (fan-in verificável
  em teste DDS).
- `on_done` deixa de engolir erros: `tick_watch_tasks` precisa tratar
  `InvalidOutput` como falha de nó, não como `Err(_) => {}`.
- Artefatos ocupam disco sob `--journal-dir`; limite por nó de 1 MiB.

## Alternativas descartadas

- **Publicar artefatos em `TaskOutput`/`Context.*`**: mistura semântica de
  tópicos e aumenta o payload na malha.
- **Resolver `input_refs` por template de texto do LLM**: é interpolação
  arbitrária, proibida pelo pacote.
