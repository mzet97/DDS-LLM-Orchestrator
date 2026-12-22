# Design — crates/decision-router (lib + bin)

```text
Workflow.Intent (DDS, DdsWorkflowSpace)
  └─ dds.rs (feature dds) ── DecisionRouter::process_intent
       ├─ deduplica request_id, expiração, revisões pinadas (7/2/1)
       ├─ policy::render_system_prompt (POLICY_V7 verbatim, digest no boot)
       ├─ provider::DecisionProvider
       │    ├─ MockProvider (offline, default)
       │    └─ OpenAiProvider (Responses, strict schema, store:false,
       │       retries 429-temp/5xx com backoff, budget, custo)
       ├─ Q12Decision::from_json_str (serde estrito + faixas)
       ├─ wire::ok_decision / error_decision (ADR-001, digest documental)
       └─ audit JSONL (prompt_hash, tokens, custo, hashes) → publica
Routing.Decision → workflow-engine::validate → (shadow|materializa)
```

Módulos: `contract` (Q12), `policy` (POLICY_V7 + Q12 + digest de perguntas),
`schema` (JSON Schema), `digest` (payload_hash documental), `wire`
(mapeamento + DS_ERROR), `provider/` (trait + OpenAI), `router` (máquina de
estados), `audit`, `config` (clap), `eval` (métricas Pareto offline),
`dds` (feature-gated), `main` (bin; `--intent-json` offline sem DDS).

Dependências: só as já travadas no workspace (tokio/serde/clap/sha2) +
reqwest 0.12.28 (rustls) já presente no lock via crates irmãs. Zero IDL nova,
zero tópico novo, zero alteração em workflow-engine/dds-contract.
