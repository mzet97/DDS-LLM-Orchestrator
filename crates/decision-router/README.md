# decision-router

Frontier Decision Router 100% Rust do DDS-LLM-Orchestrator: substitui a
decisão semântica do worker Python (Laya) por `gpt-6-luna` via OpenAI
Responses API, sob `POLICY_V7` / `QUESTIONS_REVISION=2`, publicando
`Routing.Decision` nos contratos DDS existentes. O `workflow-engine`
continua sendo a autoridade de admissão. Dossiê SDD:
`../../specs/frontier-rust-decision-router/`.

```powershell
# offline (default, custo zero)
cargo test -p decision-router
cargo run -p decision-router -- --intent-json intent.json

# shadow DDS
$env:CYCLONEDDS_STATIC='1'
cargo run -p decision-router --features dds -- --domain 231 --provider mock

# live (só com autorização): OPENAI_API_KEY no ambiente
cargo run -p decision-router --features dds -- --domain 231 `
  --provider openai --allow-paid-api --budget-micro-usd 100000
```

Modo `active` exige `--calibration-revision` idêntica ao `--calibration-pin`
do `wf-run` (ADR-003). Sem isso, tudo é shadow e nada materializa Tasks.
API nunca entra em EXP1–EXP4. Estado: candidato não promovido
(`LIVE_API_NOT_TESTED`, A1 humano pendente).
