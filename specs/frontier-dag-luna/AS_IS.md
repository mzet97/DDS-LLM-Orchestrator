# AS_IS — Estado verificado do repositório (F0, 2026-12-08)

Fonte: leitura direta de código, IDL e fixtures em `src/rust/`. Nada aqui é
afirmação de execução: nenhum `cargo` foi rodado para produzir este arquivo.

## Ambiente

| Item | Estado |
|---|---|
| `cargo` / `rustc` | 1.95.0 (toolchain do `rust-toolchain.toml`) |
| `idlc` (gerador C do CycloneDDS) | **ausente neste host** (`Get-Command idlc` vazio) |
| `.c` dos IDLs | versionados em `crates/dds-contract/idl/` (`OrchestratorDDS.c`, `OrchestratorV4.c`, `WorkflowPlanning.c`) |
| Python | 3.12.10 disponível (ferramenta de build, não caminho de produção) |
| Gerador de mocks | `specs/900-laya-adaptive-routing/tools/m1_02_mock_gen.py` |
| Gerador de vetores de digest | `specs/900-laya-adaptive-routing/tools/m1_01_fixture_tool.py` |
| Referência de digest (Python) | `workers/laya-worker/src/laya_worker/digest.py` |

**Consequência de F0 (R1 materializado):** tipos novos no IDL não terão blobs
`TYPE_INFO_CDR`/`TYPE_MAP_CDR`; `build.rs::inject_type_metadata` emite
`cargo:warning` e segue. Isso é aceitável porque os tópicos v2 são consumidos
apenas por Rust; nenhum par C++/Python lê os tipos v2. Documentado em ADR-02.

## Fluxo real do engine

`workflow-engine/src/runtime.rs` (feature `dds`):

```text
on_intent  → registra WfRuntime (CANCEL marca terminal e publica WS_CANCELLED)
on_decision→ validate(decision.rs) → qos_mapper::map → journal.admit_workflow
            → planner.plan() → dag::validate_candidate → publish_plan + publish_state(3)
tick_scheduler → materialize nós prontos → publish_task (laya1-<sha>)
tick_watch_tasks → TaskOutput final → on_done → publish_state(4 quando todos done)
tick_timeouts → attempts vencidas → IN_DOUBT (nunca reexecuta automaticamente)
```

`wf-run` (`src/bin/wf_run.rs`) aceita `--domain`, `--planner {direct|llm}`,
`--llama-url`, `--journal-dir`, `--timeout-s`, `--expect`, `--calibration-pin`.

## Contrato v1 (WorkflowPlanning.idl, módulo `dds_llm_workflow_v1`, 5 tópicos)

- `WorkflowIntent`: sem campos para modo, paralelismo, formato de saída,
  aprovação ou privacidade. Tem `max_tokens`, `max_cost_microunits`,
  `budget_unit`, `deadline_ns`, revisões e `payload_hash`.
- `RoutingDecision`: `qos_profile` (ordinal), `qos_probabilities[≤5]`,
  `capability_probabilities[≤16]`, `requires_planning_probability`,
  `priority_score`, `priority_probabilities[3]`, `confidence`,
  `answer_confidence`, `calibration_revision`, `valid_until_ns`,
  `decision_status`, `reason_code`, `evidence_digest`, `payload_hash`.
- `PlanNode`: `node_id`, `kind`, `required_capabilities[16]`, `model_id`,
  `target_agent_id`, `prompt_template<8192>`, `dependencies[32]`,
  `inputs[16]` (`InputRef{producer_node_id, output_name}`), `output_names[8]`,
  `max_attempts`, `deadline_ns`, `max_tokens`, `max_output_bytes`,
  `security_context_ref`, `priority`, `side_effect_key`.
- `WorkflowPlan`: um único `qos_profile` de workflow; `plan_hash`.
- `WorkflowState`: `state_revision` monotônica, `effective_qos_config_hash`,
  `cancelled_by_request_id`, `fallback_template_id`.
- Todas as structs são `@final`; enums viram `long` carregando ordinal
  (emenda 3); literais têm prefixo para evitar colisão de escopo.

## Autoridades existentes

- **DAG**: `workflow-engine/src/dag.rs::validate_candidate` — limites
  `MAX_NODES=32`, `MAX_DEPTH=16`, `MAX_FANOUT=8`, `MAX_OUTPUT_BYTES=1 MiB`;
  ciclo por DFS com cores + memo; `priority ∈ {1,5,10}`; `max_attempts ∈ 1..3`;
  inputs só referenciam saídas declaradas de predecessores; orçamento agregado
  `planner_tokens + Σ(max_tokens × max_attempts) ≤ intent.max_tokens`;
  **`NodeKindCand::Tool` rejeitado até o gate V10**.
- **Decisão**: `workflow-engine/src/decision.rs::validate` — sem
  `calibration_pin` na política, tudo fica `shadow_only` e **nada é
  materializado**.
- **QoS de aplicação**: `workflow-engine/src/qos_mapper.rs` —
  `EffectiveQos{requested_objective, accepted_objective, admission_priority,
  streaming, failover_retries, model_constraint, max_tokens}` + `config_hash()`;
  `QosTelemetryRecord` com `DDS_STRUCTURAL_PROFILE` constante.
