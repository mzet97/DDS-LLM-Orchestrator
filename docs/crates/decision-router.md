# `decision-router` — roteador semântico experimental (shadow/research)

> Crate: `src/rust/crates/decision-router/` · Binário `decision-router` · Dossiê SDD: `specs/frontier-rust-decision-router/`.
> **Status arquitetural:** experimental / shadow. No caminho ativo da dissertação (ADR-01 / Fase 917), **o perfil de QoS é sempre escolhido pelo chamador**, e o planejamento DAG ativo vive em `luna-planner` + `frontier-runtime`.

## Propósito

Substituir a classificação semântica do worker Python legado (Laya) por um roteador 100% Rust capaz de ler `Workflow.Intent` e emitir `Routing.Decision` validado por schema estrito, mantendo `workflow-engine` como autoridade final de admissão (`calibration_pin`).

## Como rodar

```bash
# Modo offline (custo zero, fixture local)
cargo test -p decision-router
cargo run -p decision-router -- --intent-json intent.json

# Shadow DDS com provider mock
CYCLONEDDS_STATIC=1 cargo run -p decision-router --features dds -- --domain 231 --provider mock
```

## Peças principais

- **Contrato e política (`POLICY_V7` / `QUESTIONS_REVISION=2`):** validações estritas de saída JSON antes de emitir `Routing.Decision`.
- **Provedores:** `mock` (offline determinístico) e integração opcional via `frontier-openai` (gated por `--features research-openai`, exigindo `--allow-paid-api` e teto `--budget-micro-usd`).
- **Barreira de segurança:** sem `--calibration-revision` casando com `--calibration-pin` do `wf-run`, toda decisão permanece em modo shadow e nada é materializado em `Tasks`.

## Testes

```bash
cargo test -p decision-router
CYCLONEDDS_STATIC=1 cargo test -p decision-router --features dds -- --test-threads=1
```

## Limites

- Mantido para rastreabilidade experimental e comparação histórica; não faz parte do plano de produção ativo da dissertação (onde o usuário sempre define o QoS e `luna-planner` usa `openrouter`).
- Nunca entra em `EXT0`–`EXT4`.
