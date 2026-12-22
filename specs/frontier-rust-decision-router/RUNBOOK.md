# RUNBOOK — decision-router

Pré-requisitos: Rust do workspace; para DDS neste workspace (SMB/CIFS),
`CYCLONEDDS_STATIC=1` e `CARGO_TARGET_DIR` em FS local. Sem Python.

## Offline (default, custo zero)

```powershell
$env:CARGO_TARGET_DIR="$env:USERPROFILE\.cache\tese-rust-target"
cd src\rust
cargo test -p decision-router
cargo run -p decision-router -- --intent-json intent.json   # provider mock
```

## Shadow DDS (observa, não materializa)

```powershell
$env:CYCLONEDDS_STATIC='1'
cargo run -p decision-router --features dds -- --domain 231 --provider mock
# com API (só com autorização de gasto):
$env:OPENAI_API_KEY='...'   # nunca em arquivo/commit/log
cargo run -p decision-router --features dds -- --domain 231 `
  --provider openai --allow-paid-api --budget-micro-usd 100000
# gate: wf-observe deve reportar tasks_seen=0 e decisões shadow_only
```

## Active (dois lados, ADR-003)

1. Calcule a calibration esperada: o binário recusa active divergente e
   imprime a esperada na mensagem de erro (ou ver `calibration_revision_for`).
2. Router: `--mode active --calibration-revision <rev>`.
3. Engine: `wf-run --calibration-pin <rev>` idêntico.
Sem os dois lados iguais, tudo permanece shadow — por construção.

## Sinais de saúde

Audit JSONL (`--audit-path`): uma linha por intenção com `status`
DECIDED/ERROR/ABSTAINED, `reason_code`, tokens, `cost_usd_micro`,
`questions_digest` (deve ser 3f8d…ad35a) e `prompt_hash` (nunca o texto).
USD/1000 decisões = soma(`cost_usd_micro`)/n × 1000 / 1e6.
