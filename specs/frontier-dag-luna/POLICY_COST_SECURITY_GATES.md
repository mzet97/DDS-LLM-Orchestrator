# M5 — Gates de política, custo e segurança (cloud-only OpenRouter)

Data: 2026-12-08. Escopo: verificar quais gates do M5 **existem de fato no
código** (com evidência), quais foram fechados nesta rodada e quais são
divergências ou decisões pendentes. Nenhuma alteração de contrato.

## 1. Gates de QoS e tier

| Gate | Onde é imposto | Evidência | Status |
|---|---|---|---|
| `#qos` ausente bloqueia | `luna-planner::request::build_request` → `RequestError::QosMissing` | `request.rs` (doc do gate fail-closed) | PASS |
| `#qos` inválido bloqueia | parser de tags | `tags.rs` (erro tipado de tag) | PASS |
| Perfil fora da política do admin | `AdminPolicy.allowed_qos_profiles` em `build_request` e `WorkflowRequestV2::check_policy`; `CompileV2Error::QosUnavailable` no compilador | `request.rs`, `request_v2.rs`, `compiler_v2.rs` | PASS |
| Override de QoS por nó | `effective_node_qos`: só em `user_dag`, só se a política permite e só para perfil autorizado | `request.rs` + testes `admin_can_forbid_node_overrides` | PASS com ressalva (ver G1) |
| Tier **não** altera QoS | `compiler_v2` usa `effective_qos_profile` do request; tier só resolve modelo | `compiler_v2.rs` | PASS |
| Tier do usuário é imutável | `input.user_tier.or(requested_tier)` | teste `explicit_user_tier_overrides_the_proposal` | PASS |
| Modelo fora da allowlist | tier → modelo **só** pelo catálogo; `CatalogError::TierModel/PlannerModel` | `openrouter/src/catalog.rs::validate` | PASS |
| Alias móvel sem modelo fixado | `CatalogError::UnresolvedAlias` | `catalog.rs::validate` | PASS |
| Fallback entre tiers proibido | sem caminho de fallback no compilador; `allow_model_fallback` é **rejeitado** na validação do catálogo; `allow_fallbacks=false` no roteamento do provedor | `catalog.rs`, `backend_openrouter.rs`, `engine_cloud.rs` | PASS (ver G2) |

## 2. Gates de custo

| Gate | Onde é imposto | Evidência | Status |
|---|---|---|---|
| Nenhuma chamada paga sem opt-in | `--allow-paid-api` + `--budget-micro-usd > 0` + `openrouter.live_requests_enabled` no catálogo (dupla chave) | `frontier-runtime::build_backend_v2` + testes `luna_mode_*_is_refused` | PASS (fechado nesta rodada) |
| Budget com reserva atômica | `openrouter::Budget` (reserva por chamada, sem estouro em paralelo) | `openrouter/src/client.rs` | PASS |
| Orçamento agregado do plano | `dag::validate_candidate` (planner + Σ nós) e `CompileV2Error::Budget` | `workflow-engine/src/dag.rs`, `compiler_v2.rs` | PASS |
| Chamada ao planner contabilizada | reserva transacional + tabela `planner_calls` | `workflow-engine/src/journal.rs`, `runtime.rs` | PASS |
| Sem overspend por nós paralelos | reserva transacional com constraint `reserved+consumed <= teto` | testes do journal | PASS |
| Erros de provedor (429/402/5xx) | retry controlado; 402 não repete; 5xx vira erro tipado | `openrouter/tests/mock_server.rs` | PASS |

## 3. Gates de segurança e dados

