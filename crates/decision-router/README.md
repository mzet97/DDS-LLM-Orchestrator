# `decision-router`

> **Status:** Experimental / shadow (referência de pesquisa).
> No caminho ativo da dissertação (**ADR-01 / Fase 917**), **o perfil de QoS é sempre escolhido explicitamente pelo chamador** — nunca inferido por IA — e o planejamento DAG ativo vive em [`luna-planner`](../luna-planner/) + [`frontier-runtime`](../frontier-runtime/) sobre [`openrouter`](../openrouter/).

Roteador semântico 100% Rust capaz de consumir `Workflow.Intent` e publicar `Routing.Decision` validado por schema estrito (`POLICY_V7` / `QUESTIONS_REVISION=2`), mantendo `workflow-engine` como autoridade de admissão. Documentação detalhada: [`../../docs/crates/decision-router.md`](../../docs/crates/decision-router.md).

```powershell
# Offline (default, custo zero)
cargo test -p decision-router
cargo run -p decision-router -- --intent-json intent.json

# Shadow DDS (mock)
$env:CYCLONEDDS_STATIC = "1"
cargo run -p decision-router --features dds -- --domain 231 --provider mock
```

Sem `--calibration-revision` idêntica ao `--calibration-pin` do `wf-run`, toda decisão permanece em modo shadow e nada materializa `Tasks`. Nunca entra em `EXT0`–`EXT4`.
