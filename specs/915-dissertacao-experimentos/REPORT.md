# Relatório Consolidado da Campanha Experimental da Dissertação (Fase 915 — Capítulos 5 e 6)

- **Data:** 2026-12-22 / 2026-12-23
- **Branch:** `feat/dissertation-experiments-915` (sobre `v0.2.0` / `eca3220` + `cyclonedds-rust v3.2.0` / `6d4b051`)
- **Cluster Linux:** VMs `<LAN>.61` (`enp6s18`), `<LAN>.62` (`ens18`), `<LAN>.63` (`ens18`) e `<LAN>.64` (build Studio + captura `Xvfb` 1920×1080) — todos os binários `--release` estáticos com `CYCLONEDDS_STATIC=1` (`NEEDED_ddsc=0`) e SHA-256 idênticos entre nós.
- **Orçamento gasto em OpenRouter nesta etapa:** **US\$ 0,00** (orçamento de **US\$ 20,00** integralmente preservado; todos os blocos pagos seguem protegidos por `PaidApiGate` fail-closed).
- **Análise energética e financeira (Nuvem vs. Servidor Local):** [`ANALISE_CUSTO_ENERGIA_915.md`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/ANALISE_CUSTO_ENERGIA_915.md)

---

## 1. Bloco 0 — Pré-requisitos e Correções Estruturais (CONCLUÍDO)

| Item | Entrega | Validação Empírica |
|---|---|---|
| **Fix A (Fase 914 — WHC `TransientLocal`)** | `DataSpaceApi::{unregister_task, dispose_task}`, `ClientTaskCleanup` RAII no `DdsClientDds`, `WriteRequest::DisposeOutputs` no `WriterPool` e limpeza pós-janela no `AgentDds` | **`ov_kill9_restart`: 0 reexecuções zumbi** (antes: 192); 35 s sustentado (`w=64`): **7.587/7.587 ok**, 0 erros, 0 timeouts. *Nota técnica:* o `tasks_reader` interno do `DataSpace` (usado por `read_task_mesh` via `read_instance`, sem `take()`) ainda retém handles no RHC ao longo de processos contínuos; entre runs independentes o processo é reiniciado conforme o protocolo. |
| **Fix B (Fase 914 T08 — `llm-gateway` QoS)** | Novo perfil `profiles::cloud_request()` (`Reliable(10s)`, `Volatile`, `KeepLast(256)`, `ResourceLimits(256, 1, 256)`) aplicado em `LLM.CloudRequest`/`LLM.CloudError` no `llm-gateway` e no `agent` | Regressão `qos_burst_dds`: **10/10, 32/32, 64/64, 128/128, 256/256 entregues (`0` perdas, `0` erros, RSS 20,6 MB)** — antes `KeepLast(10)` perdia 118/128. |
| **Instrumentação monotônica (`EXT1`)** | `ClaimPhaseTimings.output_publish_ns` + `TESE_STAGE_TIMING_JSONL` opt-in | Erro de fechamento das 5 parcelas `< 0,001%` (`<< 5%`); overhead ON vs OFF `~ -1,2 ms` (ruído). |
| **Injeção de falha lógica (`EXT4`)** | `TESE_INJECT_LOGICAL_FAIL_STAGE` no `agent` (`retry_count == 0`) | Validado em 30 runs do `EXT4` Cenário 1 (0 duplicações). |
| **Override granular de QoS (`EXP5`)** | `TESE_QOS_OVERRIDE_JSON` em `dds-dataspace::qos::profiles` | Validado em **870 runs multi-host** (19 políticas + 5 perfis + 5 degradações `tc netem`). |
| **Failpoint de outbox (`EXP7` S4)** | `TESE_FAILPOINT_AFTER_OUTBOX_WRITE=1` no `workflow-engine` | Compilado em `wf-run` (`clippy -D warnings` verde). |
| **`det-responder --protocol cloud`** | Modo `cloud` (`LLM.CloudRequest`/`Result`/`Error`/`ProviderStatus`) + `--chunks`, `--fail-after-chunks`, `--fail-every` | Testes unitários + build `--release` `NEEDED_ddsc=0` verdes. |
| **`policy-pub` CLI (`EXP9`)** | Novo binário `policy-pub` (`snapshot` e `update` incremental) | Validado ao vivo contra `policy-engine` em `EXP9` C09 (p50 `331,7 ms`). |
| **PKI DDS Security + `netem_guard.sh`** | Scripts reproduzíveis em `specs/915-dissertacao-experimentos/scripts/` (`priomap 1...1` isolando UDP/RTPS na banda `1:3`, protegendo SSH TCP/22 na banda `1:1` e TCP geral na `1:2`, com watchdog automático) | `EXP9` C10/C12 (OpenSSL PKI auth+encrypt + bloqueio de intruso) e `EXP5` Etapa 3 na NIC real `ens18` validados sem perda de SSH e com rollback automático verificado. |
| **Dataset `EXP6` (100 prompts) + Motor Estatístico** | `exp6_prompts_100.jsonl`, `exp6_schema.json`, `exp6_annotation_eval{1,2}.jsonl`, `exp6_kappa.py`, `baselines/dissertation/*` | `pytest`: **8/8 verdes** (TOST, Bootstrap, Clopper–Pearson, Holm, $\kappa$, Gini, `PaidApiGate`, `exp13_verify` P1–P8). |