- **QoS física**: `dds-contract/src/qos.rs` — 5 perfis canônicos separando
  estrutural (imutável após criar a entidade) de online (transport priority,
  latency budget, ownership strength).
- **Elegibilidade**: `workflow-engine/src/eligibility.rs` +
  `agent/src/adaptive.rs` — barreira Plan+State+Task com `task_id`
  determinístico da tentativa ativa, target por igualdade exata, prazo e
  capabilities do `PlanNode`; `catalog_v1()` hardcoded.
- **Catálogo**: `workflow-engine/src/capability_catalog.rs` — V1 com 8 rótulos
  (`rust_refactor`, `python_refactor`, `unit_testing`, `security_audit`,
  `code_review`, `research`, `summarization`, `translation`).
- **Journal**: `workflow-engine/src/journal.rs` — tabelas `meta`, `intents`,
  `decisions`, `workflows`, `reservations`, `attempts`, `outbox`;
  `SCHEMA_VERSION = 2`; reserva transacional com constraint de orçamento;
  outbox na mesma transação da mudança de estado.

## Gaps que o plano fecha

| # | Gap | Evidência | Efeito hoje |
|---|---|---|---|
| G1 | `input_refs` não resolvidos nem publicados | `publish_plan` grava `inputs: seq_n(vec![])`; `tick_scheduler` publica `prompt = prompt_template` | predecessor não entrega artefato |
| G2 | `plan_hash`, `qos_profile` e `effective_decision_id` placeholders | `publish_plan`: `plan_hash: ""`, `qos_profile: 0`, `effective_decision_id: format!("dec-{request_id}")` | plano sem identidade; QoS do plano não refletida |
| G3 | Telemetria de estado vazia | `publish_state` zera `effective_decision_id`, `plan_hash`, `effective_qos_config_hash`, `task_id`, `assigned_agent_id`, `outputs` | sem proveniência por nó |
| G4 | `EffectiveQos` não aplicado na Task | `publish_task` usa `node.priority`/`node.model_id`/`node.max_tokens`, `stream: false`, `temperature: 0.1` | só `failover` chega ao `on_failed` |
| G5 | Nó multi-saída trava em silêncio | `node_output_name` devolve a primeira; `on_done` exige todas; `tick_watch_tasks` engole `Err(_)` | workflow pendurado até o timeout |
| G6 | Sem teto de paralelismo | `tick_scheduler` publica todos os prontos | `#max-parallel` inexistente |
| G7 | Sem gate de aprovação | grep `approval|approve` em `workflow-engine`: 0 | `#approval`/`plan_only` inexistentes |
| G8 | Recovery replaneja | `recover_from_journal` chama `planner.plan()` | quebra com planner não determinístico |
| G9 | Custo do planner fora do orçamento | `PlanCandidate` tem `planner_tokens`; sem campo de custo; `per_attempt_microunits` constante 1 | gasto de API não reservado |
| G10 | Catálogo fixo em V1 | `decision.rs`, `eligibility.rs`, `announce_self` chamam `catalog_v1()` | `analysis`/`general` rejeitados |

## Invariantes de contrato que restringem a extensão

1. `tests/workflow_planning_fixture.rs` fixa `vectors.len() == 16` e
   `cases.len() == schema["structs"].len()` (12 structs) para o **v1** — não
   tocar `WorkflowPlanning.idl`, `.schema.json` nem `.digest_vectors.json`.
2. `workflow_mock.rs` é gerado (`m1_02_mock_gen.py`) — não editar à mão.
3. `build.rs` pós-processa os gerados com listas hardcoded de tipos por
   módulo (`qualify_type_names`, `inject_type_metadata`).
4. `task_id = "laya1-" + sha256("{workflow}|{plan_rev}|{node}|{attempt}")`; o
   prefixo é o discriminador da barreira e o bound do IDL é 70 — manter.
5. `topics::ALL` (19 canônicos) e `workflow_topics::ALL` (5 da fase 900)
   permanecem congelados; tópicos v2 entram em módulo próprio.

## Achado de integração (F2): política de admissão do caminho de fronteira

`DecisionPolicy::default()` do engine tem `catalog_revision = 1`. Como o
caminho de fronteira pina `capability_catalog_revision = 2` na intenção, o
validador rejeita com `RevisionPin` enquanto a política não for configurada
com a revisão 2. `luna_planner::wire::frontier_decision_policy(active)`
constrói a política correta; o `wf-run` precisa de `--catalog-revision`
(F5) para que o engine saia do default.

## Divergência de prazo registrada

`REUNIAO_ORIENTADOR_2026-12-08.md` e `HANDOFF_FRONTIER_ROUTER_2026-12-08.md`
dizem Fev/2027; `HANDOFF_DECISION_ROUTER_RUST_2026-12-08.md` e o pacote SDD
dizem 03/03/2027. O plano adota 03/03/2027 (última camada, e a que o autor
confirmou). Decisão em aberto #8.
