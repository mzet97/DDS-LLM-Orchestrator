# `workflow-engine` — motor DAG transacional com journal SQLite WAL

> Crate: `src/rust/crates/workflow-engine/` · Binários `wf-run`, `wf-observe`, `dag-validate` ·
> Usado pelo caminho ativo de fronteira ([`frontier-runtime`](frontier-runtime.md) + [`luna-planner`](luna-planner.md)) e pelos experimentos **EXP13-B**.

## Propósito

Executar workflows multi-nó em DAG sobre o barramento DDS com durabilidade transacional:
- valida planos DAG candidatos (aciclicidade, limites de nós/paralelismo e orçamento agregado de tokens);
- persiste reservas, outbox de publicação e estados `IN_DOUBT` em **SQLite WAL** (`journal.rs`);
- materializa tasks físicas determinísticas (`laya1-sha256(wf|plan_revision|node|attempt)`) reivindicadas por agentes `--adaptive`;
- reidrata workflows pendentes após crash ou reinício de processo (`recover_from_journal`).

## Regra Arquitetural Atualizada (ADR-01 / Fase 917)

- **No caminho ativo da dissertação (`frontier-runtime` + `luna-planner`):** o **perfil de QoS é sempre escolhido pelo chamador**, traduzido deterministicamente em `Routing.Decision` (sem inferência de QoS por IA). O `workflow-engine` continua responsável pela admissão, validação DAG, journal SQLite e execução/recuperação.
- O caminho histórico com o worker Python Laya (`workers/laya-worker/`, Fase 900/904) permanece compatível via `calibration_pin` (decisões sem pin correspondente ficam em `shadow_only`), mas está superado pela arquitetura 100% Rust + OpenRouter M1.

## Peças Principais

| Módulo | Papel |
|---|---|
| `decision.rs` | Validador de `Routing.Decision` (`DecisionPolicy`, `calibration_pin`, revisão de catálogo) |
| `journal.rs` | SQLite WAL com lock exclusivo de instância (`File::try_lock`, Rust ≥ 1.89), outbox atômico e estado `IN_DOUBT` |
| `dag.rs` | Validador determinístico do DAG (detecção de ciclos, profundidade memoizada, teto de tokens) |
| `engine.rs` | Máquina de estado por nó (`NodeProgress`), joins por dependência e materialização idempotente |
| `runtime.rs` | Loop assíncrono sobre `DataSpaceApi` + `WorkflowSpaceApi` (`--features dds`), scheduler, watch de outputs e timeouts |
| `qos_mapper.rs` | Mapeamento puro de diretivas QoS do chamador → knobs DDS |
| `eligibility.rs` | Catálogo de capacidades `Agent.Capabilities` |

## Validação Experimental (EXP13-B, Fase 917)

Validado ponta a ponta em **6/6 execuções live** (48/48 propriedades P1–P8 PASS) sob `openai/gpt-6-luna` + `deepseek/deepseek-v4.1-flash-1017`, incluindo:
- `kill -9` real em agente durante execução de nó do DAG;
- reinício real do `llm-gateway`;
- reidratação do outbox SQLite WAL e conclusão sem duplicação indevida.

## Testes

```bash
cargo test -p workflow-engine
CYCLONEDDS_STATIC=1 cargo test -p workflow-engine --features dds -- --test-threads=1
```

## Limites

- Nós marcados como `IN_DOUBT` (efeito externo incerto após timeout) nunca re-executam automaticamente sem resolução externa.
- Sem `--calibration-pin` correspondente, decisões externas permanecem em modo shadow (nada é materializado em `Tasks`).