---

## 2. Resultados Empíricos Multi-Host Completos — Bloco 2 (`EXP5` e `EXP8`, `n = 30`/condição)

### 2.1 `EXP5` (HP1 — Políticas de QoS, 870 runs multi-host em `.61`–`.63`, domínio `190`)

Artefatos brutos: [`results/exp5_multihost_full/summary.json`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/exp5_multihost_full/summary.json) e [`exp5.jsonl`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/exp5_multihost_full/exp5.jsonl).

- **Etapa 1 — 6 famílias / 19 políticas isoladas (570 runs, `n = 30` cada):** em LAN limpa sem perda, todas as 19 configurações atingiram **`delivery_rate = 1,0000`** (`p50 = 307,7–308,1 ms`, `p95 = 309,0–309,9 ms`, vazão `23,81–24,10 rps`). As declarações HP1 (IC95 por bootstrap + TOST ±5%) estão consolidadas em `hp1_declarations_step1`.
- **Etapa 2 — 5 perfis canônicos completos (150 runs, `n = 30` cada):**

| Perfil Canônico | Durabilidade / Ownership | Vazão p50 (rps) | Latência p50 / p95 (ms) | Entrega Média | Achado Científico (HP1) |
|---|---|---:|---:|---:|---|
| **`QoS_Critical`** | `Reliable + TransientLocal + Exclusive` | 24,08 | 307,9 / 309,4 | **1,0000** | Referência confiável: 100% de entrega em 30/30 execuções. |
| **`QoS_Balanced`** | `Reliable + Volatile + Exclusive` | 24,08 | 307,8 / 309,1 | 0,9667 | `Volatile` perdeu 1/30 run por corrida na descoberta SEDP inicial. |
| **`QoS_LowCost`** | `BestEffort + Volatile + Exclusive` | 24,10 | 307,6 / 309,2 | 0,9333 | `Volatile` perdeu 2/30 runs na descoberta fria. |
| **`QoS_StreamLike`** | `BestEffort + Volatile + Exclusive` | 23,94 | 307,8 / 309,3 | 0,9333 | Mesmo comportamento de partida fria `Volatile`. |
| **`QoS_Failover`** | `Reliable + TransientLocal + Shared` | **0,71** | 307,2 / 307,3 | **0,3924** | **`efeito_observavel` severo:** `Ownership::Shared` no perfil legado quebra a arbitragem de claim entre agentes em `.61` e `.62`, comprovando empiricamente por que o contrato canônico exige `Ownership::Exclusive` em `Tasks`. |

- **Etapa 3 — Degradação controlada na NIC real `ens18` da `.63` (`tc netem`, 150 runs, `n = 30` cada, sobre QoS de referência de produção `Reliable + TransientLocal + Exclusive`):**

