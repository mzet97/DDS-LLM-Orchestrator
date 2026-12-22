# traceability — prompt mestre → artefato → prova

> **Estado real em 2026-12-09:** duas linhas não correspondem ao repositório.
> "M5: telemetria e resultados tipados ... `WorkflowResult`": **não há tipo
> `WorkflowResult` no engine** — o resultado é `Workflow.State` + artefatos do
> journal, e a projeção v2 é `Workflow.PlanMeta`. "M7: README,
> `DECISION_FRONTIER_DAG.json`, rollback": **`DECISION_FRONTIER_DAG.json`
> não existe**; o M7 está parcial (`README_CLOUD_ONLY.md` cobre CLI, variáveis
> e rollback). Ver `tasks.md` §F6/§F8.

| Item do prompt mestre | Artefato desta entrega | Prova |
|---|---|---|
| M0: inventário do `workflow-engine`, IDL, perfis QoS, legados | `AS_IS.md`, `LEGACY_INVENTORY.md`, `MIGRATION_MATRIX.md` | leitura de código/IDL; hashes em `LEGACY_FREEZE_MANIFEST.json` |
| M0: preservar hashes/lineage T900–T912 | `LEGACY_FREEZE_MANIFEST.json` | SHA-256 por arquivo + contagem por diretório |
| M0: verificar documentação do `gpt-6-luna` | `AS_IS.md` (nota: sem snapshot fixável; `model_reported`) | R11 |
| M1: parser de tags + `WorkflowRequest` | `luna-planner::tags`, `::request` | F2 |
| M1: `#qos` ausente bloqueia; `local_only` bloqueia API | gate de política | F2 |
| M1: override de QoS por nó só em `user_dag` | compilador + política | F2/F4 |
| M2: cliente Luna Rust, `PlannerBackend`, prompt versionado | `frontier-openai`, `luna-planner::backend`, `::prompt` | F3 |
| M2: sem tools/memória/web; `store:false`; schema estrito | corpo da requisição inspecionado em teste | F3 |
| M3: validação de DAG em Rust | `dag::validate_candidate` (autoridade) + `compiler` | F4 |
| M3: `ExecutionPlan` imutável com hash | `ExecutionPlan` + `plan_hash` + `plans` | F4/F5 |
| M4: integrar ao `workflow-engine` sem duplicar dispatch/claim/monitor | `runtime.rs` adaptado; sem novo scheduler | F5 |
| M4: `plan_only` com 0 Tasks em DDS real | gate de aprovação | F5 |
| M4: materializar `input_refs`, fan-out/fan-in | store de artefatos (ADR-05) | F5 |
| M5: telemetria e resultados tipados | log + auditoria + `WorkflowResult` | F6 |
| M6: matriz de aceitação | `tests.md` + matriz | F7 |
| M7: README, `DECISION_FRONTIER_DAG.json`, rollback | F8 | F8 |
| Regra: não treinar; sem Python em produção | `LEGACY_INVENTORY.md` + `cargo tree` | F7 |
| Regra: Luna fora de EXP1–EXP4 | escopo + ausência de dependência | F7 |
| Regra: sem commit/tag sem aprovação | `tasks.md` F8 | F8 |
