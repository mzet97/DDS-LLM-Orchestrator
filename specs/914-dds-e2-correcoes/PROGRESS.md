# Acompanhamento da fase 914

Última etapa comprovada e próximo comando, atualizados a cada etapa longa. Se o contexto for renovado, continuar
deste arquivo. Os ajudantes estão descritos em `scripts/README.md`; os originais ficam na máquina do autor, em um
diretório de trabalho fora do repositório (cópias versionadas em `scripts/`). Toda execução nas VMs passa pelo
coordenador:

```
VM_HOSTS=… VM_USER=… VM_PW=… python lan_coord.py status
VM_HOSTS=… VM_USER=… VM_PW=… python lan_coord.py run --vm 62 --label <rótulo> --timeout 1800 --dds --wait -- <script> <args>
```

## Estado (2026-12-22, UTC — CONCLUÍDA)

- **Fase 914 CONCLUÍDA (T-914-01..23 todas `[x]`)** na branch `fix/review-2026-12-18` (enviada para `origin`).
- Repos: workspace abriu a campanha em `993c269` e a lib em `edf3751` (ambos iguais ao `origin`). Código entregue
  validado nos testes finais e na matriz em release em **`9dde636`** (+ commit de fechamento T-914-23 com evidências e
  relatórios finais).
- VMs `.61`–`.64` ligadas; campanha em `~/dds-e2-2026-12-21/`. `ws` = `993c269` (referência); `ws-dev` sincronizado com
  o HEAD final (limpo, sem `wip.patch`) nas quatro. Binários `--release` (`NEEDED_ddsc=0`) em `.62` (`target/rel/release`
  e `target/rel-ctrl/release`) e `.63` (`bin/t12-studio-rel/`).
- `studio-noded`: parado e **desabilitado** na `.61`, `.62` (unidade de sistema e de usuário) e `.64` (unidade de
  usuário), por decisão do autor. Reabilitar: `sudo systemctl enable --now studio-noded.service` e
  `XDG_RUNTIME_DIR=/run/user/1000 systemctl --user enable --now studio-noded.service`. **Nunca executar
  `~/dds-llm-rust/studio-noded`** (binário de produção de outubro; até `--help` inicia o serviço e trava a sessão): a
  instância de teste da T05 usa o binário da branch, compilado por `bins.sh`.
- Coordenador da fila: a segunda execução `--dds` fica no lock até a primeira acabar; depois de 60 s é recusada. Ele
  também recusa enquanto houver qualquer processo da campanha vivo em qualquer VM, inclusive `rustc` de build.
- Domínios: 231 para os experimentos; 232 para a expiração de `PENDING`, 228 para o ciclo de reaper, 210 para os testes
  de `cache_admission_dds`, 211 para o de fluxo de saídas, 117 para o observador do terminal (`output_ghost_final`),
  84/86 para `writer_pool`, 209/208/207 para os testes novos do WaitSet — um por teste (os testes de um mesmo binário
  rodam em paralelo e se veem no mesmo domínio). O maior domínio válido é o 232; o 233 não cria participante.
- Armadilhas que custaram tempo nesta etapa: `bins.sh` **não aplica** o `wip.patch` (só `check914.sh`/`test914.sh` o
  fazem) — um E2 na `.62` sobre `ws-dev` sujo do build anterior roda a árvore como ela está; conferir
  `difflinhas=…` no `summary.txt` antes de usar. Os ajudantes em Python não recebem `/z/…` do Git Bash com
  `MSYS_NO_PATHCONV=1` (viram `C:\z\…`): passar `Z:/…`. `dev914.py bundle <base>`: a base é o commit em que o
  `ws-dev` das VMs está, não o último commit local. `/proc/<pid>/status` só traz as trocas de contexto da thread
  principal: somar `/proc/<pid>/task/*/status`.

## Última etapa comprovada

- **T01 fechada — hipótese confirmada** (`REPORT.md` §1).
- **T02 fechada** (§2): T-914-06 e T-914-07 (barreira de 2 048 sob pressão, orçamento de bytes atômico), T-914-08
  (caches de LLM por família de chave e teto), T-914-08b (teto de chaves do cache de `TaskOutput`: 1 446 recusas →
  0) e T-914-08c (uma busca a menos em `upsert_task`: 246 ns contra 274 ns do controle).
- **T04 fechada** (§3): T-914-09 (tíquete com CAS entre cancelar e iniciar; resposta tipada; segundo prazo de 2 s) e
  T-914-10 (dreno com prazo próprio de 10 s; estourado, vira causa de FAILED). Vermelho `red_t04_1` (2 falharam);
  verde: `output_terminal` 11, `writer_pool` 19, `agent` 88; sobre `8822048`: `agent` 109 e `dds-dataspace` 114 em
  série, observador DDS com 1 ms (FAILED, nenhum final na malha) e com prazos normais (DONE, um final); E2
  `t04_e2` sem erro nem timeout (2 995, 4 090 e 2 567 tarefas).