| Condição (`ens18`) | Vazão p50 (rps) | Latência p50 / p95 (ms) | Entrega Média | Contadores Kernel (`tc -s qdisc` banda `30: netem`) | Declaração HP1 (Vazão / p50 / Entrega) |
|---|---:|---:|---:|---|---|
| `baseline_0ms_0pct` (`Reliable`) | 24,58 | 307,9 / 309,8 | **1,0000** | — (qdisc limpo) | Referência |
| `netem_20ms_5ms_0pct` (`Reliable`) | 22,42 | 329,5 / 332,7 | **1,0000** | `6 497` pkts (`2,61 MB`), `0` descartes | `efeito` / `efeito` / `sem_efeito` |
| `netem_50ms_10ms_2pct` (`Reliable`) | 18,96 | 362,5 / 367,9 | **1,0000** | `5 743` pkts (`2,37 MB`), **`116` descartes** | `efeito` / `efeito` / `sem_efeito` |
| `netem_50ms_10ms_5pct` (`Reliable`) | 18,68 | 363,0 / 400,5 | **1,0000** | `5 763` pkts (`2,36 MB`), **`280` descartes** | `efeito` / `efeito` / `sem_efeito` |
| `netem_50ms_10ms_5pct_best_effort` | **0,00** | 0,0 / 0,0 | **0,0400** | `1 272` pkts (`0,70 MB`), **`67` descartes** | **`efeito` / `efeito` / `efeito`** |

> **Evidência decisiva de HP1:** sob `50 ms + 10 ms jitter + 5% perda` na NIC física `ens18`, `Reliable` recuperou **100% dos 280 pacotes RTPS descartados pelo kernel** (`delivery_rate = 1,0000`, `p95 = 400,5 ms`), enquanto `BestEffort` colapsou para **`4,0%` de entrega** (`96%` de timeouts). O SSH permaneceu 100% isolado e o rollback da qdisc foi verificado em todas as transições.

---

### 2.2 `EXP8` (Distribuição e Elasticidade, 330 runs multi-host em `.61`–`.63`, domínio `191`)

Artefatos brutos: [`results/exp8_multihost_full/summary.json`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/exp8_multihost_full/summary.json) e [`exp8.jsonl`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/exp8_multihost_full/exp8.jsonl).

- **8.1 Escala de máquinas (`1 vs 2 vs 3` máquinas, 6 agentes fixos + controles de troca de papéis, `n = 30` cada):**

| Configuração | Máq. | Vazão p50 (rps) | Latência p50 (ms) | Gini Agentes | Distribuição por Host (tarefas) |
|---|---:|---:|---:|---:|---|
| `m1_vm63` (local) | 1 | 48,00 | 308,0 | 0,140 | `vm63: 2 400` (100%) |
| `m1_vm61_swap` (controle swap) | 1 | 47,62 | 308,1 | 0,142 | `vm61: 2 400` (100%, Δ −0,8% → zero viés de hardware) |
| `m2_vm63_vm62` | 2 | 47,62 | 307,8 | 0,143 | `vm62: 1 173` (48,9%) · `vm63: 1 227` (51,1%) |
| `m2_vm61_vm62_swap` (controle swap) | 2 | 47,24 | 307,9 | 0,154 | `vm62: 1 148` (47,8%) · `vm61: 1 252` (52,2%) |
| **`m3_vm61_vm62_vm63`** | **3** | **47,62** | **307,8** | **0,154** | `vm61: 780` (32,5%) · `vm62: 747` (31,1%) · `vm63: 873` (36,4%) |

- **8.2 Escala de agentes (`2, 4, 8, 16` agentes distribuídos nas 3 máquinas fixas, `n = 30` cada):**
  - `k = 2`: `24,58 rps` (ref. `1,000`), `p50 = 307,8 ms`, `Gini = 0,089`
  - `k = 4`: `47,64 rps` (**eficiência `96,9%`**), `p50 = 308,1 ms`, `Gini = 0,103`
  - `k = 8`: `92,40 rps` (**eficiência `94,0%`**), `p50 = 308,0 ms`, `Gini = 0,100`
  - **`k = 16`: `178,07 rps` (eficiência `90,6%`, dentro da faixa descritiva ±15% de H2 `[85%, 115%]`)**, `p50 = 308,8 ms`, `Gini = 0,104`
