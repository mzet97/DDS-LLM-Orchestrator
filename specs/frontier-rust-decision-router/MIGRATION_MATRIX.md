# MIGRATION_MATRIX — antes → depois (strangler, sem reescrita destrutiva)

| Capacidade | Antes (Laya Python) | Depois (decision-router Rust) |
|---|---|---|
| Receber intenção | `space.py` assina `Workflow.Intent` | `dds.rs` assina o mesmo tópico via `DdsWorkflowSpace` |
| Classificar | Laya SDK / Unsloth local (GPU) | OpenAI Responses `gpt-6-luna` (HTTPS só na borda) |
| Política | `policy_v7.py` + `questions.py` executados | `policy.rs` port Rust byte-equivalente (digest testado) |
| Publicar | `decide.py` → `Routing.Decision` | `wire.rs` → mesmo tipo, mesmo `payload_hash` documental |
| Validar | `workflow-engine::validate` | inalterado (autoridade final) |
| Materializar | engine + journal SQLite | inalterado |
| Shadow | calibration vazia | `--mode shadow` (default) idem |
| Segredos | checkpoint SHA | `OPENAI_API_KEY` só ambiente |
| Custo | GPU local | USD auditável por decisão (audit JSONL) |
| EXP1–EXP4 | backend determinístico | inalterados, sem API externa |

Rollback: parar o router, subir o worker histórico em shadow
(LEGACY_LAYA_INVENTORY.md). Nenhum dado DDS muda de formato.
