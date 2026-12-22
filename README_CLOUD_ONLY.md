# Caminho cloud-only (OpenRouter) — build, run, orçamento e rollback

Estado: **implementado, promoção bloqueada** (ver
`specs/frontier-dag-luna/PROMOTION_STATE.json`). Nenhum resultado de
campanha é afirmação desta entrega.

## 1. Pré-requisitos

- Rust ≥ 1.85 (testado com 1.95.0), `CYCLONEDDS_STATIC=1` para tudo que usa
  DDS, `CARGO_TARGET_DIR` **fora** de CIFS/SMB.
- Sem GPU, sem Python e sem `llama-server` no caminho ativo.
- Chave da OpenRouter: variável de ambiente `OPENROUTER_API_KEY` **ou**
  `src/rust/.env` (nunca versionado). A chave nunca vai para argumento, log,
  prompt ou commit.

## 2. Build e testes

```powershell
$env:CARGO_TARGET_DIR="$env:USERPROFILE\.cache\tese-rust-target"
$env:CYCLONEDDS_STATIC="1"
Set-Location src\rust
cargo fmt --all -- --check
cargo clippy -p openrouter -p luna-planner -p workflow-engine -p agent -p frontier-runtime --all-targets --features dds -- -D warnings
cargo test -p openrouter -p luna-planner -p workflow-engine
cargo test -p agent -p frontier-runtime --features dds -- --test-threads=1
```

## 3. Catálogo de modelos e tiers

`src/rust/config/models.openrouter.toml` (sem chave e sem preços):

| Tier | Modelo pedido | Observação |
|---|---|---|
| low | `deepseek/deepseek-v4.1-flash-1017` | |
| medium | `z-ai/glm-5.3` | |
| advanced | `moonshotai/kimi-k3.1-pro` | |
| ultra | `~google/gemini-carbon-latest` | alias móvel; `resolved_model` fixado no catálogo |
| planner | `openai/gpt-6-luna` | só o planejador Luna |

O modelo de cada nó **nunca** vem do texto do LLM: o tier é proposto pelo Luna
e o Rust resolve o modelo pelo catálogo. Tier do usuário é imutável; não há
fallback entre tiers.

O tier viaja no wire (W4): `Workflow.TierDirective` (tier do usuário por
request, imutável para o modelo) e `Workflow.NodeTiers` (tier/modelo por nó do
plano congelado), no módulo `dds_llm_workflow_v3` — overlay aditivo, sem
alterar nenhum tópico v1/v2. A diretiva publicada na malha prevalece sobre
`--tier`.

## 4. Rodar o runtime (planejador + execução)

```powershell
# 1) runtime de fronteira (planner Luna via OpenRouter)
cargo run -p frontier-runtime --features dds --bin luna-run -- `
  --domain 216 --planner luna --intent-file pedido.json `
  --calibration-pin frontier:dag:qos-tag:v1 --catalog-revision 2 `
  --catalog config/models.openrouter.toml --tier medium `
  --allow-paid-api --budget-micro-usd 500000 --journal-dir C:\tmp\luna-journal

# 2) agente (inferência cloud)
cargo run -p agent --features dds -- --dds-domain 216 --agent-id agent-01 `
  --engine cloud --allow-paid-api --cloud-budget-microusd 1000000 `
  --catalog-revision 2 --telemetry-jsonl C:\tmp\agent-telemetry.jsonl
```

`--telemetry-jsonl` (opcional) grava **uma linha JSON por inferência**, com
allowlist de campos (`request_id`, `generation_id`, `model_resolved`, tokens,
custo, TTFT, RTT, ITL, chunks, falha) — sem chave, sem prompt e sem conteúdo.
É a fonte de tokens e custo por chamada para o manifesto de campanha
(`baselines/py/baselines/driver.py --dds-mode active --dds-agent-telemetry
<arquivo>`): o journal do engine não carrega tokens nem custo.