- **8.3 Entrada e saída dinâmica sob carga (`join` em `.63` em `t=1,2 s` + `kill -9` abrupto em `.62` em `t=2,4 s` com `orchestrator` ativo, `n = 30`):**
  - **`delivery_rate = 1,0000` em 30/30 execuções** (`min = 1,0`, `max = 1,0`, zero perdas), `p50 = 307,7 ms`, `p95 = 310,0 ms`.
  - O agente entrante dinâmico assumiu trabalho em **30/30 execuções** (mediana `35,0` tarefas/run, média `34,9`, min `16`, máx `59`).
- **8.4 Capacidades heterogêneas de slots (`slots = 2:4:8` em `.61`/`.62`/`.63`, `n = 30`):**
  - Frações esperadas: `14,3% / 28,6% / 57,1%`
  - Frações observadas (média em 30 runs): **`14,6%` (`p50=14,3%`) / `29,4%` / `56,0%`** (**erro absoluto médio `< 1,1 p.p.`** sem despachante central), `40,50 rps`, **`delivery_rate = 1,0000`** em 30/30 runs.

---

## 3. Resumo Geral — Blocos 1 a 5 (15/15 PASS)

Artefatos consolidados: [`results/REPORT_915.md`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/REPORT_915.md), [`results/campaign_index.json`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/campaign_index.json) e [`results/tab_campanha_915.tex`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/tab_campanha_915.tex).

| Bloco | Exp. | Modo | Status | Principais Achados Empíricos |
|---|---|---|---|---|
| **B1** | **EXT0** | full | **PASS** | **45/45 byte-idênticos** e **45/45 eventos idênticos** (`seq_3`, `fork_join_4`, `dag_6_two_joins`: MAF, LangGraph, DDS). |
| **B1** | **EXT1** | full (30 runs) | **PASS** | Fecha a Ameaça #12 do Cap. 5: `t_comm = 531,51 ms` (77,1%), `t_ownership_confirm = 153,99 ms` (22,3%), `t_assign = 0,45 ms`, `t_backend = 3,09 ms`, `t_output_publish = 0,54 ms`. Erro de fechamento `0,00%`; overhead `-1,19 ms`; H1 TOST (±20 ms): `NAO-equivalente`. |
| **B1** | **EXT3** | full (30 runs) | **PASS** | Concorrência `c ∈ {1, 2, 4, 8}` em DDS e MAF (`<LAN>.63`); H2 em `c=8`: `NAO-equivalente`. |
| **B1** | **EXT4** | full (30 runs) | **PASS** | Mesma falha lógica no início de C em DDS e MAF: H3 `NAO-equivalente`, **0 duplicações**. |
| **B1** | **EXT-C** | full (rajada) | **PASS** | **15.157 tasks reais** em rajada, **0 duplicações** (`k=2/4/8`: Gini `0,000 / 0,005 / 0,026`, p50 `~51,1 ms`). |
| **B1** | **EXT2** | dry-run | **PASS** | Contrato validado; inferência local descartada por custo energético superior (ver [`ANALISE_CUSTO_ENERGIA_915.md`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/ANALISE_CUSTO_ENERGIA_915.md)); OpenRouter bloqueado (`US\$ 0,00`). |
| **B2** | **EXP5** | **full multi-host** | **PASS** | **870 runs (`.61`–`.63`, `n=30`)**: 19 políticas + 5 perfis (`QoS_Failover` `Shared` = `0,392` vs `QoS_Critical` `1,000`) + `tc netem` real em `ens18` (`Reliable` `1,000` sob 5% perda vs `BestEffort` `0,040`). |
| **B2** | **EXP8** | **full multi-host** | **PASS** | **330 runs (`.61`–`.63`, `n=30`)**: 1→3 máquinas (`−0,8%`), 2→16 agentes (`178,07 rps`, **90,6%** eff.), join+`kill -9` (`100%` conclusão, 30/30 joiner), slots `2:4:8` (`14,6%/29,4%/56,0%`). |
| **B3** | **EXP6** | full (A) | **PASS** | Parte A: **100/100 prompts** validados. Parte B bloqueada aguardando **2º avaliador humano** ($\kappa \ge 0,75$, sem IA) + aprovação financeira. |
| **B3** | **EXP7** | full | **PASS** | **9/9 cenários** (reidratação SQLite + `plan_hash`, outbox failpoint, cenário residual Cap. 5 + limitação cross-host documentada). |
| **B4** | **EXP9** | full | **PASS** | **12/12 cenários**, **0 permissões indevidas**; `PolicyUpdate` real (`p50 = 331,73 ms`); PKI OpenSSL DDS Security validada (autenticado OK; intruso bloqueado). |
| **B4** | **EXP10** | full (A) | **PASS** | **12/12 cenários** loopback + Ledger SQLite: até **`256/256` (`760,5 rps`)** sem perdas; orçamento fail-closed; reconciliação exata. `EXP10-B` live bloqueado (`US\$ 0,00`). |
| **B4** | **EXP11** | full | **PASS** | **9/9 cenários MCP**, **0 escritas fora do sandbox**. |
| **B4** | **EXP12** | full + Figs | **PASS** | **10/10 execuções** em `studio-noded` real (`p50 = 15,64 ms`, máx `18,17 ms < 2 s`) + **Figuras 23, 24 e 25 capturadas em 1920×1080 via `Xvfb`** sobre a malha real `.61`–`.63` (domínio `197`). |
| **B5** | **EXP13** | dry-run | **PASS** | **6/6 runs** (3 limpos + 3 com falhas), **8/8 propriedades P1–P8** verdes. `EXP13-B` via OpenRouter bloqueado (`US\$ 0,00`). |