- **T03 fechada** (§4): T-914-11 (`PENDING` sem dono com prazo vencido vira `FAILED(DEADLINE_EXCEEDED)`, publicado sem
  ownership e conferido no mesh) e T-914-12 (desfecho `Taken` do republisher; dono vivo não recebe terminal; o agente
  não reescreve terminal cuja chave saiu do cache). Vermelhos `red_t03_1`, `red_t03_2`, `red_t03_3` e o controle
  `red_t03_4`; verde: `state_machine` 21, `reaper` 6 em série (tomada: 124 s sem terminal; ciclo com 5 000 tasks em
  418 ms), `agent` 89 e em série 110/0/1, sobre `d637346` limpo. E2 alternado (3 rodadas, mesmo `dds-bench`): 128 w
  shared 4 034 → 5 933 (+47%), 128 w per-worker 2 577 → 5 697 (+121%), 64 w sem diferença.
- **T05 fechada** (§5): sem nenhuma stream o WaitSet fica sem entidades e `dds_waitset_wait` não espera; o driver
  girava parado. Correção em `19bad5a` (auto-anexação `SELF_COOKIE = 0`) + `3168b41` (início sob demanda do driver no
  primeiro `register()`, após o gate `c05_dataspace` detectar travamento de shutdown em `monitor.rs` com
  `std::mem::forget(ds_b)`). Sobre `3168b41` limpo: fmt+clippy 0/0 (`c05_2_chk`, `chkb`, `chkn`), `dds-dataspace`
  118/0/2, `agent` 110/0/1, `client` 14/0/0, `studio-node` 55/0/0, `orchestrator::qos_monitor` 2/0/0; sonda sem stream
  11,0% → 0,0% (0 wakeups, 1 troca/s, 1ª entrega 175 µs, shutdown 150 µs); `studio-node` com DDS e zero streams 11,7% →
  0,00–0,02% nas 3 janelas de 60 s (1 troca/s, shutdown 4 ms); E2 `t05_e2` 3 008, 5 939 e 5 711 sem erro nem timeout.
  Evidência em `evidence/t05/`.
- **T06 fechada** (§6): `191aa95` — eliminada a dupla contagem de `status_samples` em `shared`, separados
  `read`/`routed`/`consumed`/`no_subscriber`/`box_full`/`box_closed` + `client_pumps`, desfechos mutuamente exclusivos,
  `instrument_version = 2` retrocompatível, `--e2-observe status|stream`, E4 aplicando `--arm` no writer (preservando
  `strength=10`) + `--e4-arrival serialized|open`, E5 com `finished_at_ns` terminal e `StreamTimingTracker` por
  tentativa. Vermelho `red_t06_1` (3/3 falhas) → verde `c06_chk3`/`c06_chk3_nodds` (0/0), `grn_t06_unit` (29/0),
  `c06_benchmarks_dds` (40/0), `c06_client_dds` (14/0) e `t06_ab` release na `.62` (`evidence/t06/`).
- **T07 fechada** (§7): `b90e0dd` — 6 fases monotônicas separadas (`ClaimPhaseTimings`, `AGENT_CLAIM_PHASES_LOG=1`),
  contagem bruta de inícios (`exec_starts_total`) antes de deduplicação, jitter controlado (`AGENT_CLAIM_JITTER_MS`).
  Em `t07_ab` (`.62`, release, 33 execuções, 5 triplas alternadas `50/25/10 ms`): `non_delay` = 0,105–0,121 ms (99,8%
  dos 51 ms é `confirm_delay`); com 3 agentes + jitter 15 ms, `10 ms` causou **321 duplicatas brutas** (e 1 em
  `kill -9`). **Decisão: manter `50 ms` como default.** Evidência em `evidence/t07/`.
- **T08 fechada** (§8): `1c2c943` — `crates/llm-gateway/tests/qos_burst_dds.rs` (DDS real + `OpenRouterCloudProvider`
  apontado para HTTP loopback `127.0.0.1:0`, zero chamadas pagas). `LlmGatewayDds` real perdeu 22/32, 43/64 e 71/128
  sob `profiles::llm()` (`KeepLast(10)`). Varredura recriando entidades comprova **`KeepLast(128) +
  ResourceLimits(128,1,128) + Volatile`** (`128/128` rápido e atrasado 200 ms, `0/16` replay tardio vs `16/16` em
  `TransientLocal+DS128`). Proposta documentada em §8; `qos.rs` inalterado até lockstep. Evidência em `evidence/t08/`.
