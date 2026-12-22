# ADR-03 — Catálogo de capacidades revisão 2 (10 rótulos)

**Data:** 2026-12-08 · **Status:** aceito · **Fase:** F0/F1

## Contexto

`plan_proposal_v1.schema.json` e `SYSTEM_PROMPT_LUNA_PLANNER_v1.md` admitem
**10** capacidades: `analysis`, `research`, `rust_refactor`,
`python_refactor`, `unit_testing`, `security_audit`, `code_review`,
`summarization`, `translation`, `general`.

O repositório tem `capability_catalog.rs` com **V1 = 8 rótulos** (sem
`analysis` e sem `general`), congelado como revisão 1 e travado por teste
de paridade contra `questions.py`. `decision.rs`, `eligibility.rs` e
`announce_self` chamam `catalog_v1()` de forma fixa. A coleta humana A1 e a
avaliação Pareto usam os 8 rótulos.

O autor decidiu: o pacote é a fonte da verdade do vocabulário do planejador.

## Decisão

1. Adicionar `V2` ao catálogo: **revisão 2**, rótulos = os 8 de V1 +
   `analysis` + `general`, **sem reordenar nem renomear** os 8 existentes.
2. `V1` permanece intacto (revisão 1) e continua sendo o catálogo do caminho
   Q12/A1.
3. Introduzir `catalog_for(revision: u32) -> Option<Catalog>` e trocar os
   três usos hardcoded por seleção pela **revisão pinada**:
   - `decision.rs::validate` — `policy.catalog_revision` (já existe) passa a
     resolver o catálogo correto;
   - `eligibility.rs` — `validate_announcement`/`is_eligible` recebem a
     revisão do anúncio/intenção;
   - `agent/src/adaptive.rs::announce_self` — anuncia na revisão configurada.
4. O caminho do planejador pina `capability_catalog_revision = 2` na
   `Workflow.Intent`; o caminho do roteador continua em 1.
5. `dag::validate_candidate` valida contra o catálogo da revisão da intenção.

## Consequências

- Um plano com `analysis`/`general` é aceito na revisão 2 e rejeitado na 1
  (teste explícito).
- Agentes que anunciam na revisão 1 não são elegíveis para nós de planos v2, e
  vice-versa — a barreira já compara `capability_catalog_revision`.
- `questions.py` e os rótulos do A1 **não** mudam; a divergência 8 × 10 fica
  documentada como duas revisões coexistentes.

## Alternativas descartadas

- **Restringir o schema do Luna a 8 rótulos**: contradiz o pacote, que é a
  fonte da verdade.
- **Mapa `analysis`/`general` → rótulo V1 na compilação**: perde semântica e
  esconderia a diferença entre planejador e roteador.