---

## 4. Figuras do Studio Capturadas em Alta Resolução (1920×1080, `Xvfb`, Malha Real `.61`–`.63`)

Todas as 3 figuras foram capturadas automaticamente sobre 3 instâncias reais de `studio-noded` (`studio-vm61/62/63`, protocolo v1.0 `OK`), 3 agentes DDS reais (`agent-vm61/62/63-01`) e 1 monitor `orchestrator` no domínio `197`, e inspecionadas visualmente:

- **Figura 23 (Topologia DDS — tela 3.11):** [`figures/fig23_studio_topologia_dds.png`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/figures/fig23_studio_topologia_dds.png) — 3 nós Studio, 3 agentes DDS, 36 eventos drenados, malha RTPS convergida e 5 tarefas `DONE` distribuídas entre `.61`/`.62`/`.63`.
- **Figura 24 (Máquinas — tela 3.10):** [`figures/fig24_studio_maquinas.png`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/figures/fig24_studio_maquinas.png) — 3/3 nós descobertos via `Studio.NodePresence`, sondas HTTP `protocolo 1.0 (OK)`, barras de lease 10 s, 0 falhas de auth e topologia SPDP/SEDP.
- **Figura 25 (Workflow A→B→C — tela 3.12):** [`figures/fig25_studio_workflow.png`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/figures/fig25_studio_workflow.png) — execução real concluída em `934 ms` (`A: 306 ms + B: 308 ms + C: 308 ms`), 3 cartões de estágio e tabela de auditoria `3 / 3 DELIVERED`.

---

## 5. Pendências Restantes (Dependentes de Decisão do Autor)

1. **Aprovação financeira OpenRouter (teto preservado em US\$ 20,00; gasto atual US\$ 0,00):**
   - Ver tabela completa em [`ANALISE_CUSTO_ENERGIA_915.md`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/ANALISE_CUSTO_ENERGIA_915.md): o conjunto dos 4 blocos em nuvem (`EXT2` + `EXP6-B` + `EXP10-B` + `EXP13-B`) está estimado em **US\$ 0,36 (R\$ 1,99)** na configuração recomendada (`deepseek-v4.1-flash` + `gpt-6-luna`), contra **US\$ 0,87 (R\$ 4,81)** somente em eletricidade no servidor local.
   - Sem depender da avaliação humana, `EXP10-B` + `EXP13-B` + `EXT2` podem ser executados primeiro por **~US\$ 0,084 (R\$ 0,46)**.
2. **Segunda avaliação humana do `EXP6` (obrigatório $\kappa \ge 0,75$, sem IA):**
   - Preencher independentemente [`datasets/exp6_annotation_eval2.jsonl`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/datasets/exp6_annotation_eval2.jsonl) e executar [`datasets/exp6_kappa.py`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/datasets/exp6_kappa.py) antes de liberar `EXP6-B`.
3. **Revisão e merge do PR em rascunho:** `feat/dissertation-experiments-915` → `main` (aberto como `--draft`, sem merge).
