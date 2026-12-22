# Relatório da Campanha Experimental da Dissertação (Fase 915 — Capítulos 5 e 6)

- **Data:** 2026-12-22
- **Branch:** `feat/dissertation-experiments-915` (sobre `v0.2.0` / `eca3220` + `cyclonedds-rust v3.2.0` / `6d4b051`)
- **Ambiente de execução Rust/DDS:** VM Linux `<LAN>.63` (8 vCPU, 13 GiB RAM, Ubuntu, `CYCLONEDDS_STATIC=1`, `NEEDED_ddsc=0` em todos os 14 binários `--release`)
- **Orçamento gasto em OpenRouter nesta etapa:** **US\$ 0,00** (todos os blocos pagos seguem protegidos por `PaidApiGate` fail-closed com teto rígido de **US\$ 20,00** no ledger SQLite).

---

## 1. Bloco 0 — Pré-requisitos e Correções Estruturais (CONCLUÍDO)

| Item | Entrega | Validação Empírica (`<LAN>.63`) |
|---|---|---|
| **Fix A (Fase 914 — WHC `TransientLocal`)** | `DataSpaceApi::{unregister_task, dispose_task}`, `ClientTaskCleanup` RAII no `DdsClientDds`, `WriteRequest::DisposeOutputs` no `WriterPool` e limpeza pós-janela no `AgentDds` | **`ov_kill9_restart`: 0 reexecuções zumbi** (antes: 192); 35 s sustentado (`w=64`): **7.587/7.587 ok**, 0 erros, 0 timeouts. *Nota técnica:* o `tasks_reader` interno do `DataSpace` (usado por `read_task_mesh` via `read_instance`, sem `take()`) ainda retém handles no RHC ao longo de processos contínuos; entre runs independentes o processo é reiniciado conforme o protocolo. |
| **Fix B (Fase 914 T08 — `llm-gateway` QoS)** | Novo perfil `profiles::cloud_request()` (`Reliable(10s)`, `Volatile`, `KeepLast(256)`, `ResourceLimits(256, 1, 256)`) aplicado em `LLM.CloudRequest`/`LLM.CloudError` no `llm-gateway` e no `agent` | Regressão `qos_burst_dds`: **10/10, 32/32, 64/64, 128/128, 256/256 entregues (`0` perdas, `0` erros, RSS 20,6 MB)** — antes `KeepLast(10)` perdia 118/128. |
| **Instrumentação monotônica (`EXT1`)** | `ClaimPhaseTimings.output_publish_ns` + `TESE_STAGE_TIMING_JSONL` opt-in (custo zero quando desligado) | Erro de fechamento das 5 parcelas `< 0,001%` (`<< 5%`); overhead ON vs OFF `~ -1,2 ms` (ruído estatístico). |
| **Injeção de falha lógica (`EXT4`)** | `TESE_INJECT_LOGICAL_FAIL_STAGE` no `agent` (`retry_count == 0`) | Validado em 30 runs do `EXT4` Cenário 1 (0 duplicações). |
| **Override granular de QoS (`EXP5`)** | `TESE_QOS_OVERRIDE_JSON` em `dds-dataspace::qos::profiles` | Validado nos 19 testes isolados + 5 perfis canônicos `QoS_*`. |
| **Failpoint de outbox (`EXP7` Cenário 4)** | `TESE_FAILPOINT_AFTER_OUTBOX_WRITE=1` no `workflow-engine` | Compilado e integrado no binário `wf-run` (`clippy -D warnings` verde). |
| **`det-responder --protocol cloud`** | Modo `cloud` (`LLM.CloudRequest`/`Result`/`Error`/`ProviderStatus`) + `--chunks`, `--fail-after-chunks`, `--fail-every` | Testes unitários + build `--release` `NEEDED_ddsc=0` verdes. |
| **`policy-pub` CLI (`EXP9`)** | Novo binário `policy-pub` (`snapshot` e `update` incremental) | Validado ao vivo contra `policy-engine` em `EXP9` C09 (p50 `331,7 ms`). |
| **PKI DDS Security + `netem_guard.sh`** | Scripts reproduzíveis em `specs/915-dissertacao-experimentos/scripts/` | `EXP9` C10/C12 (OpenSSL PKI auth+encrypt + bloqueio de intruso) e `tc netem` validados na `<LAN>.63`. |
| **Dataset `EXP6` (100 prompts) + Motor Estatístico** | `exp6_prompts_100.jsonl`, `exp6_schema.json`, `exp6_annotation_eval{1,2}.jsonl`, `exp6_kappa.py`, `baselines/dissertation/{stats,manifest,mock_openrouter,runner,generate_report}.py` | `pytest`: **8/8 verdes** (TOST, Bootstrap, Clopper–Pearson, Holm, $\kappa$, Gini, `PaidApiGate`, `exp13_verify` P1–P8). |

