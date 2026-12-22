# RISK_REGISTER — Frontier DAG (F0)

| # | Risco | Classe | Mitigação | Status |
|---|---|---|---|---|
| R1 | Tipos v2 sem blobs `.c` (idlc ausente) ⇒ sem metadados XTypes | P1 | Tópicos v2 só entre pares Rust; documentado em ADR-02; nenhum leitor C++/Python | **Materializado em F0** |
| R2 | Invariante `cases.len() == structs.len()` / `vectors.len() == 16` do v1 | P0 | Não tocar fixtures v1; v2 ganha fixtures e teste próprios | Controlado |
| R3 | Planner não determinístico + `recover_from_journal` replanejando | P0 | Persistir `ExecutionPlan` e reidratar (ADR-04); teste de restart | Aberto até F5 |
| R4 | Nó multi-saída trava em silêncio | P1 | Corrigir `on_done`/`tick_watch_tasks`; falha tipada em vez de stall | Aberto até F5 |
| R5 | Catálogo v2 toca `decision.rs`, `eligibility.rs`, `announce_self` | P0 | Seleção por revisão pinada; caminho Q12 permanece em rev 1; testes por revisão | Aberto até F1/F5 |
| R6 | Gate de shadow: sem `--calibration-pin` nada executa | P1 | Interlock explícito dos dois lados; RUNBOOK | Aberto até F5 |
| R7 | Custo do planner fora do orçamento do journal | P1 | `planner_calls` + reserva + teto em micro-USD (ADR-08) | Aberto até F3/F5 |
| R8 | Aprovação não tem status em `WorkflowStatus` v1 (ordinais congelados) | P1 | Estado de aprovação em `PlanMeta`; v1 em `WS_WAITING_PLAN` | Aberto até F5 |
| R9 | Prazo 03/03/2027 compete com O-4b e EXP1–EXP4 | P0 | Time-box por fase; nenhuma fase bloqueia o caminho crítico; Luna fora de EXP1–EXP4 | Monitorado |
| R10 | Árvore Git suja pré-existente | P1 | Nenhum commit/tag automático; higienização com o autor | Controlado |
| R11 | Deriva do modelo remoto (sem snapshot fixável) | P2 | Registrar `model_reported` + hashes; não afirmar reprodutibilidade | Aberto até F3 |
| R12 | Ambiente Windows/SMB | P1 | `CYCLONEDDS_STATIC=1`, `CARGO_TARGET_DIR` local, domínios ≤232, `--test-threads=1`, JSON sem BOM | Controlado |
| R13 | Falha pré-existente `journal::tests::reopen_after_drop_keeps_decisions_and_lock_is_reusable` (usa `/proc/{pid}`) | P2 | Não "consertar"; é comportamento esperado no Linux (CI de referência) | Registrado |
| R14 | `ToolRejected` (gate V10) impede `action=tool` do pacote | P1 | Manter rejeição tipada no MVP; V10 é escopo adicional | Decisão #3 |