| Gate | Onde é imposto | Evidência | Status |
|---|---|---|---|
| `#privacy:local_only` bloqueia antes da rede | `build_request` e `WorkflowRequestV2::check_cloud_only` | `request.rs`, `request_v2.rs` | PASS |
| Anexos a terceiros exigem autorização | `AdminPolicy::allow_attachments_to_third_party` (default **negado**) em `build_request` e `check_policy` | testes `attachments_require_explicit_authorization` | PASS (fechado nesta rodada) |
| Chave nunca em argumento/log | chave só de ambiente/`.env`; redação de erro no cliente | `openrouter/src/client.rs` (`redact`, `from_env_or_dotenv`) | PASS |
| Egress externo único | `base_url` https validado no catálogo e no cliente | `catalog.rs`, `client.rs::validate_base_url` | PASS |
| Sem inferência local no caminho ativo | `--engine cloud` default; `dds`/`http` exigem `--allow-local-inference` | `agent/src/main.rs` | PASS |
| `plan_only` não materializa | gate de aprovação no runtime | teste `plan_only_publishes_plan_and_zero_tasks_until_approved` | PASS |
| Plano inválido não executa | `dag::validate_candidate` + compilador v2 | testes do compilador e do DAG | PASS |

## 4. Casos adversariais do M5

| Caso | Comportamento verificado | Status |
|---|---|---|
| Luna sugere `ultra` com orçamento insuficiente | barrado pelo orçamento agregado de tokens e, na chamada, pelo budget do gateway — **não** por preço por tier (ver G3) | PARCIAL |
| `#tier:low` explícito vs sugestão `advanced` | o tier do usuário prevalece (imutável) | PASS |
| Falta de endpoint | `base_url` não-https é recusado no catálogo e no cliente | PASS |
| Provider 429 | retry controlado; erro tipado quando esgota | PASS |
| Fallback inter-tier | proibido por construção e pelo catálogo | PASS |
| Chamada pública real sem opt-in | recusada (três chaves: flag, teto, catálogo) | PASS |

## 5. Mudanças desta rodada (M5)

1. **Anexos a terceiros** — novo `AdminPolicy::allow_attachments_to_third_party`
   (default `false`) com `RequestError::AttachmentsNotAuthorized`; imposto em
   `build_request` (v1) e `WorkflowRequestV2::check_policy` (v2). O texto do
   pedido e os metadados de anexo seguem para um planejador **externo**, daí o
   default negado.
2. **Dupla chave de opt-in para chamadas reais** — `build_backend_v2` recusa
   o modo Luna quando `openrouter.live_requests_enabled = false` no catálogo,
   mesmo com `--allow-paid-api` e teto.
3. **Teto de paralelismo do catálogo é autoridade** — `limits.max_parallel_nodes`
   limita `RuntimeConfig::max_parallelism` no `luna-run`.

## 6. Divergências e decisões pendentes

- **G1 — override de QoS ignorado, não rejeitado.** Quando o override não é
  autorizado (modo ≠ `user_dag` ou política proíbe), `effective_node_qos`
  devolve o QoS do workflow em vez de erro. O M5 fala em "bloquear"; o
  comportamento atual é "ignorar". Decisão do autor: manter (autoridade do
  admin acima do usuário) ou passar a rejeitar.
- **G2 — flags de `[experiments]` são declarativas.**
  `allow_cross_tier_fallback_in_confirmatory`, `allow_unpinned_aliases_in_confirmatory`,
  `freeze_plan_before_timed_run` e `execution_modes` não são lidas por
  código. O comportamento equivalente é garantido por construção (sem fallback,
  alias resolvido, plano congelado no journal), mas as flags não são gates.
- **G3 — custo por tier é desconhecido.** O catálogo não tem preços; o gate
  "ultra sob orçamento insuficiente" é por tokens e pelo budget do gateway.
- **G4 — orçamentos separados por processo.** O teto do `luna-run` (planner) e
  o teto de cada agente (`--cloud-budget-microusd`) não são um orçamento
  único; `#budget-usd` não cobre os dois hoje.
- **G5 — `LLM.*` fora da malha** (achado A1 do M0): custo e latência medidos
  não incluem o salto de pedido de inferência em DDS.
- **G6 — `--provider-constraint` default `local-only`** (achado A2 do M0).
