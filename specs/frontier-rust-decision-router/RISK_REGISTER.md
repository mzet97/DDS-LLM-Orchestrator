# RISK_REGISTER — Frontier Rust Decision Router (2026-12-08)

| ID | Sev | Risco | Mitigação nesta entrega |
|---|---|---|---|
| R-01 | P0 | Q12 tem complexity/urgency/needs_planning; `RoutingDecision` não → mapeamento inventado muda semântica do validador | ADR-001: mapeamento determinístico mínimo, espelhando `decide.py` (urgency→prioridade), testado contra `validate` real |
| R-02 | P0 | `calibration_revision` vazia/divergente = shadow eterno, nada materializa | ADR-003: modo active exige revision explícita + procedimento de pin no `wf-run`; default shadow |
| R-03 | P0 | `Reject`/`Error` do validador caem em fallback pré-autorizado e podem criar Tasks | Router só publica decisão OK validada localmente ou DS_ERROR tipado; fallback continua sendo decisão do engine/intent (`fallback_template_id` vazio = rejeição) — sem alteração do engine nesta entrega, registrado como comportamento herdado |
| R-04 | P0 | Provider/model no handoff não ratificado; orientador não aprovou Opção A/RQ5 | Prompt mestre fixa OpenAI Luna; entrega é candidata NÃO promovida; cutover exige aprovação (M7 bloqueado) |
| R-05 | P1 | Pin `questions_digest(2)=3f8d…ad35a` não recomputado na auditoria | Teste Rust assert fail-fast (REQ-FR-007); mismatch bloqueia M3 |
| R-06 | P1 | `POLICY "v7"` (string) → `policy_revision: u32` sem mapa auditado | ADR-002: 7, confirmado pelo vetor golden `decision-full` (policy_revision=7) |
| R-07 | P1 | Complexity: Q12 aceita 0, gold v5.1 rejeita 0, prompt mestre exige 1..3 | ADR-002: saída do router 1..3 (0→rejeição tipada local, nunca publicada como OK) |
| R-08 | P1 | Árvore git suja pré-existente em arquivos "congelados" (branch t912) | Não commitar por cima; inventário em LEGACY_LAYA_INVENTORY.md; autor decide proveniência |
| R-09 | P1 | Sem snapshot datado de `gpt-6-luna` → drift silencioso do modelo | Registrar `model_reported` por resposta no audit; reexecutar A1 antes de qualquer promoção |
| R-10 | P1 | Custo/latência de API pode contaminar EXP1–EXP4 | Router fora do caminho EXP1–EXP4; nenhum experimento confirmatório chama a API (REQ-FR-011) |
| R-11 | P2 | Formato `Retry-After`, payloads refusal/incomplete só documentais | Parser defensivo (header segundos ou HTTP-date via reqwest; content types tipados); mocks cobrem os formatos documentados |
| R-12 | P2 | `reqwest` TLS: lock tem rustls+native via outros crates | Crate usa `default-features=false + rustls-tls` (reqwest 0.12.28 já no lock) |
| R-13 | P2 | Anti-drift DDS não cobre WorkflowPlanning; bounds string perdidos no codegen | Zero mudança de IDL; reuso dos tipos existentes (REQ-FR-004) |
| R-14 | P2 | ROADMAP para na fase 700 vs specs 800–912 | Dossiê novo próprio (`frontier-rust-decision-router`), sem reutilizar pastas históricas |

Bloqueios de cutover (M7): aprovação do orientador, A1 humano adjudicado,
orçamento de API autorizado. Até lá: `READY_SHADOW` no máximo.
