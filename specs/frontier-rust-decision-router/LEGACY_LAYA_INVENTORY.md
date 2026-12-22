# LEGACY_LAYA_INVENTORY — o que sai do runtime, o que fica em pesquisa

## Sai do caminho de decisão (após cutover M7, ainda NÃO executado)

| Item | Estado hoje | Destino |
|---|---|---|
| `src/rust/workers/laya-worker` (Python, `laya_worker.cli:main`) | ativo em shadow (T900 `35813054…`) | desativar serviço/CLI do caminho ativo; manter código para reprodução histórica |
| `--backend unsloth` (`FastDecisionModel`, torch/transformers) | opt-in manual | fora de produção; pesquisa isolada |
| Harnesses `run_shadow_t904.py`, `run_e2e.py` (Popen do worker) | starters únicos encontrados | arquivar como harness histórico |
| Checkpoints T900 (rollback) / T904-C / T908-a | artefatos científicos | braços do Pareto A1 via replay externo, nunca runtime Rust |

## Permanece (pesquisa/reprodutibilidade)

`specs/912-dose-capabilities/`, `src/laya_t900_handoff/t901–t912/`,
`_dataset_builds/unified_candidate_v4*/` e `v5/` (incl. `a1_curated_v5_1`
400 prompts, `colab_bundle`), `_dataset_builds/a1_campus_review_web/`
(revisão humana dupla-cega), scripts de treino/dataset geradores.
Hashes âncora em `LEGACY_FREEZE_MANIFEST.json`.

## Isolamento aplicado nesta entrega (lógico, não destrutivo)

- Nenhum arquivo legado movido/apagado/regravado (verificado: `git status`
  idêntico ao inicial, só adições em `crates/decision-router/` e
  `specs/frontier-rust-decision-router/`).
- O novo binário não importa Python: dependências só Rust
  (`cargo tree -p decision-router` sem nenhum binding Python — verificar em M6).
- `decision_backend = frontier_luna` é ativação por CLI (`--mode active` +
  pin), nunca default.

## Reprodução histórica

```bash
# worker histórico em shadow (domínio isolado <= 232)
CYCLONEDDS_URI=file://workers/laya-worker/harness/cyclonedds_loopback.xml \
PYTHONPATH=workers/laya-worker/src python -m laya_worker --domain 231 \
  --checkpoint-path ~/.cache/tese-laya/checkpoints/laya-production \
  --checkpoint-sha256 bda679e71295593904370eba5d9130609aea985f0b0d183d2527fcd398ca039a
```
