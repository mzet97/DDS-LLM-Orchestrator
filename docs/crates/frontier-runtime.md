# `frontier-runtime` — runtime DDS de fronteira (`luna-run`)

> Crate: `src/rust/crates/frontier-runtime/` · Binário `luna-run` (exige `--features dds`) ·
> Conecta `luna-planner` + `workflow-engine` + `openrouter` + `dds-dataspace` sem ciclos de dependência.

## Propósito

Executar workflows multi-nó em DAG sobre DDS combinando:
- planejamento estruturado via `LunaPlannerAdapterV2` (`plan-proposal.v2` via OpenRouter);
- **diretivas do chamador imutáveis** (`Workflow.Request` v2, `Workflow.TierDirective` v3 e perfil de QoS sempre definido pelo usuário);
- admissão determinística, journal SQLite WAL transacional e recuperação de crash (`recover_from_journal`) do `workflow-engine`;
- publicação de `Workflow.PlanMeta` e `Workflow.NodeTiers` no barramento DDS.

## Como rodar

```bash
cd src/rust
export CARGO_TARGET_DIR="$HOME/.cache/tese-rust-target"
export CYCLONEDDS_STATIC=1

# Modo offline com proposta MockV2 (custo zero)
cargo test -p frontier-runtime --features dds -- --test-threads=1

# Modo live (requer opt-in duplo: --allow-paid-api + catálogo live + --budget-micro-usd + --ledger)
cargo run --release -p frontier-runtime --features dds --bin luna-run -- \
  --dds-domain 170 \
  --catalog config/models.openrouter.toml \
  --ledger /tmp/campaign_ledger.sqlite \
  --allow-paid-api \
  --budget-micro-usd 100000
```

## Garantias Operacionais (Validadas em EXP13-B: 6/6 runs, 48/48 P1–P8 PASS)

- **Fail-closed financeiro:** recusa iniciar em modo `Luna` sem `--allow-paid-api`, sem `--budget-micro-usd > 0`, quando `catalog.openrouter.live_requests_enabled = false`, ou quando `TESE_REQUIRE_LEDGER=1` sem `--ledger`.
- **Resiliência a SEDP startup:** `FrontierSeed` republica `Workflow.Request`, `TierDirective`, `Intent` e `Decision` com backoff progressivo (`25 → 50 → 100 → 200 ms`) até confirmação de admissão (idempotente).
- **Dreno assíncrono dedicado:** drena `Tasks` e `TaskOutput` em background notificando o loop principal via `tokio::sync::Notify` (evita atraso de 250 ms por tick e rajadas O(N) sob replay `TransientLocal`).
- **Aprovação durável:** suporta `Approval::PlanOnly` aguardando `Workflow.Approval` no barramento antes de materializar tasks.

## Testes

```bash
cargo check -p frontier-runtime                                        # compila stub sem dds
CYCLONEDDS_STATIC=1 cargo test -p frontier-runtime --features dds -- --test-threads=1
```

## Limites

- Sem `--features dds`, a biblioteca compila vazia (o runtime do engine exige `dds`).
- Depende de agentes vivos (`agent --adaptive`) ou `llm-gateway` no mesmo domínio DDS para concluir os nós do DAG.