- **T09 fechada** (§9): `t09_lib` (`.63`) + `t09_san` (`.64`) sobre `cyclonedds-rust` `edf3751` (`3.1.3`/`1.2.3`).
  Canônico `t809` 3/0; experimental descartável (`[patch.crates-io]` nos 5 crates comprovado por `cargo tree`,
  `cargo metadata` e build log; `t809` 2/1 esperado): `mesh_last` 3/0 (incl. falha de conversão + devolução do loan),
  `dataspace --lib` 42/0/1, `writer_pool` 19/0, `shared_waitset` 10/0; CI lib 5/5 + MSRV 1.85 + `security` (`lib_test`
  679/0/4); Miri 10/0 e ASan estático `loan_last` 3/0 na `.64`; achado de doctest em código gerado pelo `bindgen` em
  `cyclonedds-rust-sys`. Patch salvo em `evidence/t09/p1_7_loan_last.patch`; lib não publicada.
- **T10 fechada** (§10): `72e04e3` — `#[cold] #[inline(never)]` no caminho de pressão/chave nova de `upsert_task`,
  busca única `get_mut` sem clone em `upsert_agent`/`upsert_system_metric`/`upsert_server_status` e benchmark separado
  `topic_caches_2048_distinct_tasks_and_outputs` (`4,595 ms` vs `1,090 ms` para 2 048 blocos de 1 ID). Criterion contra
  `993c269`: `push_output` −9,7% a −16,6%, `upsert_and_read_task` −6,9%, `write_loan` −4,9%; DHAT neutro. Evidência em
  `evidence/t10/`.
- **T-914-21 fechada** (`REPORT.md` §11, sobre `9dde636` limpo): `.61` 7/7 `rc=0` (`WS_CLIPPY_FAIL=0`,
  `WS_CLIPPY_ENV_BLOCKED=0`, `WS_TEST_FAIL=0`, `WS_TEST_ENV_BLOCKED=0`, **1 754/0/2**); `.63` 7 suítes novas **28/0/0**
  + 5 checks `--features security`; `.64` `ws_tsan.sh` **23/23** (`706/0`, `0` relatórios), ASan estático **33/0** (0
  novas supressões), Miri **31/0** (`budget_tests` bloqueado em upstream `parking_lot_core 0.9.12` `SYS_futex`).
- **T-914-22 fechada** (`REPORT.md` §12, `--release`, `NEEDED_ddsc=0`): A/B 5 pares (`16w` empate `51,6/s`, `64w`
  `50,6 → 199,6/s` e `0` timeouts, `128w` `57,9 → 390,7/s` e `0` timeouts com p99 `314–1 248 ms`); sustentado 95 s
  (`23 614`/`47 074` IDs, `0` erros, RSS FAIL `+195%`/`+190%` por WHC `TransientLocal` do CycloneDDS com `TopicCaches`
  fixo em 2 048); sobrecarga/falha 5/5 (incl. 192 reexecuções zumbi em `ov_kill9_restart` pelo mesmo WHC do cliente);
  Studio + sonda em release (`.63`, 30 s + 3×60 s): **`0,000%` CPU** em todas as condições.
- **T-914-23 fechada:** `REPORT.md` §§0–12, `tasks.md`, `PROGRESS.md`, `notes.md` §I.0d, ponteiros `AGENTS.md`/`CLAUDE.md`,
  `sweep914.py` = 0 achados e push final.

## Próximas decisões do autor (fora do escopo da fase 914)

1. **Ciclo de vida de instâncias `TransientLocal` (`Tasks`/`TaskOutput`):** implementar `dispose`/`unregister_instance`
   após confirmação terminal (ou revisão de `Durability`/`ResourceLimits` em lockstep) antes de campanhas longas
   (> 20k tarefas/processo) ou failover com cliente contínuo (`REPORT.md` §12.2–§12.3).
2. **QoS do `llm-gateway` (T08):** aplicar `KeepLast(128) + ResourceLimits(128,1,128) + Volatile` em lockstep antes de
   campanhas cloud com rajadas > 10.
3. **Publicação de `cyclonedds-rust` `edf3751` (T09):** decidir `3.1.3` vs `3.2.0` (`is_transient`), publicar os 5
   crates em ordem e aplicar `evidence/t09/p1_7_loan_last.patch`.
4. **Produção `studio-noded`:** substituir o binário de outubro nas VMs `.61`/`.62`/`.64` pelo binário `--release` da
   branch (`0,000%` CPU vs `63%`) e manter apenas uma unidade systemd ativa.