### Opt-in de gasto (dupla chave)

Uma chamada real exige **as duas** chaves:
1. `--allow-paid-api` (e teto > 0) na CLI;
2. `openrouter.live_requests_enabled = true` no catálogo.

Com o catálogo em `false` (estado atual), o modo Luna é recusado.

## 5. Orçamento

- `--budget-micro-usd` (planner) e `--cloud-budget-microusd` (agente) são
  orçamentos **separados** por processo (limitação conhecida).
- A reserva é atômica e bloqueia antes de abrir conexão; custo ausente é
  desconhecido e cobra a reserva integral (nunca zero).
- `python src/rust/specs/frontier-dag-luna/tools/budget_dry_run.py --mode B`
  calcula tetos de chamadas/tokens/gasto antes da coleta.

## 6. Privacidade e dados

- `#privacy:local_only` é rejeitado antes de qualquer chamada externa.
- Anexos (mesmo só metadados) exigem `AdminPolicy.allow_attachments_to_third_party`.
- Logs de telemetria usam allowlist de campos: sem chave, sem prompt, sem
  conteúdo.

## 7. Feature toggles

| Toggle | Efeito |
|---|---|
| `--allow-paid-api` | autoriza gasto (com teto) |
| `openrouter.live_requests_enabled` (catálogo) | segunda chave de opt-in |
| `--allow-local-inference` | libera engines locais arquivadas (`dds`, `http`) |
| `AGENT_ENSURE_TERMINAL=1` | republisher do O-4b (**default OFF**; não provou benefício) |
| `--provider {llama,openrouter}` (baselines) | backend de inferência dos baselines |
| `--send-seed` (baselines) | envia seed (o braço DDS não envia) |

## 8. Baselines (MAF e LangGraph)

```bash
cd src/rust/baselines/py
python -m unittest tests.test_openrouter_provider        # sem rede
python -m baselines.driver --systems langgraph,maf --scenario seq `
  --provider openrouter --tier medium --allow-paid-api `
  --budget-microusd 500000 --runs 30 --warmup 10 --out <dir>
```

## 9. Caminhos da instalação

| Caminho | Conteúdo |
|---|---|
| `src/rust/crates/openrouter` | gateway cloud (catálogo, budget, SSE, erros) |
| `src/rust/crates/luna-planner` | tags, request v1/v2, proposal v2, compiladores, adaptador v2, PlanMeta |
| `src/rust/crates/workflow-engine` | decisão, DAG, journal, scheduler, recovery, aprovação |
| `src/rust/crates/frontier-runtime` | `luna-run` (caminho ativo) |
| `src/rust/crates/agent` | claim + `CloudEngine` + telemetria |
| `src/rust/config/models.openrouter.toml` | catálogo |
| `src/rust/specs/frontier-dag-luna` | ADRs, inventário, gates, protocolo, emenda, evidências |
| `src/rust/baselines/py` | baselines MAF/LangGraph |

## 10. Rollback

- Agente: `--engine dds` ou `--engine http` **com** `--allow-local-inference`.
- Runtime legado: `wf-run` (planner local/`planner_http.rs`).
- Baselines: `--provider llama`.
- Contratos v1 e v2 permanecem byte-idênticos; nenhum artefato local foi
  apagado (binários, GGUF e scripts históricos continuam no repositório).

## 11. Limitações conhecidas

1. **O-4b aberto** — o republisher é no-op e a perda está adiante; ver
   `specs/905-otimizacao/o4b/README.md`.
2. O tier do usuário ainda não viaja no wire (tópico v3); vem de `--tier`.
3. `LLM.InferenceRequest/Result/Error` e `ServerStatus` ficam sem writer no
   caminho cloud (achado A1 do M0).
4. Orçamentos do planner e dos agentes são separados.
5. O lock de instância do journal usa `/proc/{pid}` — no Windows uma segunda
   instância pode reciclar o lock de um processo vivo.