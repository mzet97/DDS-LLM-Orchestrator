# LEGACY_INVENTORY — o que sai do runtime e o que fica (F0)

Nenhum artefato abaixo foi movido, apagado ou regravado. Hashes em
`LEGACY_FREEZE_MANIFEST.json`.

## Fora do caminho de decisão (produção)

| Componente | Caminho | Destino |
|---|---|---|
| Worker Laya (classificador Q12) | `src/rust/workers/laya-worker/` | **disabled** no runtime; preservado para pesquisa |
| `questions.py` (QUESTIONS_V1+V2) | `workers/laya-worker/src/laya_worker/questions.py` | **archived** — fonte histórica, byte-intacto |
| `policy_v7.py` (POLICY_V7) | `_dataset_builds/unified_candidate_v5/scripts/policy_v7.py` | **archived** — fonte única histórica |
| `decision-router` (Q12 + Luna) | `src/rust/crates/decision-router/` | **retained for eval** — braço Pareto no A1; fora de produção (ADR-01) |
| Dossiê do roteador | `src/rust/specs/frontier-rust-decision-router/` | **archived** |
| T900–T912 | `src/laya_t900_handoff/t9*`, `specs/912-dose-capabilities/` | **archived** — somente leitura |
| Datasets v4/v5 | `_dataset_builds/unified_candidate_v4*`, `v5/` | **archived** — replicação de pesquisa |

## Permanece no runtime

| Componente | Papel no novo fluxo |
|---|---|
| `workflow-engine` | autoridade de decisão, DAG, journal, scheduler, recovery |
| `dds-contract` | contratos v1 intactos + novos tópicos v2 |
| `dds-dataspace` | `DataSpaceApi` (19 tópicos) + `WorkflowSpaceApi` (5) + v2 |
| `agent` | claim + barreira adaptativa (catálogo por revisão) |
| `orchestrator` | monitor/reaper, sem mudança |
| `llm-gateway`, `context-store`, `policy-engine`, `observability` | inalterados |

## Substituído

| Antes | Depois |
|---|---|
| QoS escolhido pelo modelo (Laya/Q12) | QoS escolhido pelo usuário via `#qos`, aplicado pelo Rust |
| `Routing.Decision` prevista por modelo | `Routing.Decision` determinística derivada da tag |
| Plano por template direto ou `LlmHttpPlanner` | `luna-planner` (Luna via Responses API) com `PlannerBackend` |
| `planner_http.rs` (llama-server local) | permanece como opção; não é o caminho do pacote |

## Ferramentas de build (Python) — permitidas, fora de produção

`specs/900-laya-adaptive-routing/tools/m1_01_fixture_tool.py` e
`m1_02_mock_gen.py`, `workers/laya-worker/src/laya_worker/digest.py`.
Geram fixtures/mocks/vetores; nenhum deles é requisito para rodar o planejador.
