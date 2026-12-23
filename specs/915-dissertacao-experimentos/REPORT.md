# Relatório Consolidado da Campanha Experimental da Dissertação (Fase 915 — Capítulos 5 e 6)

- **Data:** 2026-12-22 / 2026-12-23 (atualizado com **Fase 916** + **Fase 917 — Rodada 1 em nuvem via OpenRouter**)
- **Branch:** `feat/cloud-experiments-917` (sobre `main` `bc50e28`, após merge do PR #17 com Fases 915 + 916 e 9/9 CI verde)
- **Cluster Linux:** VMs `<LAN>.61` (`enp6s18`), `<LAN>.62` (`ens18`), `<LAN>.63` (`ens18`) e `<LAN>.64` (build Studio + captura `Xvfb` 1920×1080) — todos os binários `--release` estáticos com `CYCLONEDDS_STATIC=1` (`NEEDED_ddsc=0`) e SHA-256 idênticos entre nós.
- **Orçamento gasto em OpenRouter (Campanha completa em nuvem — 4 blocos: `EXP10-B`, `EXP13-B`, `EXT2`, `EXP6-B`):** **US\$ 0,1729** nas 4 rodadas finais consolidadas (**US\$ 0,2466 / ~R\$ 1,36** de delta total real na conta OpenRouter incluindo calibração — **1,23% do teto de US\$ 20,00**; saldo preservado > US\$ 19,75). **Todos os 15/15 experimentos dos Blocos 1–5 estão 100% concluídos.**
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
| **B1** | **EXT1** | full (30 runs, **Fase 916**) | **PASS** | **111× mais rápido** em 0 ms (`689,8 → 6,21 ms`; **−38,1% vs LangGraph `10,03 ms`**; Δ vs MAF `3,69 ms` = `+2,58 ms`) e **2,58×** em 50 ms (`405,2 → 156,78 ms` vs LangGraph `161,82 ms`, MAF `154,50 ms`). **H1 TOST (±20 ms): `EQUIVALENTE`** em ambos os atrasos; erro de fechamento das 5 parcelas `< 0,01%`. |
| **B1** | **EXT3** | full (30 runs, **Fase 916**) | **PASS** | **19,5× mais vazão** em `c=8` (`11,47 → 224,00 wf/s`, min `212,08` > máx MAF `210,17 wf/s`): **supera o MAF (`203,00 wf/s`) em +10,3%** (Hodges–Lehmann `+22,07 wf/s`, `IC90 [+17,42; +38,45]`) com **menor latência p95** (`33,65 ms`, dp `0,87 ms` vs MAF `35,61 ms`, máx `685,7 ms`). Também vence o MAF em `c=2` (`92,47` vs `90,14 wf/s`). |
| **B1** | **EXT4** | full (30 runs, **Fase 916**) | **PASS** | **106× mais rápido** na falha lógica em C (`2.229,5 → 20,98 ms` vs MAF `1,33 ms`), **0 duplicações** — **H3 TOST (±500 ms): `EQUIVALENTE`** (`p = 0,0`, `IC90 [19,41; 19,84] ms`). |
| **B1** | **EXT-C** | full (rajada, **Fase 916**) | **PASS** | **17.118 tasks reais** em rajada, **0 duplicações (`0/17.118`)**: `k=2` (`0,00%` conflito, Gini `0,0001`), `k=4` (`0,11%` conflito, `p50=9,13 ms`, Gini `0,0091`), `k=8` (`0,04%` conflito, `p50=9,10 ms`, Gini `0,0151`). |
| **B1** | **EXT2** | **full live OpenRouter (`n=30`)** | **PASS** | **672 chamadas reais** (`deepseek/deepseek-v4.1-flash-1017`, custo **US\$ 0,0993**, `672/672` custos conhecidos, `0` reservas abertas): `no_tools` **DDS `T_extra = 4,34 ms` (`0,107%`)** vs MAF `19,81 ms` (`0,457%`) e LangGraph `25,34 ms` (`0,577%`) — **H1 TOST (±20 ms) `EQUIVALENTE` vs MAF (`Δ = −15,20 ms`)** e `T_total` p50 `4.171 ms` vs MAF `4.432 ms` (**H1 ±10% `EQUIVALENTE`**); `with_mcp_fs` **DDS `T_extra = 4,90 ms` (`0,111%`)** vs MAF `17,02 ms` e LangGraph `18,21 ms` (**H1 `EQUIVALENTE`**, `writes_outside_sandbox = 0`). |
| **B2** | **EXP5** | **full multi-host** | **PASS** | **870 runs (`.61`–`.63`, `n=30`)**: 19 políticas + 5 perfis (`QoS_Failover` `Shared` = `0,392` vs `QoS_Critical` `1,000`) + `tc netem` real em `ens18` (`Reliable` `1,000` sob 5% perda vs `BestEffort` `0,040`). |
| **B2** | **EXP8** | **full multi-host** | **PASS** | **330 runs (`.61`–`.63`, `n=30`)**: 1→3 máquinas (`−0,8%`), 2→16 agentes (`178,07 rps`, **90,6%** eff.), join+`kill -9` (`100%` conclusão, 30/30 joiner), slots `2:4:8` (`14,6%/29,4%/56,0%`). |
| **B3** | **EXP6** | **full (A + B live OpenRouter)** | **PASS** | Parte A: **100/100 prompts** validados; dupla anotação humana ($\kappa = 1{,}0000$ nos 4 campos de decisão da IA; $\kappa = 0{,}9782$ pós-consenso Opção B em `qos_profile`, diretiva sempre definida pelo chamador). **Parte B live (`openai/gpt-6-luna`, `100 × 5 = 500` chamadas, `0` erros, US\$ 0,0703):** validade sintática JSON Schema **`100,0%` (`500/500`)**, aciclicidade DAG **`99,8%` (`499/500`)**, consistência intra-prompt `5/5` = **`82/100`** (`94,2%` média), preservação da diretiva de QoS do chamador **`100,0%`**, fidelidade semântica `5/5` campos = **`91,2%` (`456/500`)**. |
| **B3** | **EXP7** | full | **PASS** | **9/9 cenários** (reidratação SQLite + `plan_hash`, outbox failpoint, cenário residual Cap. 5 + limitação cross-host documentada). |
| **B4** | **EXP9** | full | **PASS** | **12/12 cenários**, **0 permissões indevidas**; `PolicyUpdate` real (`p50 = 331,73 ms`); PKI OpenSSL DDS Security validada (autenticado OK; intruso bloqueado). |
| **B4** | **EXP10** | **full (A + B live OpenRouter)** | **PASS** | Parte A: **12/12 cenários** loopback + Ledger (`256/256`, `760,5 rps`). **Parte B live:** **30/30 chamadas reais** via `policy-engine` + `llm-gateway` + `agent --engine dds-gateway` + `submit-daemon` (`p50 = 1.540,8 ms`, `30/30` respostas exatas, `30/30` reservas reconciliadas, custo **US\$ 0,00035**, `403/no_snapshot` e `402/budget_exceeded` fail-closed validados ao vivo). |
| **B4** | **EXP11** | full | **PASS** | **9/9 cenários MCP**, **0 escritas fora do sandbox**. |
| **B4** | **EXP12** | full + Figs | **PASS** | **10/10 execuções** em `studio-noded` real (`p50 = 15,64 ms`, máx `18,17 ms < 2 s`) + **Figuras 23, 24 e 25 capturadas em 1920×1080 via `Xvfb`** sobre a malha real `.61`–`.63` (domínio `197`). |
| **B5** | **EXP13** | **full live OpenRouter (B)** | **PASS** | **6/6 runs integrados de 16 etapas** (3 limpos + 3 com falhas reais: `kill -9` no agente, restart do `llm-gateway`, crash/reidratação do outbox SQLite) com `openai/gpt-6-luna` + `deepseek/deepseek-v4.1-flash-1017` + `policy-engine` + `mcp-gateway` + `studio-noded`: **48/48 propriedades P1–P8 = PASS**, `29/29` custos conhecidos, `0` reservas abertas, custo **US\$ 0,00298**. |

---

## 3.5 Onda de Otimização (Fase 916) — Antes (915) × Depois (916) × MAF 1.18.0 × LangGraph 1.2.11

Mantendo **100% da arquitetura DDS descentralizada** (`Ownership::Exclusive`, sem broker central, **0 duplicações**), foram corrigidos os 4 gargalos estruturais revelados pela decomposição do `EXT1` da Fase 915:

1. **Cliente DDS persistente (`submit-daemon`) + roteamento $O(1)$ por `task_id` (`DashMap`):** eliminou o custo de spawn/SEDP por tarefa (`~177 ms × 3 = 531 ms`) e o fan-out $O(C^2)$ do `broadcast::channel` em [`crates/client/src/lib.rs`](file:///z:/tese/src/rust/crates/client/src/lib.rs) e [`crates/client/src/bin/submit_daemon.rs`](file:///z:/tese/src/rust/crates/client/src/bin/submit_daemon.rs).
2. **Rendezvous Hashing (HRW) simétrico + Fast-Confirm adaptativo (`HrwFast`):** em [`crates/agent/src/claim.rs`](file:///z:/tese/src/rust/crates/agent/src/claim.rs) e [`crates/agent/src/dds.rs`](file:///z:/tese/src/rust/crates/agent/src/dds.rs), cada agente observa `AgentRegistry` e calcula o ranking determinístico ponderado por `slots_total` (conhecimento comum simétrico):
   - Agente único estável → confirmação `0 ms` (readback imediato);
   - Rank 0 em topologia estável sem fila de slot (`slot_wait < 2 ms`) → `8 ms` (`AGENT_HRW_CONFIRM_DELAY_MS`); sob saturação/mudança de topologia/jitter → escala automaticamente para `50 ms`;
   - Backups (Rank $\ge 1$) observam o mesh em tarefa leve **sem bloquear `claim_permits`**, assumindo só se o Rank 0 falhar/saturar (`confirm_delay = 50 ms`). `AGENT_CLAIM_MODE=legacy` preserva o comportamento histórico para ablação.
3. **Fast-Requeue cooperativo em falhas lógicas retentáveis (`EXT4`):** após falha lógica transitória (`is_retryable_logical_error`, preservando fail-closed em política/orçamento/deadline), o agente executa `unregister_task_sync` + `unmark_claimed` + republicação `PENDING` com `retry_count + 1` (rotacionando o Rank 0 HRW para outro agente saudável) sem esperar o reaper de `2 s`.
4. **HTTP `TCP_NODELAY` + pool idle (`64`):** em [`crates/agent/src/engine_http.rs`](file:///z:/tese/src/rust/crates/agent/src/engine_http.rs).

### Tabela Comparativa Consolidada (`n = 30` por condição na VM `<LAN>.63`)

| Benchmark / Métrica | DDS Antes (Fase 915) | **DDS Depois (Fase 916)** | Ganho (915→916) | MAF 1.18.0 | LangGraph 1.2.11 | Veredito Estatístico (Fase 916 vs MAF) |
|---|---:|---:|---:|---:|---:|---|
| **EXT0** Equivalência funcional | 45/45 | **45/45** | = | 45/45 | 45/45 | **PASS** (100% byte- e event-idêntico) |
| **EXT1** `0 ms` (3 estágios, p50) | 689,8 ms | **6,21 ms** | **111× mais rápido** | 3,69 ms | 10,03 ms | **H1 TOST (±20 ms): `EQUIVALENTE`** (Δ `+2,58 ms`; **−38,1% vs LangGraph**) |
| **EXT1** `50 ms` (3 estágios, p50) | 405,2 ms | **156,78 ms** | **2,58× mais rápido** | 154,50 ms | 161,82 ms | **H1 TOST (±20 ms): `EQUIVALENTE`** (Δ `+2,38 ms`; **−3,1% vs LangGraph**) |
| **EXT3** `c=2` vazão p50 / lat p95 | ~11 wf/s | **92,47 wf/s** / **21,4 ms** | **~8×** | 90,14 wf/s / 21,8 ms | — | **DDS supera MAF** (+2,6% vazão, −0,4 ms p95) |
| **EXT3** `c=8` vazão p50 (min–máx) | 11,47 wf/s | **224,00 wf/s** (`212–237`) | **19,5× mais vazão** | 203,00 wf/s (`7,7–210`) | — | **DDS ESTRITAMENTE SUPERIOR ao MAF** (+10,3% mediana, `HL = +22,07 wf/s`, 30/30 runs acima do máx do MAF) |
| **EXT3** `c=8` latência p95 (dp) | ~500 ms | **33,65 ms** (dp `0,87 ms`) | **~15× menor** | 35,61 ms (dp `118,7 ms`) | — | **DDS menor p95 e 136× menor variância** (`HL = −1,87 ms`) |
| **EXT4** Falha lógica C (p50 / dup) | 2.229,5 ms / 0 | **20,98 ms / 0 dup** | **106× mais rápido** | 1,33 ms / 0 | — | **H3 TOST (±500 ms): `EQUIVALENTE`** (`p = 0,0`, **0 duplicações**) |
| **EXT-C** `k=2 / 4 / 8` (17.118 tasks) | 0 dup; confl 26–74%; p50 ~51 ms | **0 dup; confl 0,00 / 0,11 / 0,04%; p50 9,10 ms (`k=8`)** | **−99,8% conflitos / 5,6× menor p50** | — | — | **PASS** (Gini `0,0001 / 0,0091 / 0,0151`, **0/17.118 duplicações**) |

- **Gate anti-duplicação adversário (`t07_jitter15_k4` + `k=2,4,8`):** **0 duplicações e 0 timeouts em 6.157 tarefas** (`0,00%` conflito em `k=2` e `k=8`, `0,06%` em `k=4`, `0,92%` sob jitter artificial de `15 ms`).
- **Verificação multi-host `EXP8` (piloto `n=3` em `.61`–`.63` com HRW simétrico, [`results/phase916_exp8_pilot/exp8/summary.json`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/phase916_exp8_pilot/exp8/summary.json)):** superou a Fase 915 em todas as escalas (`k=2`: `26,35 rps`, `k=4`: `51,02 rps`, `k=8`: `100,95 rps` `eff=95,8%`, `k=16`: `184,62 rps` vs `178,07 rps`; latência p50 reduzida em `~38–40 ms` de `308 → 268 ms`), **100% entrega** no `kill -9` dinâmico (3/3 participações do entrante) e proporcionalidade heterogênea `2:4:8` em **`14,5% / 29,7% / 55,8%`** (esperado `14,3% / 28,6% / 57,1%`).

---

## 3.6 Rodada 1 em Nuvem via OpenRouter (Fase 917 — `EXP10-B`, `EXP13-B`, `EXT2`)

Executada na VM `<LAN>.63` após o merge do PR #17 (`bc50e28`), com todos os serviços Rust ativos em `--release` estático (`policy-engine`, `llm-gateway`, `agent --engine dds-gateway`, `submit-daemon`, `mcp-gateway`, `orchestrator`, `studio-noded`) e conciliação integral em `Ledger` SQLite fail-closed:

- **`EXP10-B` live** ([`results/phase917_cloud/exp10_b/summary.json`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/phase917_cloud/exp10_b/summary.json)): **30/30 chamadas reais** (`10` sequenciais + `20` em `c=5`) com `deepseek/deepseek-v4.1-flash-1017` (`p50 = 1.540,8 ms`, `ttfc p50 = 1.539,5 ms`, `30/30` respostas exatas, `30/30` reservas reconciliadas no SQLite, custo total **`351 µUSD` = US\$ 0,00035**). Comprovou ao vivo tanto `403/no_snapshot` (sem `Security.PolicySnapshot`) quanto `402/budget_exceeded` (`budget_micro_usd = 1`).
- **`EXP13-B` live** ([`results/phase917_cloud/exp13_b/summary.json`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/phase917_cloud/exp13_b/summary.json)): **6/6 runs integrados de 16 etapas** (`clean-1..3` + `fault-1` `kill -9` no agente, `fault-2` restart do `llm-gateway`, `fault-3` crash/reidratação do journal/outbox SQLite) usando `openai/gpt-6-luna` (JSON Schema estrito `plan_proposal_v2` sem `temperature`) + `deepseek/deepseek-v4.1-flash-1017` (estágios `A→B→C`) + sandbox MCP (`writes_outside_sandbox = 0`) + `studio-noded` ao vivo (`0,9–34,9 ms`): **48/48 propriedades P1–P8 = PASS**, `29/29` custos conhecidos, `0` reservas abertas, custo total **`2.978 µUSD` = US\$ 0,00298**.
- **`EXT2` live (`n = 30` runs pareados × 2 condições)** ([`results/phase917_cloud/ext2/summary.json`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/phase917_cloud/ext2/summary.json)): **672 chamadas reais** (`40.485` tokens entrada, `137.888` saída, `672/672` custos conhecidos, `0` reservas abertas, custo total **`99.260 µUSD` = US\$ 0,0993**, paridade exata DDS `29.509 µUSD` vs MAF `29.661 µUSD` dentro de `0,5%`):

| Condição (`EXT2`, `n=30`) | Braço | `T_total` p50 (ms) | `T_backend` p50 (ms) | **`T_extra` p50 (ms)** | **`T_extra / T_total`** | H1 TOST `T_extra` (±20 ms) vs DDS |
|---|---|---:|---:|---:|---:|---|
| **`no_tools`** | Direct | 4.238,8 | 4.220,9 | 14,72 | 0,345% | — |
| **`no_tools`** | MAF 1.18.0 | 4.431,9 | 4.410,5 | 19,81 | 0,457% | **`EQUIVALENTE`** (`Δ = −15,20 ms` a favor do DDS) |
| **`no_tools`** | LangGraph 1.2.11 | 4.412,7 | 4.389,5 | 25,34 | 0,577% | **DDS estritamente menor** (`Δ = −21,22 ms`) |
| **`no_tools`** | **DDS-Rust (Fase 916)** | **4.171,0** | **4.166,2** | **4,34** | **0,107%** | **Referência (fração H1 ±10 pp vs MAF/LG: `EQUIVALENTE`; exploratório `T_total` ±10% vs MAF: `EQUIVALENTE`)** |
| **`with_mcp_fs`** | MAF 1.18.0 | 4.733,1 | 4.708,3 | 17,02 | 0,362% | **`EQUIVALENTE`** (`Δ = −12,29 ms` a favor do DDS) |
| **`with_mcp_fs`** | LangGraph 1.2.11 | 4.254,0 | 4.231,2 | 18,21 | 0,439% | **`EQUIVALENTE`** (`Δ = −13,70 ms` a favor do DDS) |
| **`with_mcp_fs`** | **DDS-Rust (Fase 916)** | **4.308,1** | **4.300,3** | **4,90** | **0,111%** | **Referência (fração H1 ±10 pp vs MAF/LG: `EQUIVALENTE`; `writes_outside_sandbox = 0`)** |

> *Endpoint pré-registrado de fração (`T_extra / T_total`, MEI `±10,00 pp`, calculado sobre `ext2.jsonl`, `n = 30` pareado):* **H1 `EQUIVALENTE` nas 4 comparações** — `no_tools`: DDS vs MAF `Δ = −0,3492 pp` (`IC90 [−0,3784; −0,3201] pp`), DDS vs LangGraph `Δ = −0,4811 pp` (`IC90 [−0,5158; −0,4464] pp`); `with_mcp_fs`: DDS vs MAF `Δ = −0,2597 pp` (`IC90 [−0,2869; −0,2325] pp`), DDS vs LangGraph `Δ = −0,3206 pp` (`IC90 [−0,3527; −0,2886] pp`). O teste sobre `T_total` (±10%) permanece rotulado como **exploratório**.
>
> *Nota metodológica de fronteira de relógio:* nos braços Python (Direct/MAF/LangGraph), `T_backend` mede exclusivamente a chamada HTTP ao OpenRouter, de modo que a reserva/reconciliação síncrona no `Ledger` SQLite entra em `T_extra` (`~14–25 ms`). No braço DDS-Rust, `T_backend` mede a execução do estágio dentro do `llm-gateway` (`crates/openrouter/src/client.rs::attempt`), onde `try_reserve()` e `settle()` também são síncronos — portanto o custo do SQLite WAL em Rust está contabilizado em `T_backend` enquanto `T_extra = 4,34–4,90 ms` (`0,11%`) isola o overhead puro de transporte/coordenação DDS (`submit-daemon → Tasks → HRW → TaskOutput`). Essa diferença de fronteira do ledger deve ser considerada ao comparar `T_extra` absoluto entre Python e Rust; mesmo sob o teto conservador do tempo total em nuvem (`~4.170–4.730 ms`), ambos os overheads ficam abaixo de `0,6%` do tempo total.

- **`EXP6-B` live (`100 prompts × 5 repetições = 500 chamadas` em `openai/gpt-6-luna`)** ([`results/phase917_cloud/exp6_b/summary.json`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/results/phase917_cloud/exp6_b/summary.json), [`datasets/exp6_kappa_report.json`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/datasets/exp6_kappa_report.json)):
  - **Regra arquitetural (orientação do orientador):** o perfil de QoS (`qos_profile`) é **sempre definido pelo chamador** (`directives.qos_profile`), nunca inferido pela IA; o `luna-planner` apenas decide os 4 atributos estruturais (`mode`, `topology`, `requires_tools`, `should_reject_or_clarify`) e preserva fielmente a diretiva de QoS recebida.
  - **Concordância humana inter-anotador (`100/100` pareados):** **$\kappa = 1{,}0000$** nos 4 campos de decisão da IA (`expected_mode`, `expected_topology`, `requires_tools`, `should_reject_or_clarify`); em `expected_qos_profile`, $\kappa_{\text{pré}} = 0{,}7326$ (quando `directives` estava oculto) e **$\kappa_{\text{pós}} = 0{,}9782$** após consenso humano (Opção B, preservando a divergência legítima de `exp6-082`).
  - **Resultados medidos (`500/500` chamadas, `0` erros, `p50 = 2.391 ms`, `292.130` in / `82.242` out, custo `70.329 µUSD` = US\$ 0,0703, `500/500` custos conhecidos, `0` reservas abertas):**
    - Validade sintática JSON Schema `plan-proposal.v2` (`strict: true`): **`100,0%` (`500/500`, IC95 `[99,26%; 100,0%]`)**.
    - Aciclicidade e integridade de DAG: **`99,8%` (`499/500`)** — o único caso rejeitado (`exp6-090`, rep 0) apresentou divergência de 1 acento entre nó (`inferencia_primaria_com_timeout`) e aresta (`inferência_primaria_com_timeout`), demonstrando empiricamente a necessidade da validação determinística do compilador Rust (`04_dag_validation`) mesmo sob JSON Schema estrito.
    - Consistência intra-prompt (5 repetições): **`82/100`** prompts com assinatura estrutural idêntica em 5/5 repetições (`94,2%` de concordância média).
    - Fidelidade semântica global vs. gabarito humano: `qos_profile` (preservação da diretiva do chamador) **`100,0%` (`500/500`)**, `requires_tools` **`97,8%`**, `should_reject_or_clarify` **`94,2%`**, `mode` **`94,0%`**, `topology` **`92,6%`**, exatidão simultânea nos 5 campos **`91,2%` (`456/500`)** (destaque: `dag_with_tools = 100,0%` em 100/100 chamadas; `ambiguous_or_reject = 96,0%`; `fork_join_parallel = 90,0%`; `direct_simple = 88,0%`; `sequential_chain = 87,0%`; `policy_constrained = 86,0%`).

---

## 4. Figuras do Studio Capturadas em Alta Resolução (1920×1080, `Xvfb`, Malha Real `.61`–`.63`)

Todas as 3 figuras foram capturadas automaticamente sobre 3 instâncias reais de `studio-noded` (`studio-vm61/62/63`, protocolo v1.0 `OK`), 3 agentes DDS reais (`agent-vm61/62/63-01`) e 1 monitor `orchestrator` no domínio `197`, e inspecionadas visualmente:

- **Figura 23 (Topologia DDS — tela 3.11):** [`figures/fig23_studio_topologia_dds.png`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/figures/fig23_studio_topologia_dds.png) — 3 nós Studio, 3 agentes DDS, 36 eventos drenados, malha RTPS convergida e 5 tarefas `DONE` distribuídas entre `.61`/`.62`/`.63`.
- **Figura 24 (Máquinas — tela 3.10):** [`figures/fig24_studio_maquinas.png`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/figures/fig24_studio_maquinas.png) — 3/3 nós descobertos via `Studio.NodePresence`, sondas HTTP `protocolo 1.0 (OK)`, barras de lease 10 s, 0 falhas de auth e topologia SPDP/SEDP.
- **Figura 25 (Workflow A→B→C — tela 3.12):** [`figures/fig25_studio_workflow.png`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/figures/fig25_studio_workflow.png) — execução real concluída em `934 ms` (`A: 306 ms + B: 308 ms + C: 308 ms`), 3 cartões de estágio e tabela de auditoria `3 / 3 DELIVERED`.

---

## 5. Status Final da Campanha Experimental da Dissertação

- **15/15 experimentos concluídos (Blocos 0–5, locais/multi-host + 4 blocos completos em nuvem via OpenRouter + Figuras 23–25 do Studio em 1920×1080).**
- **Gasto total real na conta OpenRouter:** **US\$ 0,2466 (~R\$ 1,36)** — **1,23%** do orçamento máximo de US\$ 20,00 (com saldo restante > US\$ 19,75).
- **Nenhuma pendência experimental restante.** Apenas revisão final e merge do PR #18 (`feat/cloud-experiments-917` → `main`).