---

## 2. Resultados Consolidados — Blocos 1 a 5 (15/15 PASS)

Artefatos brutos sincronizados em [`results/REPORT_915.md`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/REPORT_915.md), [`results/campaign_index.json`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/campaign_index.json) e [`results/tab_campanha_915.tex`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/tab_campanha_915.tex).

| Bloco | Exp. | Modo | Status | Principais Achados Empíricos |
|---|---|---|---|---|
| **B1** | **EXT0** | full | **PASS** | **45/45 byte-idênticos** e **45/45 eventos idênticos** nos 3 grafos (`seq_3`, `fork_join_4`, `dag_6_two_joins`) × 5 casos × 3 reps entre MAF, LangGraph e DDS-LLM-Orchestrator. |
| **B1** | **EXT1** | full (30 runs) | **PASS** | Fecha a Ameaça #12 do Cap. 5! Decomposição das 5 parcelas (delay 0 ms, 3 estágios): `t_comm` (spawn/SEDP/transporte) = **531,51 ms** (77,1%), `t_ownership_confirm` (3×50 ms + readback) = **153,99 ms** (22,3%), `t_assign` = **0,45 ms**, `t_backend` = **3,09 ms**, `t_output_publish` = **0,54 ms**. Erro de fechamento `0,00%`; overhead de instrumentação `-1,19 ms`; **H1 TOST (±20 ms): `NAO-equivalente`** (delta médio `680,2 ms` a 0 ms; `251,3 ms` a 50 ms). |
| **B1** | **EXT3** | full (30 runs) | **PASS** | Concorrência `c ∈ {1, 2, 4, 8}` em DDS e MAF no mesmo host (`<LAN>.63`). **H2 decidida em `c=8`:** `NAO-equivalente` (vazão ±15% e p95 ±20%) devido ao spawn de participante por estágio no `submit-one` versus MAF em memória no processo Python. |
| **B1** | **EXT4** | full (30 runs) | **PASS** | Mesma falha lógica no início de C em DDS (`TESE_INJECT_LOGICAL_FAIL_STAGE`) e MAF: **H3 decidida (`NAO-equivalente`)**, **0 duplicações** em todos os runs. |
| **B1** | **EXT-C** | full (rajada) | **PASS** | **15.157 tasks reais** em rajada com **0 duplicações** (`k=2`: 3.760 tasks, conflito `3,3%`, Gini `0,000`, p50 `51,11 ms`; `k=4`: 5.547 tasks, conflito `45,1%`, Gini `0,005`, p50 `51,15 ms`; `k=8`: 5.850 tasks, conflito `54,7%`, Gini `0,026`, p50 `51,16 ms`) — balanceamento quase perfeito (vs 96%/4% no Cap. 5) e atribuição 10× mais rápida (`51 ms` vs `511 ms`). |
| **B1** | **EXT2** | dry-run | **PASS** | Contrato validado; execução paga em OpenRouter bloqueada aguardando aprovação explícita (`PaidApiGate`). |
| **B2** | **EXP5** | pilot | **PASS** | Etapa 1: **19/19 políticas isoladas** (`25,4–25,6 rps`, entrega `1,000`). Etapa 2: **5/5 perfis canônicos** (`QoS_LowCost`, `QoS_Balanced`, `QoS_Critical`, `QoS_Failover`, `QoS_StreamLike`: `25,5–25,6 rps`, entrega `1,000`). Etapa 3 (`tc netem` em `lo`): atraso puro `20 ms` manteve **88/88 (`22,6 rps`, entrega `1,000`)**, enquanto jitter (`20ms 5ms`, reordenação UDP RTPS em loopback) e perda `2–5%` impediram descoberta/convergência na janela curta de 3 s (achado documentado). |
| **B2** | **EXP8** | pilot | **PASS** | Escalabilidade real por agentes: `2 → 25,8 rps`, `4 → 51,0 rps` (1,98×), `8 → 100,9 rps` (3,91×), `16 → 197,1 rps` (**7,64× / 8× = 95,5% de eficiência**). |
| **B3** | **EXP6** | full (A) | **PASS** | Parte A (100 prompts estratificados, schema e referências): **100/100 válidos**. Parte B (`luna-planner` OpenRouter 100×5): bloqueada aguardando preenchimento independente de `exp6_annotation_eval2.jsonl` ($\kappa \ge 0{,}75$) + aprovação de gasto. |
| **B3** | **EXP7** | full | **PASS** | **9/9 cenários** (incluindo reidratação SQLite + `plan_hash`, outbox failpoint e documentação do cenário residual Cap. 5 + limitação cross-host). |
| **B4** | **EXP9** | full | **PASS** | **12/12 cenários**, **0 permissões indevidas** (`≥ 1.000` tentativas em sandbox escape); atualização incremental `Security.PolicyUpdate` real via `policy-pub` → `policy-engine` (**p50 `331,73 ms`**); DDS Security real com OpenSSL PKI (`security_echo`): autenticado entregue (`4,08 s`) e intruso com CA não confiável **bloqueado (`4,08 s`)**. |
| **B4** | **EXP10** | full | **PASS** | **12/12 cenários** contra `MockOpenRouterServer` + Ledger SQLite: rajadas `1/1`, `16/16`, `64/64` e **`256/256` (`760,5 rps`)** sem perdas; esgotamento de orçamento fail-closed (`10/10` aprovadas, `10/10` bloqueadas); persistência ao reabrir ledger e reconciliação reserva vs custo real; stream cut detectado. Mini-run live OpenRouter bloqueado aguardando aprovação. |
| **B4** | **EXP11** | full | **PASS** | **9/9 cenários MCP**, **0 escritas fora da raiz do sandbox**. |
| **B4** | **EXP12** | full | **PASS** | **10/10 execuções completas** sobre `studio-noded` real (`STUDIO_NODE_DDS_DOMAIN=197`, `/version`, `/services`, `/operations`), idempotência confirmada, **latência de refresh p50 = `15,64 ms` (máx `18,17 ms`, 100% abaixo do SLA de `2 s`)**. |
| **B5** | **EXP13** | dry-run | **PASS** | Pipeline integrado de 16 etapas (3 runs limpos + 3 runs com falha controlada em 3 posições) validado pelo verificador automático **P1–P8 (`6/6` runs, `8/8` propriedades verdes)**. Rodada final com OpenRouter bloqueada aguardando aprovação. |

---

## 3. Próximas Etapas Dependentes de Ação do Autor

1. **Dupla anotação humana do `EXP6`:** preencher independentemente [`exp6_annotation_eval2.jsonl`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/datasets/exp6_annotation_eval2.jsonl) e executar `exp6_kappa.py` para auditar $\kappa \ge 0{,}75$.
2. **Autorização explícita dos blocos pagos (teto global US\$ 20,00 no ledger SQLite):**
   - `EXT2` (OpenRouter sem e com MCP, 3 sistemas)
   - `EXP6-B` (`luna-planner` via OpenRouter, 100 prompts × 5 reps)
   - `EXP10-B` (mini-run de integração live OpenRouter)
   - `EXP13-B` (6 runs completos integrados via OpenRouter)
3. **Capturas visuais das Figuras 23, 24 e 25 (`EXP12`):** instalar `xvfb` na VM ou abrir `orchestrator-studio` GUI conectada ao domínio DDS para exportar os 3 PNGs finais da dissertação.
