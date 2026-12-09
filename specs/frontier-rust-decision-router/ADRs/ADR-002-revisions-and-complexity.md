# ADR-002 — Revisões numéricas e âmbito da complexity

## Decisão

- `policy_revision: u32 = 7` para `POLICY_V7`. Evidência: vetor golden
  `decision-full` usa `policy_revision: 7` com `questions_revision: 2`
  (`WorkflowPlanning.digest_vectors.json:643-646`), e as fixtures do
  validador usam `policy_revision: 7` (`decision_validator.rs:25`).
  O router exige `intent.policy_revision == 7`, `intent.questions_revision == 2`
  e `intent.capability_catalog_revision == 1`; divergência →
  `DS_ERROR / RC_SCHEMA_MISMATCH`, nunca decisão OK.
- `questions_revision = 2` sempre (QUESTIONS_V1 byte-intacto, só leitura
  histórica; o router nem o contém).
- Complexity de SAÍDA do router: **1..3** (prompt mestre §2). O Q12 canónico
  define 0..3 para rotulagem; o gold curado v5.1 rejeita 0. Uma resposta da
  API com complexity 0 é rejeitada localmente como
  `RC_POLICY_VIOLATION` (sem publicar decisão OK): 0 significaria "trivial
  atómico", que no âmbito DDS sempre exige ao menos a tarefa materializada.
  As definições 0..3 continuam no prompt/policy para o modelo distinguir
  0 de 1; o validador local promove a fronteira para o contrato de saída.
  Divergência consciente e documentada — não é alteração da POLICY_V7,
  é o gate de dataset aplicado na borda (mesmo espírito de
  `curate_quality_v5_1.py:227-228`).

## Consequências

Intenções legadas com `questions_revision=1` não são roteadas pelo novo
router (erro tipado), preservando o caminho histórico para reprodução.
