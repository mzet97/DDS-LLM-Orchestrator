# Relatório da fase 914 — correções e testes do DDS-LLM em Rust nas VMs

**Estado:** concluído (2026-12-22). Todas as seções fechadas: §1 (T01), §2 (T02: T-914-06, T-914-07, T-914-08, T-914-08b e
T-914-08c), §3 (T04: T-914-09 e T-914-10), §4 (T03: T-914-11 e T-914-12), §5 (T05: T-914-13 e T-914-14), §6 (T06:
T-914-15 e T-914-16), §7 (T07: T-914-17), §8 (T08: T-914-18), §9 (T09: T-914-19), §10 (T10: T-914-20), §11 (testes finais
T-914-21) e §12 (matriz de medição em release T-914-22 e conclusão). Cada seção
só entra com evidência rodada; previsão e resultado histórico são identificados como tal. Caminhos de evidência são relativos a esta
pasta (`evidence/`); os logs e JSONL brutos ficam nas VMs, em `~/dds-e2-2026-12-21/runs/<rótulo>/`, identificados por
soma SHA-256 no `SHA256SUMS.txt` de cada execução. Nas cópias versionadas, `<HOME>` substitui o diretório pessoal do
usuário da VM e `<LAN>` os endereços da rede local.

## 0. Resumo

- **T01 — hipótese do cache de 2.048 IDs: CONFIRMADA** (pré-registro §1.3, quatro critérios atendidos). Cheio, o cache
  só liberava terminais com mais de 30 s; com terminais recentes — o caso de toda corrida curta — cada processo recusava
  a chave nova. Os timeouts do E2 são exatamente as recusas: em número igual nos dois lados, no mesmo instante (≤ 3,3 ms
  de diferença), e somem quando os dois processos deixam de recusar.
- **T02 — a barreira foi removida e o caminho medido não regrediu.** Sob pressão o cache de tasks tira primeiro a terminal
  mais antiga e só recusa com teto cheio de ativas, com motivo tipado e contador por tópico (§2.1). No E2 de debug, nas
  mesmas células do controle, os timeouts vão a zero: 64 workers fazem 2 883/2 883 e 128 workers 4 309/4 309 (§2.4). O
  orçamento de bytes passou a reservar de forma atômica e o `push_output` ficou 15% mais rápido (§2.5).
- **T-914-08 — caches de LLM do agente cloud** (§2.8): a limpeza passa a tirar a família inteira de chaves de uma
  tentativa (`id` e tudo que começa com `id#`) e o mapa de telemetria ganhou teto (4 096 entradas). Antes crescia sem
  limite pela vida do processo.
- **T-914-08b — o cache de `TaskOutput` tinha a mesma barreira** (§2.9). Com 2 048 chaves, recusava todo bloco de
  tarefa nova: no cliente, a 128 workers, 1 446 recusas — 1 387 blocos de tarefas que já tinham saído do cache de tasks e
  59 de tarefas ativas. Agora sai primeiro o resíduo de tarefa que já saiu, depois a terminal mais antiga; bloco de
  tarefa ativa nunca sai. Depois: 0 recusas nas três células, nenhuma chave de tarefa ativa saiu.
- **T-914-08c — uma busca a menos por amostra no caminho quente** (§2.10). A correção de 08b não tocou
  `upsert_task`, mas o microbenchmark ficou 4–5% mais lento: o `contains_key` do DashMap deixou de ser embutido
  (+85 instruções por amostra, por `perf stat`). O caminho passou a fazer um `get_mut` primeiro: 246 ns contra 274 ns
  no controle e 285–289 ns em `896610e`.
- **T04 — o terminal de uma task é o que o write fez** (§3). O prazo do ack do final estourado deixava de decidir sozinho:
  com o worker ainda não iniciado, o write é cancelado e nada sai; com o worker já dentro do `dds_write`, o desfecho real
  decide (escrita confirmada → DONE, erro → FAILED com a causa real, sem resposta em 2 s → FAILED com causa explícita e
  contador). E sem dreno dos chunks não finais não há DONE: o estouro do prazo de 10 s vira causa de FAILED. No teste
  com DDS real e observador independente, o prazo de 1 ms dá FAILED sem nenhum chunk final na malha, e os prazos
  normais dão DONE com exatamente um.
- **T03 — PENDING vencido tem desfecho, e execução viva não recebe mais terminal** (§4). `PENDING` sem dono com
  prazo vencido vira `FAILED(DEADLINE_EXCEEDED)` visível ao cliente (antes ficava PENDING para sempre); a reatribuição
  cuja tentativa nova já foi tomada sai do republisher sem publicar nada; e uma execução em andamento, de dono com
  heartbeat em dia, não recebe mais `FAILED(REASSIGN_NOT_VISIBLE)` por cima — sem a proteção, o terminal saía aos 122 s
  (`red_t03_4`). O agente também parou de reescrever o terminal cuja chave já saiu do cache local. No E2 de debug,
  alternando três vezes o mesmo `dds-bench`, as células de 128 workers sobem da mediana 4 034 para 5 933 tarefas em
  shared (+47%) e de 2 577 para 5 697 em per-worker (+121%); a 64 workers não há diferença.
- **T05 — `SharedWaitSet` para de girar sem streams e inicia o driver sob demanda** (§5). Sem nenhuma stream
  registrada, `dds_waitset_wait` devolvia na hora (`nentities == 0`) e o driver girava a ~440 wakeups/s (11,0% de um
  núcleo na sonda; 11,7% no `studio-node` de teste com DDS e zero streams). A correção (`19bad5a` + `3168b41`) combina
  auto-anexação (`SELF_COOKIE = 0`) com início sob demanda do driver no primeiro `register()` — o gate `c05_dataspace`
  sobre `19bad5a` pegou um travamento de shutdown no teste `monitor::liveliness_changed_fires_on_join_and_drop`
  (`std::mem::forget(ds_b)` em `DataSpace` sem stream deixando uma thread de `spawn_blocking` em `i64::MAX`), eliminado
  pelo início sob demanda. Depois (`3168b41`): sonda sem stream em 0,0% (0 wakeups, 1 troca/s), `studio-node` com DDS e
  zero streams em 0,00–0,02% nas 3 janelas de 60 s (1 troca/s, shutdown 4 ms), `dds-dataspace` 118/0/2, `agent`
  110/0/1, `client` 14/0/0, `studio-node` 55/0/0, `qos_monitor` 2/0/0 e E2 `t05_e2` sem erro nem timeout (3 008, 5 939
  e 5 711 tarefas).
- **T06 — instrumento de medição corrigido sem alterar defaults** (§6). Eliminada a dupla contagem de `status_samples`
  no modo `shared` (vermelho `red_t06_1`: 8,13 amostras/task); contadores separados (`read`, `routed`, `consumed`,
  `no_subscriber`, `box_full`, `box_closed` + pumps internos do `DdsClientDds`); desfechos mutuamente exclusivos
  (`ok`, `error`, `timeout`, `stream_ended`, `dds_error`, `rejected`, `cancelled`, `not_run`); `instrument_version = 2`
  retrocompatível com JSONL legado (`0`); `--e2-observe status|stream` (default `status`); E4 aplicando `--arm` no
  writer de `Tasks` com `strength=10` preservada e registrando `qos_requested`/`qos_applied`/`qos_effective` +
  `--e4-arrival serialized|open`; E5 com `finished_at_ns` no evento terminal (vermelho: `0,008 ms` vs `133,443 ms`) e
  `StreamTimingTracker` isolando a tentativa vencedora. Em release na `.62` (`t06_ab`, 64 workers, 12 s, 3 008/3 008 ok):
  `shared` reduz CPU do `dds-bench` em 80,8% (`14,10 s` → `2,71 s`) e RAM em 51,5%, com `read = 19 834 = 12 026 + 7 808`
  exato; `--e2-observe stream` mede o custo de saída completa (`7,52 s`, ainda 46,7% abaixo de `per-worker`).
- **T07 — fases monotônicas do claim e decisão sobre `AGENT_CONFIRM_DELAY_MS`** (§7). A decomposição monotônica
  (`b90e0dd`) comprova que **99,8%** dos 51 ms históricos de `t_agent_queue_ns` vêm da espera deliberada de 50 ms: o
  overhead real local (`write_assigned` + `readback` + `exec_start`) tem mediana de **0,105–0,121 ms** (~110 µs). No
  A/B em release na `.62` (`t07_ab`, 33 execuções, 5 triplas alternadas de `50/25/10 ms`), com 3 agentes e atraso
  variável controlado de 15 ms (`AGENT_CLAIM_JITTER_MS=15`), **10 ms produziu 321 execuções duplicadas brutas** nas 5
  rodadas (e 1 duplicata em `kill -9`), provando o precipício de segurança quando `confirm_delay ≤ skew`. Tanto `25 ms`
  quanto `50 ms` tiveram 0 duplicatas sob 15 ms de jitter, mas `25 ms` fica sem margem sob picos de rede/GC em LAN
  multi-host. **Decisão: manter `50 ms` como default**, preservando `AGENT_CONFIRM_DELAY_MS` configurável.
- **T08 — QoS do `llm-gateway` sobre DDS real com provedor HTTP local** (§8). Em `c08_qos_burst` (`1c2c943`, `.63`,
  zero chamadas pagas), `LlmGatewayDds` + `OpenRouterCloudProvider` sob `profiles::llm()` (`KeepLast(10)` keyless)
  entregaram `10/10`, mas perderam silenciosamente `22/32`, `43/64` e `71/128` requisições em rajada. A varredura com
  recriação de entidades mostra que `KeepLast(128) + ResourceLimits(128,1,128) + Volatile` é a menor configuração que
  sustenta rajadas até 128 em leitor rápido e atrasado (200 ms) com `0` perdas e `0` replay em ingresso tardio
  (enquanto `TransientLocal + DurabilityService(128)` reexecuta `16/16` pedidos antigos ao reiniciar o gateway).
  Proposta documentada em §8; `qos.rs` preservado até decisão de lockstep de deploy.
- **T09 — validação da `cyclonedds-rust` `3.1.3` (`edf3751`) e integração em dois ensaios** (§9). No checkout canônico
  (`=3.1.2`/`=1.2.2`), `t809_reproducibility` segue 3/3. Em cópia descartável com `[patch.crates-io]` para todos os 5
  crates (origem local comprovada por `cargo tree`, `cargo metadata` e log de build) + `p1_7_loan_last.patch`, a
  incompatibilidade esperada de `t809` (2/1) foi registrada sem mascarar, e `mesh_last` (3/0, incluindo erro de
  conversão e devolução do loan), `dds-dataspace --lib` (42/0/1), `writer_pool` (19/0) e `shared_waitset` (10/0)
  passaram. Na biblioteca (`edf3751`): 5 gates do CI + `security` + `async` + MSRV 1.85 verdes (`lib_test` **679/0/4**),
  Miri (`error::tests` 10/0) e ASan estático (`loan_last` 3/0) verdes na `.64`; achado de doctest em comentário C do
  `bindgen` em `cyclonedds-rust-sys` (enquanto `cyclonedds` passou 20/0/1). Patch entregue; lib NÃO publicada.
- **T10 — otimizações orientadas por perfil contra `993c269`** (§10). Em `72e04e3` (VM `.62`, Criterion + DHAT, zero
  `unsafe`/hasher novo/lock global): `#[cold] #[inline(never)]` no caminho de chave nova/pressão de `upsert_task` e
  busca única `get_mut` sem clone em `upsert_agent`, `upsert_system_metric` e `upsert_server_status`. Frente a `993c269`:
  `push_output` caiu −9,7% (64), −16,6% (512) e −13,8% (2 048 blocos de 1 ID = `1,090 ms`); `upsert_and_read_task`
  caiu −6,9% (`243,6 ns` vs `262,2 ns`); `write_loan` caiu −4,9% (`4,94 µs`); DHAT estável (`727,7 kB` em 9 232 blocos).
  Separado explicitamente `2 048` tarefas distintas + saída (`4,595 ms`, 4,2× mais pesado que 2 048 blocos de 1 ID).
  Candidato de pular terminais não vistos no cliente foi **descartado por segurança** (arriscaria perder `DONE` quando
  estados intermediários não foram observados).
- **Testes finais no código entregue (`9dde636`, T-914-21)** (§11). Na `.61`, todos os 7 comandos do Prompt Master
  passaram (`rc=0`), com `WS_CLIPPY_FAIL=0`, `WS_CLIPPY_ENV_BLOCKED=0`, `WS_TEST_FAIL=0`, `WS_TEST_ENV_BLOCKED=0`
  (**1 754 aprovados, 0 falhas, 2 ignorados** em 326 blocos). Na `.63`, todas as 7 suítes novas da fase 914 (**28/0/0**)
  e os 5 caminhos `--features security` passaram (`rc=0`). Na `.64`, `tools/ws_tsan.sh` passou **23/23 crates** (**706
  aprovados, 0 corridas, 0 relatórios**), ASan estático (sem novas supressões) passou **33/0** nos 4 cenários DDS/FFI,
  e Miri passou `instrument_t06` (6/0), `state_machine` (21/0) e `claim` (4/0), encontrando bloqueio exclusivamente em
  dependência upstream (`parking_lot_core 0.9.12` `SYS_futex` variádico sob Miri nightly) em `budget_tests`.
- **Matriz em `--release` (T-914-22)** (§12). No A/B principal na `.62` (5 pares alternados `993c269` vs `9dde636`,
  mesmo instrumento `dds-bench` v2, 12 s, `shared`): `w=16` empate técnico (`51,6/s`, `p50=308,0 ms`); `w=64` sobe de
  `50,6/s` (64 timeouts) para **`199,6/s`** (0 timeouts, `p99=313,2 ms`, CPU/ok `−31%`); `w=128` sobe de `57,9/s` (128
  timeouts) para **`390,7/s`** (0 timeouts, mas com dispersão de cauda `p99` entre `314` e `1 248 ms` em 8 vCPUs). No
  sustentado de 95 s (`23 614` IDs a 64w; `47 074` IDs a 128w), houve progresso contínuo e `0` erros/timeouts, **mas o
  crescimento de RSS entre 30 s e 90 s reprovou a meta do pré-registro (`+195%` / `+492 MB` a 64w; `+190%` / `+777 MB`
  a 128w)** — com `TopicCaches` provado fixo em `tasks_len=2 048`, a causa raiz é o WHC `TransientLocal` do CycloneDDS
  retendo todas as instâncias chaveadas `Tasks`/`TaskOutput` sem `dispose`/`unregister_instance` (~40 kB/task no agente,
  ~16 kB/task no bench). O mesmo WHC `TransientLocal` no cliente provocou **192 reexecuções zumbi** de tarefas já
  concluídas quando um novo agente entrou após `kill -9` do anterior (`ov_kill9_restart`). Em repouso/retomada (`--release`,
  `.63`, 30 s estabilização + 3×60 s), `studio-noded` e a sonda `SharedWaitSet` atingiram **`0,000%` de CPU** sem DDS,
  com DDS e 0 streams (`1,4–1,5` ctxt/s, shutdown `4 ms`), e com 1 stream ocioso (`0` wakeups, 1ª entrega `96–146 µs`).

## 1. T01 — a barreira de 2.048 tarefas

### 1.1 Condições (todas as execuções)

VM `.62` (8 núcleos, Xeon E5-2680 v4, 15 991 MB), debug com `CARGO_PROFILE_DEV_DEBUG=0`, rustc 1.95.0 dentro do clone
(pino do `rust-toolchain.toml`), `CYCLONEDDS_STATIC=1`, `CARGO_INCREMENTAL=0`, `objdump` sem `libddsc` dinâmica
(`NEEDED_ddsc=0` nos binários). Domínio 231, seed 7, `dds-bench --scenario E2 --timeout-ms 30000`, um agente
`--engine mock --slots <workers>`, sem override de `AGENT_FINAL_WRITE_ACK_TIMEOUT_MS`, `AGENT_CONFIRM_DELAY_MS` nem
`WRITER_POOL_SKIP_CLOSED_ACK`. Os 128 workers rodaram com o prazo normal de ack. Uma execução por vez na LAN
(coordenador único). Intervalos de tempo vêm todos do relógio da mesma VM.

Execuções e rótulos (manifest com SHA do código, hash do diff, SHA-256 e link dos binários em cada pasta):

| Rótulo | Código | Capacidade | Pares | Evidência |
|---|---|---|---|---|
| `t01_ctrl3` | `993c269` (referência, igual ao `origin`) | 2 048 nos dois processos | 7 | `evidence/t01/t01_ctrl3` |
| `t01_instr` | `9a0ffc9` (só instrumentação opt-in) | 2 048 | 7 | `evidence/t01/t01_instr` |
| `t01_i1_agente` | `9a0ffc9` + worktree descartável `ws-cap4096` (diff de 2 linhas) | 4 096 só no agente | 1 | `evidence/t01/t01_i1_agente` |
| `t01_i2_cliente` | idem | 4 096 só no cliente | 1 | `evidence/t01/t01_i2_cliente` |
| `t01_i3_ambos` | idem | 4 096 nos dois | 3 | `evidence/t01/t01_i3_ambos` |

Validade (pré-registro §3.1): todos os pares terminaram com bench rc=0 e agente rc=0, com descoberta (amostras de status
> 0), manifest presente e link estático. Nenhum par foi excluído. Duas tentativas anteriores do controle (`t01_ctrl`,
`t01_ctrl2`) abortaram antes de abrir qualquer participante DDS, por erro de argumento do script; não são execuções.

**Referência histórica.** Os números de `f3893fb` (752/0; 2 112/64; 2 176/128) se repetiram no controle de `993c269`.
A corrida histórica `p1_13_w64_perworker_r1` (2 112 submetidas, 2 075 ok, 37 timeouts), contaminada por um segundo
agente, continua excluída da referência limpa; o arquivo está preservado em
`specs/913-code-review-2026-12-18/evidence/vm-2026-12-20/vm62/exp/` e a causa está na seção 10 de
`CODE_REVIEW_RUST_2026-12-18.md`.

### 1.2 Controle sem alterações (`t01_ctrl3`)

| Workers × duração | Leitor | Submetidas | OK | Erros | Timeouts | Tempo | 1ª recusa (agente / bench) |
|---|---|---:|---:|---:|---:|---:|---|
| 16 × 12 s | shared | 752 | 752 | 0 | 0 | 14,6 s | — |
| 64 × 12 s | shared | 2 112 | 2 048 | 0 | 64 | 40,0 s | +9,88 s / +9,87 s |
| 128 × 12 s | shared | 2 176 | 2 048 | 0 | 128 | 35,0 s | +4,95 s / +4,95 s |
| 64 × 12 s | per-worker | 2 112 | 2 048 | 0 | 64 | 40,2 s | +9,89 s / +9,88 s |
| 128 × 12 s | per-worker | 2 176 | 2 048 | 0 | 128 | 36,1 s | +5,06 s / +5,05 s |
| 64 × 6 s | shared | 1 536 | 1 536 | 0 | 0 | 7,5 s | — |
| 128 × 6 s | shared | 2 176 | 2 048 | 0 | 128 | 35,0 s | +4,97 s / +4,97 s |

O agente encerrou com `finished=2048` em toda corrida com timeouts. Nas cinco corridas com recusa: nenhum ID com falha
tinha sido enviado antes da primeira recusa, nenhum ID ok foi enviado depois dela, e nenhum ID com falha aparece em
"task concluída" no log do agente (`evidence/t01/t01_ctrl3/ANALISE.txt`).

### 1.3 Instrumentação (`t01_instr`, commit `9a0ffc9`)

A instrumentação é opt-in (`DDS_CACHE_STATS_EVERY_MS`, `AGENT_STATS_EVERY_MS`, `BENCH_STATS_EVERY_MS`; sem a variável
não nasce task alguma) e reproduz o controle contagem por contagem — o custo da medição não alterou o resultado:

| Par | Controle: submetidas / OK / timeouts / tempo | Instrumentado |
|---|---|---|
| 16 × 12 s shared | 752 / 752 / 0 / 14,6 s | 752 / 752 / 0 / 14,5 s |
| 64 × 12 s shared | 2 112 / 2 048 / 64 / 40,0 s | idem |
| 128 × 12 s shared | 2 176 / 2 048 / 128 / 35,0 s | idem |
| 64 × 12 s per-worker | 2 112 / 2 048 / 64 / 40,2 s | idem |
| 128 × 12 s per-worker | 2 176 / 2 048 / 128 / 36,1 s | 2 176 / 2 048 / 128 / 36,6 s |
| 64 × 6 s shared | 1 536 / 1 536 / 0 / 7,5 s | idem |
| 128 × 6 s shared | 2 176 / 2 048 / 128 / 35,0 s | idem |

Contadores finais por processo (`evidence/t01/t01_instr/ANALISE.txt`; série por segundo em `SERIE.txt`):

| Par | Agente: `tasks_len` / `tasks_rejected` / `tasks_evicted` | Bench: `tasks_len` / `tasks_rejected` | Δ entre as 1ªs recusas |
|---|---|---|---:|
| 64 × 12 s shared | 2 048 / **64** / 0 | 2 048 / 128 | 0,1 ms |
| 128 × 12 s shared | 2 048 / **128** / 0 | 2 048 / 256 | 0,2 ms |
| 64 × 12 s per-worker | 2 048 / **64** / 0 | 2 048 / 4 160 | 0,6 ms |
| 128 × 12 s per-worker | 2 048 / **128** / 0 | 2 048 / 16 512 | 1,7 ms |
| 128 × 6 s shared | 2 048 / **128** / 0 | 2 048 / 256 | 0,2 ms |

Em todas: `cache_rejections=0`, `output_bytes_rejected=0`, agente com `failed_total=0`, `panicked=0`,
`output_ghost_final=0`, `output_chunks_failed=0`, `output_ack_timeouts=0`, `pool_submitted = pool_completed`.
`tasks_len` cresce linearmente até 2 048 e para; as recusas começam nesse instante e param quando os workers do cliente
ficam bloqueados no prazo de 30 s. O cliente recusa mais amostras do que tarefas (2 por tarefa em `shared`, 65 em
`per-worker` com 64 workers): cada leitor do cliente entrega a mesma amostra ao mesmo cache — a origem exata de cada
amostra repetida é objeto da T06.

Memória e CPU nesses binários de debug (última amostra de `res.csv`): com 64 workers em `shared`, agente 116 MiB de RSS e
7,2 s de CPU, cliente 55 MiB e 4,7 s; em `per-worker` o cliente vai a 109 MiB e 24 s de CPU (128 workers: 173 MiB e
43 s). O agente com 2 048 chaves fica em 116–119 MiB; com 4 096, em 213 MiB.

### 1.4 Intervenções de capacidade (pré-registro §1.2)

| Variante (64 workers × 12 s, `shared`, salvo indicação) | Previsão registrada antes | Medido | Agente: `tasks_len` / recusas / `finished` | Cliente: `tasks_len` / recusas |
|---|---|---|---|---|
| 4 096 só no agente | bench 2 112 / 64 timeouts / ≈ 40 s; agente `finished` ≈ 2 112, 0 recusas | 2 112 / 2 048 / **64** / 40,0 s | 2 112 / 0 / **2 112** | 2 048 / 1 152 (+ 320 nos demais caches) |
| 4 096 só no cliente | bench 2 112 / 64 timeouts; agente `finished` = 2 048, 64 recusas | 2 112 / 2 048 / **64** / 40,0 s | 2 048 / **64** / 2 048 | 2 112 / 0 |
| 4 096 nos dois | ≈ 2 970 / **0 timeouts** / ≈ 14,6 s | **3 008 / 3 008 / 0 / 14,6 s** | 3 008 / 0 / 3 008 | 3 008 / 0 |
| 4 096 nos dois, 128 workers | 4 224 / 128 timeouts / ≈ 40 s; recusa em 9,9 s | 4 224 / 4 096 / 128 / 40,0 s; recusa em +9,90 s | 4 096 / 128 / 4 096 | 4 096 / 256 |
| 4 096 nos dois, 64 workers × 6 s | ≈ 1 730 / 0 / ≈ 8,6 s (inalterado) | 1 536 / 1 536 / 0 / 7,5 s | 1 536 / 0 / 1 536 | 1 536 / 0 |

Basta um dos dois processos recusar para o timeout aparecer. Com só o agente ampliado, as 64 tarefas que o cliente
recusou foram **executadas e concluídas pelo agente** (255 ms cada, terminal republicado 5 vezes na janela do lease) e o
cliente nunca as viu: trabalho feito cujo resultado se perdeu. Dobrar a capacidade só desloca a barreira (128 workers a
encontra em 9,9 s com 4 096 chaves) e dobra a memória do agente — por isso a correção da T02 é a evicção sob pressão, não
o limite.

### 1.5 Cadeia de eventos dos primeiros IDs com falha (anonimizados, sha256 truncado)

| Execução | ID | Envio | Admissão | Claim / execução | Blocos / terminal | Leitura pelo cliente |
|---|---|---:|---|---|---|---|
| `t01_instr`, 64 × 12 s shared | `8f0c5609d447` | +9,884 s | recusada nos dois processos (+9,88 s) | nenhuma linha no agente | nenhum | timeout em +39,885 s (30,001 s) |
| `t01_instr`, 128 × 12 s shared | `de587d2756b3` | +4,953 s | recusada nos dois (+4,95 s) | nenhuma linha no agente | nenhum | timeout em +34,954 s |
| `t01_i1_agente` (4 096 só no agente) | `713401133288` | +9,894 s | agente aceitou; cliente recusou | concluída em 255 ms | terminal publicado; cliente recusou a amostra | timeout em +39,895 s |
| `t01_i2_cliente` (4 096 só no cliente) | `dac777bc6a89` | +9,897 s | agente recusou; cliente aceitou | nenhuma linha no agente | nenhum | timeout em +39,898 s |

`retry_count` não consta no registro do cliente; nenhum ID teve reatribuição (não há orquestrador na corrida). IDs
distintos e amostras: 2 112 IDs para 26 624 amostras de status em `shared` (64 workers) e 1 179 571 em `per-worker`.

### 1.6 Classificação — **confirmada**

Pela regra do pré-registro §1.3:

- **(a) Alinhamento temporal:** primeira recusa em +9,88 s (64 workers; previsto 9,9 ± 1 s) e +4,95 s a +5,06 s
  (128; previsto 5,0 ± 1 s), nos dois processos, com ≤ 3,3 ms entre eles (exigido < 100 ms).
- **(b) Correspondência dos IDs:** 64 e 128 timeouts = 64 e 128 recusas do agente = um por worker; todos enviados depois
  da primeira recusa, nenhum antes; nenhum ok depois dela; nenhum concluído pelo agente.
- **(c) Intervenção:** os dois processos em 4 096 levam 64 workers a 0 timeouts (3 008 ok em 14,6 s); um só dos dois
  não muda o resultado do cliente, e o lado que continua em 2 048 mostra as 64 recusas; com 128 workers a barreira volta
  em 9,9 s, no novo limite.
- **(d) Contadores:** `tasks_rejected` do agente = timeouts em toda corrida saturada (64, 128, 128, 64, 128, 128 e 128
  com 4 096); `tasks_len` para no limite; `tasks_evicted=0`; sem outra perda (rc 0, `failed_total=0`, sem fantasma de
  final, sem erro de DDS, sem fim de stream).

Evidências contra ou limites:

- A contagem do cliente não é igual à do agente (128 para 64 tarefas em `shared`; 65 por tarefa em `per-worker`): o
  cliente recusa amostras repetidas da mesma tarefa, o que o contador do agente não faz. Isso não enfraquece a causa —
  as recusas do agente já bastam e são exatamente os timeouts — mas o instrumento do cliente precisa ser corrigido (T06).
- A previsão de 1 730 submetidas para 64 workers × 6 s errou (medido 1 536, no controle e na intervenção): usei 2,4 s de
  aquecimento, mas o driver limita o aquecimento a 20% da duração (1,2 s). Erro de previsão registrado; não altera a
  hipótese, que previa corretamente 0 timeouts abaixo do limite.
- As 5 execuções saturadas são de 1 rodada cada por célula (a campanha pedia diagnóstico, não A/B); a repetição em
  release, ≥ 5 pares, é a matriz de medição (T-914-22).

### 1.7 Observações acessórias (fora do escopo da T01, registradas para as tarefas donas)

- O RSS do agente sobe cerca de 1 MiB/s enquanto está ocioso depois da saturação (89 → 116 MiB entre +10 s e +29 s em
  `t01_instr`): a verificar no ensaio sustentado (T-914-22).
- O modo `per-worker` do cliente custa 5 a 11 vezes mais CPU que o `shared` (24 s e 43 s contra 4,7 s e 3,8 s) e é o
  default do driver: entra na T06.
- O cliente do bench não grava `retry_count` nem os tempos por fase quando o desfecho é timeout: entra na T06.

## 2. T02 — admissão e memória do `DataSpace`

### 2.1 Commits e o que cada um muda

| Commit | Tarefa | Mudança |
|---|---|---|
| `d58e4e5` | T-914-06 | Sob pressão (cache de tasks no teto e chega chave nova), saem primeiro as terminais com mais de 30 s, depois a terminal mais antiga (`completed_at_ns`, depois `retry_count`); tarefa ativa nunca sai. Só com ativas no cache a chave nova é recusada com motivo tipado (`RejectReason::CacheFullActive`), contada no total e por tópico (`rejections_by_kind`). Capacidade configurável por `DDS_MAX_TASKS_IN_CACHE` e `CacheLimits` (default 2 048); relógio injetável; a remoção revalida o estado sob o guard do shard (`remove_if`) e os evictores se serializam (`evict_lock`, 64 tentativas). `InMemoryDataSpace` espelha o comportamento. |
| `1b7497b`, `de48ca5` | T-914-06 | Teste DDS de fluxo contínuo: um domínio por teste (232 e 210) e modelo de referência da política aplicado à ordem em que as amostras foram entregues (§2.6). |
| `8373a12` | T-914-08 | `CloudEngine::take_telemetry(id)` tira a família inteira (`id` e tudo que começa com `id#`); o mapa de telemetria tem teto (4 096 entradas, `with_telemetry_capacity`), com saída da mais antiga. Detalhes no §2.8. |
| `c199b38` | T-914-08b | Só contadores: recusa de bloco pelo teto de chaves de outputs contada pelo estado da tarefa (terminal, ausente do cache de tasks, ativa) — o diagnóstico do §2.9. |
| `896610e` | T-914-08b | Com o cache de outputs no teto e chegando chave nova, sai primeiro o resíduo de tarefa que já saiu do cache de tasks, depois a chave da terminal mais antiga; bloco de tarefa ativa nunca sai; só então recusa tipada (`OutputRejectReason::KeysFullActive`). Remoção revalidada sob o guard do shard; `InMemoryDataSpace` espelhado. Detalhes no §2.9. |
| `e734e99` | T-914-08c | `upsert_task` faz um `get_mut` primeiro: chave já presente custa uma busca (um hash, um lock de escrita), não duas. Sem mudança de comportamento. Detalhes no §2.10. |
| `56bf9a4` | T-914-07 | `OutputBudget::reserve` e `replace` fazem decisão e soma numa operação só (guard da chave + `compare_exchange` no total). O dedup por `seq_num` e a contabilidade são um passo único, `cache::push_chunk`, usado pelo cache real e pelo mock. Saem da API pública `admits`, `admits_replacing`, `add` e `sub` (nenhum chamador fora da crate no workspace). |

### 2.2 Teste falhando antes, passando depois

| Defeito | Vermelho | Verde |
|---|---|---|
| Cache de tasks cheio de terminais recentes recusa toda chave nova | `red_adm1`: código em `9a0ffc9` + os testes novos — 1 passou, 2 falharam (`sob_pressao_sai_a_terminal_mais_antiga_mesmo_recente`, `fluxo_continuo_de_5000_ids_nao_recusa_nada_e_fica_no_teto`) | `tests/cache_admission`: 5 passaram; DDS: 2 passaram (`c06c_dds_all`) |
| Corrida na evicção, achada pelo teste de estresse durante a correção: dois evictores escolhem a mesma terminal, um perde a remoção e esgota as tentativas, e a tentativa ativa é recusada com terminais no cache | `grn_adm_liball`: 29 passaram, `task_ativa_aceita_nunca_desaparece_sob_pressao_concorrente` falhou | fila de evictores + reconferência do teto ao adquirir o lock: lib 31 passaram com DDS (`c06c_dds_all`) e 36 com o T-914-07 (`c07_dds_all`) |
| Checagem e soma do orçamento de bytes em duas chamadas | `red_bud2`: 16 reservas aceitas para um teto de 10 (`reservas_concorrentes_nao_passam_do_teto`) | lib 36 passaram (`grn_bud_lib`); o teste de corrida 5/5 (`grn_bud_race1`…`5`) |

Caminho da evidência: `evidence/t02/t06_runs` e `evidence/t02/t07_runs` (manifest, log e soma SHA-256 de cada execução;
`INDEX.txt` resume). No `red_adm1` o manifest registra árvore limpa porque os arquivos de teste ainda não eram rastreados
pelo git; o log mostra os três testes executando.

### 2.3 Validação final sobre os commits

Crate `dds-dataspace` inteira na `.63`, rustc 1.95.0, árvore limpa. A rodada com DDS passou pela fila do coordenador, no
paralelismo padrão do `cargo test`; nas duas últimas linhas, em série, no modo do gate do repositório (`--test-threads=1`).

| Commit | fmt + clippy com `dds` | fmt + clippy sem `dds` | Sem DDS | Com DDS |
|---|---|---|---|---|
| `de48ca5` (T-914-06) | 0 / 0 | 0 / 0 | 21 binários: 61 passaram, 0 falhas, 1 ignorado | 21 binários: 96 passaram, 0 falhas, 2 ignorados |
| `56bf9a4` (T-914-07) | 0 / 0 | 0 / 0 | 21 binários: 66 passaram, 0 falhas, 1 ignorado | 21 binários: 101 passaram, 0 falhas, 2 ignorados |
| `896610e` (T-914-08b) | 0 / 0 | 0 / 0 | 22 binários: 72 passaram, 0 falhas, 1 ignorado | 22 binários: 108 passaram, 0 falhas, 2 ignorados |
| `e734e99` (T-914-08c) | 0 / 0 | 0 / 0 | 22 binários: 72 passaram, 0 falhas, 1 ignorado | 22 binários: 108 passaram, 0 falhas, 2 ignorados |

O clippy cobre `dds-dataspace`, `agent` e `benchmarks` com `--all-targets`. As demais crates que dependem de
`dds-dataspace` só são recompiladas no gate geral (T-914-20); nenhuma chamava a API removida (busca no workspace).

### 2.4 E2: antes e depois (debug, uma rodada por célula)

Mesmas condições do §1.1 (VM `.62`, domínio 231, seed 7, `--timeout-ms 30000`, um agente `--engine mock` com `--slots`
igual ao número de workers, sem instrumentação). Antes = controle `t01_ctrl3` (`993c269`); depois = `t02_e2`
(`de48ca5`). Os 7 pares terminaram com bench rc=0 e agente rc=0; em todos, registros = ok = tarefas concluídas pelo
agente (`evidence/t02/t02_e2/ANALISE.txt`).

| Workers × duração | Leitor | Antes: submetidas / ok / timeouts (janela) | Depois: submetidas / ok / timeouts (janela) |
|---|---|---|---|
| 16 × 12 s | shared | 752 / 752 / 0 (14,6 s) | 752 / 752 / 0 (14,6 s) |
| 64 × 12 s | shared | 2 112 / 2 048 / 64 (40,0 s) | 2 883 / 2 883 / 0 (14,7 s) |
| 128 × 12 s | shared | 2 176 / 2 048 / 128 (35,0 s) | 4 309 / 4 309 / 0 (16,1 s) |
| 64 × 12 s | per-worker | 2 112 / 2 048 / 64 (40,2 s) | 2 228 / 2 228 / 0 (15,5 s) |
| 128 × 12 s | per-worker | 2 176 / 2 048 / 128 (36,1 s) | 2 581 / 2 581 / 0 (22,1 s) |
| 64 × 6 s | shared | 1 536 / 1 536 / 0 (7,5 s) | 1 536 / 1 536 / 0 (7,5 s) |
| 128 × 6 s | shared | 2 176 / 2 048 / 128 (35,0 s) | 2 994 / 2 994 / 0 (7,5 s) |

Leitura: nas células abaixo do teto (16 × 12 s e 64 × 6 s) nada muda. Nas saturadas a contagem para de parar em 2 048 e
a janela deixa de incluir os 20–25 s de espera pelo prazo dos timeouts; 128 workers passam a submeter 4 309 em 16,1 s.

CPU e memória (`/proc`, amostrado a cada 0,5 s; tabela completa em `evidence/t02/TABELA_E2.txt`):

| Célula | Antes: CPU agente / cliente | Depois: CPU agente / cliente | Antes: RSS máx. agente / cliente | Depois: RSS máx. agente / cliente |
|---|---|---|---|---|
| 16 × 12 s shared | 2,49 s / 1,83 s | 2,79 s / 2,09 s | 49,3 / 27,0 MiB | 49,3 / 27,4 MiB |
| 64 × 12 s shared | 7,44 s / 4,82 s | 7,68 s / 5,42 s | 116,6 / 55,5 MiB | 126,1 / 61,8 MiB |
| 128 × 12 s shared | 6,17 s / 3,87 s | 16,82 s / 15,90 s | 118,3 / 56,4 MiB | 202,0 / 96,4 MiB |
| 64 × 12 s per-worker | 8,12 s / 24,43 s | 7,78 s / 22,46 s | 117,4 / 109,1 MiB | 116,5 / 125,9 MiB |
| 128 × 12 s per-worker | 8,56 s / 42,59 s | 11,65 s / 43,31 s | 119,2 / 167,3 MiB | 143,1 / 283,4 MiB |
| 64 × 6 s shared | 3,04 s / 2,17 s | 2,82 s / 2,04 s | 67,9 / 37,9 MiB | 68,3 / 38,5 MiB |
| 128 × 6 s shared | 6,42 s / 3,99 s | 5,79 s / 4,52 s | 118,8 / 56,3 MiB | 111,7 / 61,3 MiB |

A CPU de "antes" não é comparável direto: os processos ficavam 35–40 s vivos esperando o prazo, e o RSS do agente sobe
cerca de 1 MiB/s nesse período (§1.7).

Contadores finais da corrida instrumentada (`t02_e2_instr`, 64 e 128 workers × 12 s em `shared`): nos dois processos
`tasks_len` fica em 2 048 e `tasks_rejected=0`; terminais saíram sob pressão (agente 1 873 e 8 572; cliente 2 547 e
14 533). Desfechos: 2 984/2 984 e 4 302/4 302, sem erro nem timeout.

### 2.5 Caminho medido (Criterion, `.62`, release, mesma VM)

Baseline de controle `ctrl_ba35eba`, gravada antes de qualquer mudança no caminho (`bench_ctrl_hotpath2`).

| Benchmark | Controle `ba35eba` | T-914-06 `d58e4e5` | T-914-07 `56bf9a4` |
|---|---|---|---|
| `push_output`, 64 blocos | 35,20 µs | 35,19 µs (−1,4%) | 30,91 µs (−14,9%) |
| `push_output`, 512 blocos | 318,8 µs | 309,0 µs (−1,7%) | 269,4 µs (−15,9%) |
| `push_output`, 2 048 blocos | 1,299 ms | 1,274 ms (−0,8%; sem mudança, p = 0,05) | 1,098 ms (−15,9%) |
| `upsert_and_read_task` | 274,1 ns | 269,5 ns (−0,6%; sem mudança, p = 0,22) | 267,7 ns (−2,2%) |

Veredito do Criterion contra o controle: T-914-06 sem mudança em dois benchmarks e −1,4% / −1,7% nos outros dois;
T-914-07 "Performance has improved" nos quatro. O ganço vem de a reserva ser uma operação só sob o guard da chave
(antes eram duas consultas ao mapa e dois atomics). Evidência: `evidence/t02/bench`.

### 2.6 Achados no caminho

- **Testes do mesmo binário compartilham o domínio.** `cargo test` roda os testes de um binário em paralelo; com os dois
  testes novos no domínio 232, as amostras de um entraram no leitor do outro (`c06_dds_all`: o primeiro parou ao contar
  10 000 entregas antes de receber a última tarefa). Cada teste passou a ter domínio próprio.
- **O domínio 233 não existe.** Na primeira tentativa de separar os domínios usei 233; `DataSpace::new` falhava com
  `DDS error code: -1` em 5 de 5 execuções em paralelo (`dds_adm3_r1`). O rastreamento do CycloneDDS
  (`evidence/t02/t06_runs/dds_trc1/trace_log.txt`) dá a causa: `Failed to create discovery multicast socket for domain 233:
  resulting port number (65650) is out of range` — a porta de descoberta é `7400 + 250 × domínio`, logo o maior domínio
  válido é o 232. O segundo teste usa 210. Uma leitura anterior atribuíra esse `-1` a uma escrita; estava errada.
- **O cache de `TaskOutput` tem a mesma barreira.** No cliente, a 128 workers, `rejections_by_kind=Outputs=1209`: o cache
  de saídas recusa o bloco de uma tarefa nova quando tem 2 048 chaves, e as chaves só saem quando a tarefa sai do mapa de
  tasks. O E2 não consome blocos (por isso 4 302/4 302), mas um consumidor que precise do conteúdo — o E5 mede TTFC e
  ICL por blocos — perde amostras. Medido e corrigido na T-914-08b (§2.9): das 1 446 recusas, 1 387 eram blocos de tarefa que já
  saiu do cache de tasks e 59, de tarefa ativa.
- `tasks_len` chegou a 2 049 numa amostra do cliente: a corrida de primeiras inserções já documentada no teto ("soft"
  por poucas), não a barreira.
- O RSS máximo cresce com o total processado, não com o cache, que continua no teto: agente 202 MiB com 4 309 tarefas
  contra 118 MiB com 2 048–2 176. A verificar no sustentado (T-914-22) e na limpeza dos caches por família de chave
  (T-914-08).

### 2.7 Evidências contra e limites

- Debug e uma rodada por célula: serve para mostrar que a barreira sumiu, não para comparar vazão, CPU ou memória. O A/B
  em release, ≥ 5 pares alternados, é a matriz (T-914-22).
- "Antes" e "depois" vêm de commits diferentes no mesmo dia e na mesma VM, sem alternância.
- A evicção sob pressão tira a terminal mais antiga mesmo recente: por desenho (REQ-914-02). Uma vez fora do cache
  local, essa terminal não volta a esse processo.
- Só a crate `dds-dataspace` foi testada na íntegra; `agent` e `benchmarks` compilam no clippy, e as demais fecham no
  gate geral (T-914-20).
- A API pública do orçamento mudou (`admits`, `admits_replacing`, `add`, `sub` removidos). Não há chamador fora da crate
  no workspace.
- A reentrega atrasada do mesmo `seq_num` continua valendo como aceita só quando a troca coubesse (nada é guardado em
  nenhum caso). Comportamento anterior preservado, não revisado.

### 2.8 T-914-08 — caches de LLM: limpeza por família de chave

**O que havia.** O único cache de LLM sem limite no agente era o mapa de telemetria do `CloudEngine` (agente
`--engine cloud`), com uma entrada por chave de inferência. A única limpeza, `take_telemetry`, tirava a chave exata; no laço
de ferramentas cada turno é gravado sob `{request_id}#t{n}` (`{request_id}` = `{task_id}#{retry_count}`) e essas entradas
nunca saíam. E nada no agente chamava a limpeza: só testes chamavam. O mapa crescia uma entrada por inferência (ou por
turno) pela vida do processo. Os demais mapas do agente por `request_id`/`call_id` (os `pending` dos engines DDS e do
executor de ferramentas) saem por guard RAII, e os caches do gateway (`LlmCache`, `CloudCache`) já tinham teto FIFO —
conferido no código, sem medição.

**O que mudou** (`8373a12`). `take_telemetry(id)` tira da memória a família inteira — `id` e tudo que começa com `id#` —
e continua devolvendo a entrada da chave exata; `take_telemetry_family` devolve todas as que saíram. O que só partilha o
prefixo fica (`task-12` diante de `task-1#0`, e a outra tentativa `task-1#1`). O mapa ganhou teto de 4 096 entradas
(`TELEMETRY_CAPACITY`; `with_telemetry_capacity` troca): cheio, sai a mais antiga, FIFO como o `LlmCache` do gateway
(T-820-12). O log estruturado e o JSONL de telemetria não dependem do teto. O plano previa só a limpeza por família; o teto
entrou porque a limpeza não era chamada em produção — é a parte que fecha o crescimento de verdade.

**Vermelho e verde** (`evidence/t02/t08_runs`):

| Defeito | Vermelho | Verde |
|---|---|---|
| Entradas `{id}#t{n}` nunca saem; `task-12` não pode sair junto | `red_llm1`: 0 passaram, 2 falharam (`take_telemetry_removes_the_whole_family_and_keeps_the_neighbors`) | `grn_llm1`: 15 em `engine_cloud::tests` (10 que já havia e 5 novos) |
| O mapa não tem teto | `red_llm1`: `telemetry_map_has_a_ceiling` guardou as 5 000 entradas | idem (`telemetry_at_the_ceiling_evicts_the_oldest_entry`, `telemetry_with_zero_capacity_keeps_nothing`) |

**Validação sobre `8373a12`** (crate `agent`, `.63`, rustc 1.95.0, árvore limpa): fmt + clippy 0 / 0 com `dds`
(`chk_c08_dds`) e sem (`chk_c08_nodds`); sem DDS, 16 binários: 95 passaram, 0 falhas (`c08_nodds_all`); com DDS pela fila,
16 binários: 102 passaram, 0 falhas, 1 ignorado (`c08_dds_seq`).

**Duas rodadas falharam antes, e não por causa da correção.** Rodei `cargo test -p agent --features dds` no paralelismo
padrão. `o4b_stuck_task_gets_a_terminal_instead_of_hanging` para no `assert!` de `tests/o4b_observer.rs:522`: o binário do
orquestrador não estava no alvo — `cargo test -p agent` não o constrói. Construído o binário, a mesma rodada falhou de novo:
os três testes de `tests/shutdown.rs` (domínio 124) e os dois de `o4b_observer.rs` (domínio 92) rodam em paralelo e se
enxergam (`ShutdownReport { finished: 1, panicked: 3, … }` onde se esperava 1 pânico). O gate do repositório
(`tools/ws_test.sh`) constrói o binário antes e roda com `--test-threads=1`; do jeito do gate, tudo passa. As duas rodadas
(`c08_dds_all`, `c08_dds_all2`) ficam na evidência como registro do desvio de invocação. As contagens "com DDS" da §2.3
foram tomadas no paralelismo padrão e passaram; dali em diante uso o modo do gate.

**Limites.** O caminho cloud real não foi exercitado: exige `--allow-paid-api`. Os testes usam servidor falso em loopback
(`cloud_e2e`, domínio do próprio teste) e `engine_cloud::tests`; o E2 é `--engine mock`. Não há antes/depois de RSS do
agente cloud — o defeito era crescimento sem teto, e o teto é o limite verificável (4 096 entradas, ~1,4 MB).

### 2.9 T-914-08b — teto de chaves do cache de `TaskOutput`

**Diagnóstico antes da correção** (`c199b38`, só contadores; E2 instrumentado `t08b_diag`, `.62`, debug, domínio 231,
seed 7, uma rodada por célula). Cada recusa de bloco pelo teto de chaves passa a ser contada pelo estado da tarefa no cache
de tasks no instante da recusa:

| Célula — cliente | Recusas de bloco por teto de chaves | terminal | ausente | ativa |
|---|---|---|---|---|
| 64 w × 12 s shared | 0 | 0 | 0 | 0 |
| 128 w × 12 s shared | 1 446 | 0 | 1 387 | 59 |
| 128 w × 12 s per-worker | 0 | 0 | 0 | 0 |

No agente `outputs_len=0` nas três células: ele publica o tópico e não o consome. Do lado do cliente, 96% das recusas eram
blocos de tarefas que **já tinham saído** do cache de tasks e 4% (59) de tarefas **ativas** — 59 blocos perdidos em
streaming, que o E2 não acusa porque não consome conteúdo.

**Mecanismo.** Os tetos de chaves de tasks e de outputs são o mesmo (2 048). Quando uma terminal sai do mapa de tasks, os
blocos dela saem junto. Mas o leitor de saídas do cliente vai atrás do de tasks: um bloco que chega depois dessa evicção
nasce de novo como chave de uma tarefa que não está mais no cache — e essa chave não saía nunca. Os resíduos ocupam o teto;
quando ele enche, todo bloco de tarefa nova é recusado, seja de qual tarefa for. Sem resíduo a pressão não existe: uma
tarefa que está no cache de tasks sem chave de saída deixa necessariamente uma vaga.

**Vermelho com DDS de verdade** (`red_outflow1`, mesmo commit; `tests/output_cache_flow.rs`, domínio 211, capacidade 64):
5 000 tarefas, cada uma com a task e um bloco — 1 552 blocos entregues de 5 000; 3 448 recusas, todas de tarefa ausente.

**O que mudou** (`896610e`). Com o cache de outputs no teto e chegando chave nova, sai primeiro uma chave de tarefa que já
não está no cache de tasks (resíduo), depois a da tarefa terminal de conclusão mais antiga. Bloco de tarefa ativa nunca sai
para dar lugar a outro; só com chaves de tarefas ativas o bloco novo é recusado, com motivo tipado
(`OutputRejectReason::KeysFullActive`; `push_output_typed` devolve o motivo, `push_output` continua devolvendo o par). A
remoção reconfere o estado sob o guard do shard — tarefa ausente que voltou, ou terminal que ganhou tentativa nova, entre a
escolha e a remoção, não perde os blocos —, na ordem de travas outputs → tasks, para a qual não há caminho na ordem
contrária. Os evictores ficam na mesma fila dos de tasks; a chave que sai leva seus bytes do orçamento. `InMemoryDataSpace`
espelha com os mesmos helpers (`next_output_victim_in`, `remove_output_victim_in`). A escolha varre as chaves do cache
(O(n) por evicção, só sob pressão).

**Depois** (`t08b_fix`, commit `896610e`, mesmas células):

| Célula — cliente | Recusas de bloco (terminal / ausente / ativa) | Chaves que saíram para abrir vaga (terminal / ausente / ativa) | Tarefas ok |
|---|---|---|---|
| 64 w × 12 s shared | 0 / 0 / 0 | 0 / 0 / 0 | 2 988 / 2 988 |
| 128 w × 12 s shared | 0 / 0 / 0 | 3 / 722 / 0 | 3 996 / 3 996 |
| 128 w × 12 s per-worker | 0 / 0 / 0 | 0 / 0 / 0 | 2 563 / 2 563 |

As 59 recusas de tarefa ativa foram a zero; nenhuma chave de tarefa ativa saiu.

**Verde e validação sobre `896610e`** (crate `dds-dataspace`, `.63`, árvore limpa; `evidence/t02/t08b_runs`): cinco
testes unitários (`admission_tests::outputs`) e um diferencial mock × cache real no teto de chaves
(`outputs_do_mock_espelham_o_cache_real_no_teto_de_chaves`); fmt + clippy 0 / 0 com e sem `dds`; sem DDS, 22 binários: 72
passaram, 0 falhas, 1 ignorado (`c08b_nodds_all`); com DDS pela fila, no modo do gate, 22 binários: 108 passaram, 0 falhas,
2 ignorados (`c08b_dds_seq`) — inclui `output_cache_flow` e os dois de `cache_admission_dds`.

**Achado: a republicação do terminal recria chave de tarefa que já saiu.** O agente reescreve o terminal a cada 2 s durante
12 s contados da confirmação do claim (P1-11, `spawn_terminal_republish`). Depois que a tarefa saiu do cache de tasks sob
pressão, cada reescrita que chega entra pelo ramo `Vacant` do `upsert_task` e recria a chave; para abrir vaga sai outra
terminal, com seus blocos. Por isso `tasks_evicted` passa do número de tarefas: 13 896 no cliente e 8 568 no agente para
4 302 tarefas (128 workers, shared), 21 236 no cliente em per-worker. Não perde tarefa ativa — a chave recriada é terminal e
é a primeira a sair de novo —, mas cada recriação custa uma varredura e adianta em uma a saída de uma terminal real. Dono:
T03 (republisher). Registrado, não corrigido aqui.

**Limites.** Uma rodada de debug por célula: a 128 workers em shared a rodada depois da correção fez 3 996 tarefas contra
4 302 na de diagnóstico (256 contra 264 tarefas por segundo); as três rodadas anteriores dessa célula no mesmo dia ficaram entre 4 302 e
4 309 (`t02_e2`, `t02_e2_instr`, `t08b_diag`), mas não há repetição que separe ruído de custo. O caminho sem pressão não mudou (`accepts_key` é o mesmo);
o custo novo é a varredura por evicção, 725 vezes em 16 s nessa célula. A comparação de vazão é a matriz em release
(T-914-22). Entre a remoção da chave e a do orçamento dela há a mesma janela de corrida que já existia em
`remove_task_data` (bytes de um bloco contados sem chave); não foi fechada.

### 2.10 T-914-08c — caminho quente de `upsert_task`: uma única busca

**O que apareceu.** Depois de `896610e` o Criterion contra o controle acusou regressão em um dos quatro
benchmarks: `upsert_and_read_task` em 285,0 ns e 288,7 ns em duas rodadas (+4,0% e +5,3% contra `ba35eba`),
quando os commits anteriores estavam abaixo do controle. Os outros três seguiram melhor que o controle. O diff
de `c199b38` para `896610e` não toca `upsert_task`, `read_task` nem `supersedes`, e os seis contadores novos entram
no fim do struct.

**Bissecção** (Criterion, `.62`, release, uma rodada por commit, mesma baseline; `evidence/t02/bench`):

| Commit | `upsert_and_read_task` |
|---|---|
| `ba35eba` (controle) | 274,1 ns |
| `56bf9a4` | 265,9 e 267,7 ns |
| `8373a12` | 268,0 ns |
| `c199b38` | 270,4 ns |
| `896610e` | 285,0 e 288,7 ns |

**Causa: código de máquina, não algoritmo nem alinhamento.** `dis914.sh` sobre os dois binários (`dis_hot_180423`):
o laço do benchmark (`cache_hotpath::benches`) é o mesmo nos dois — 5 223 instruções; só mudam deslocamentos de
pilha, porque o `TopicCaches` da pilha ficou 48 bytes maior. `TopicCaches::upsert_task` é diferente: 1 369 instruções
em `56bf9a4` e 1 291 em `896610e`, com outros registrários e outra pilha. Em `56bf9a4` o `contains_key` do DashMap
está embutido (a chamada a `hash_u64` e a sondagem do hashbrown dentro da função); em `896610e` virou chamada fora
de linha — `DashMap::_get`, que cria e destrói a guarda de leitura — antes do `get_mut`: 3 contra 2 chamadas a
`hash_u64` na função. O inliner do LTO mudou de decisão entre as duas builds. A função também contém, embutido, o
caminho de pressão (a evicção sob `evict_lock`, com a varredura das terminais), que o benchmark não executa.

**Medição** (`perf stat`, chamada direta ao binário com `--bench`, 3 s de aquecimento + 8 s de medição, 20 amostras;
`ps4_*`, quatro rodadas por árvore alternadas). Custo por iteração = contagem × tempo mediano da iteração ÷ tempo
total:

| Árvore | Tempo por iteração | Instruções por iteração | Ciclos por iteração |
|---|---|---|---|
| `56bf9a4` | 272–290 ns (média 279) | 1 732–1 841 (1 782) | 882–951 (904) |
| `896610e` | 282–291 ns (média 287) | 1 835–1 888 (1 867) | 920–958 (941) |

Sob o `perf stat` a diferença de tempo é +2,8% (o medidor pesa e o ruído da VM é dessa ordem), mas as contagens não
dependem disso entre as duas árvores: **+85 instruções e +37 ciclos por amostra** em `896610e`.

**O que mudou** (`e734e99`). O caminho comum — chave já presente, o caso de cada amostra de um tópico de estado —
fazia duas buscas: `contains_key` (hash e lock de leitura) e `get_mut` (hash e lock de escrita). Agora faz um
`get_mut` primeiro; só para chave nova vêm a checagem do teto (`len()` trava todos os shards, sem guard vivo) e o
`entry()`, que reconfere o estado da chave. O comportamento é o mesmo, inclusive nas corridas entre threads: as
janelas são as mesmas do código anterior.

**Depois.** Criterion (`bench_t08c_hotpath`, `bench_t08c_hotpath2`): `upsert_and_read_task` em 246,9 ns e 246,4 ns
(−9,9% e −10,1% contra o controle, 14% abaixo de `896610e`); `push_output` no mesmo intervalo de `896610e`
(31,5 µs, 272–278 µs e 1,126–1,171 ms; −10% a −15% contra o controle). `perf stat` (`ps5_*`, alternando com
`56bf9a4`): 1 558–1 626 instruções e 763–790 ciclos por iteração nas três rodadas válidas (médias 1 587 e 781)
contra 1 786 e 910 nas seis rodadas de `56bf9a4` — **−199 instruções e −130 ciclos por amostra**. A quarta rodada
de `e734e99` (`ps5_ws-dev_182543`, rodada 2) saiu fora: 366 ns e 1,42 instruções por ciclo contra 2,0 nas demais,
perturbação de fora durante a rodada; fica registrada e fora das médias.

**Verde e validação sobre `e734e99`.** Mudança de desempenho sem mudança de comportamento: o vermelho é a medição
acima. Sobre o commit limpo (crate `dds-dataspace`, `.63`; `evidence/t02/t08c_runs`): fmt + clippy 0 / 0 com e sem `dds`
(também `agent` e `benchmarks`); sem DDS, 22 binários: 72 passaram, 0 falhas, 1 ignorado (`c08c_nodds_all`); com DDS
pela fila, no modo do gate, 22 binários: 108 passaram, 0 falhas, 2 ignorados (`c08c_dds_seq`) — incluem o estresse
concorrente do cache e o de fluxo contínuo. No E2 de debug (`t08c_fix`, domínio 231, seed 7, uma rodada por célula):
2 983/2 983 (64 w shared), 4 030/4 030 (128 w shared) e 2 581/2 581 (128 w per-worker), sem erro nem timeout e sem
nenhuma recusa nos dois processos. A célula de 128 workers ficou entre as duas rodadas anteriores (`t08b_diag`:
4 302; `t08b_fix`: 3 996).

**Limites.** Microbenchmark de uma thread, de poucos nanossegundos por iteração, sensível à decisão do inliner e ao
ruído da VM: por isso a conclusão se apoia nas contagens do `perf stat` e no disassembly, não só nos tempos. A
decisão do inliner segue dependendo do resto da função; o caminho de pressão embutido em `upsert_task` é candidato
a sair dela (`#[cold]`) na T10, com medição. Os demais upserts do cache (`accepts_key` + `entry`) fazem ainda duas
buscas por amostra; nenhum está no caminho do E2 — registrado para a T10.

## 3. T04 — escrita final e integridade da saída

### 3.1 O que havia

O terminal de uma task saía do que os writes de `TaskOutput` fizeram: o agente esperava o ack do chunk final com
`tokio::time::timeout`; no estouro, contava `output_ack_timeouts`, devolvia `Err("timeout …")` e **descartava o
receptor do ack**. O worker, do outro lado, conferia `ack.is_closed()` antes de escrever o final e o pulava se o
produtor já tivesse desistido (P1-10). Duas janelas ficavam abertas:

1. **Conferência e write.** Entre o `is_closed()` do worker e o `dds_write` o produtor podia desistir: o final saía
   depois do FAILED publicado (terminal fantasma). O pulo só fechava a janela quando o worker ainda não tinha chegado
   ao pedido.
2. **Timeout com o write em andamento.** Se o worker já estava dentro do `dds_write` do final, o estouro do prazo era
   lido como "não foi escrito": a task ia a FAILED com o final na malha — o cliente via os dois.

E o dreno dos chunks não finais (T-914-10): estourado o prazo de 500 ms sem erro registrado, era só um aviso e a
task ia a DONE com chunks ainda na fila.

### 3.2 Teste falhando antes, passando depois

`red_t04_1` (código em `72505cf` + os dois testes novos; crate `agent`, `output_terminal`, com `write_fn` injetado e
barreiras, sem participante DDS): 5 passaram, 2 falharam.

| Teste | Antes | Depois |
|---|---|---|
| `prazo_esgotado_com_escrita_em_andamento_nao_vira_falha` | `Err("timeout (50ms) aguardando ack do write final")`, com o write confirmando em seguida | `Ok(())` |
| `dreno_estourado_vira_causa_de_falha` | `None` — a task iria a DONE | `Some("chunks não finais não drenados em 100ms (1 pendentes)")` |

### 3.3 O que mudou (`8822048`, T-914-09 e T-914-10)

**Tíquete** (`FinalTicket`, `dds-dataspace`): um único CAS decide quem chegou primeiro ao chunk final — o worker
(`try_start`) ou o produtor (`try_cancel`). A resposta do worker passou a ser tipada
(`Result<WriteOutcome, DataSpaceError>`: `Written`, `Skipped` ou o erro real). O produtor não descarta mais o
receptor: `FinalAck::wait` espera o primeiro prazo; `FinalAck::resolve` cancela ou, se o worker já tinha iniciado,
espera o desfecho real num segundo prazo. Abandonar o tíquete sem resolver (drop) cancela o que ainda não começou —
o mesmo que o `is_closed()` do P1-10.

| Primeiro prazo | Tíquete | Desfecho | Terminal |
|---|---|---|---|
| estourado | pendente → cancelado | nada será escrito (`output_ghost_final`) | FAILED "… cancelado antes de o worker iniciar" |
| estourado | iniciado; write confirmou | `Written` | DONE |
| estourado | iniciado; write falhou | `Failed(erro real)` | FAILED com a causa real |
| estourado | iniciado; sem resposta no segundo prazo (2 s) | `Unresolved` (`output_final_unresolved`) | FAILED "… não respondeu em 2s" |
| estourado | canal fechado | `Closed` | FAILED "writer pool encerrou…" |
| dentro do prazo | qualquer | resposta real | DONE, ou FAILED com a causa real |

**Dreno** (T-914-10): prazo próprio de 10 s (`AGENT_NON_FINAL_DRAIN_TIMEOUT_MS`); estourado, vira causa de FAILED
("chunks não finais não drenados em … (N pendentes)") e contador `output_drain_timeouts`. O dreno só roda quando o
final foi confirmado: com o final cancelado ou falho a causa já está dada, e os chunks já enfileirados saem de
qualquer forma.

### 3.4 Verde e validação

**Com `write_fn` injetado, sem participante DDS** (`.63`, sobre `72505cf` + o patch; `evidence/t04/t04_runs`):
`output_terminal` 11 passaram (`grn_t04_unit`); `writer_pool` 19 passaram, 0 falharam (`grn_t04_pool`; o arquivo tem dois
testes que abrem participante, então foi pela fila); crate `agent` inteira 88 passaram (`grn_t04_lib`).

**Com DDS real e observador independente** (domínio 117, rajada de 3 000 chunks + o final, uma execução por cenário):

| Cenário | Terminal | Contadores do pool | Observador: não finais / finais |
|---|---|---|---|
| prazo do ack de 1 ms (`grn_t04_ghost1`) | FAILED em 102 ms — "timeout (1ms) aguardando ack do write final; cancelado antes de o worker iniciar" | `ghost_final=1`, `ack_timeouts=1`, `unresolved=0`, `drain_timeouts=0`, `completed=3000`, `failed=0` | 3 000 / 0 |
| prazos normais (`grn_t04_ghostn`) | DONE em 155 ms | `ghost_final=0`, `ack_timeouts=0`, `completed=3001`, `failed=0` | 3 000 / 1 |

**Sobre o commit limpo `8822048`** (árvore sem patch): fmt + clippy 0 / 0 com e sem `dds` (`c04_chk`, `c04_chk_n`);
crate `agent` em série, no modo do gate: 16 binários, 109 passaram, 0 falharam, 1 ignorado (`c04_agent_seq`); crate
`dds-dataspace` em série: 22 binários, 114 passaram, 0 falharam, 2 ignorados (`c04_dds_seq`); os dois cenários do
observador repetidos (`c04_ghost1`: FAILED em 103 ms, 3 000 / 0; `c04_ghostn`: DONE em 155 ms, 3 000 / 1).

**E2 de regressão** (`t04_e2`, `.62`, debug, domínio 231, seed 7, uma rodada por célula, as mesmas de `t08c_fix`):
64 w shared 2 995/2 995, 128 w shared 4 090/4 090, 128 w per-worker 2 567/2 567 — sem erro nem timeout e sem recusa
nos dois processos (`evidence/t04/t04_e2`). A célula de 128 workers em shared fez 4 090, entre `t08c_fix` (4 030) e
as rodadas de diagnóstico (4 302): uma rodada por commit, sem repetição; a comparação de vazão é a matriz em release
(T-914-22).

### 3.5 Limites

- **Sem resposta no segundo prazo.** O final pode sair depois do FAILED publicado; é o único caso de final fantasma
  que resta, agora com causa explícita e contador (`output_final_unresolved`). O segundo prazo (2 s) cobre as
  tentativas de erro transiente (1+2+4+8 ms) e o bloqueio do write com histórico cheio pelo default do CycloneDDS
  (100 ms por tentativa); não foi medido sob backpressure real.
- **Dreno estourado com o final já escrito.** Com mais de um worker o final pode sair antes de um chunk do meio; se o
  dreno estoura depois disso, a task vai a FAILED com um chunk final na malha. O terminal é a fonte de verdade: chunk
  final no stream não implica DONE.
- **Chunks não finais depois do FAILED.** Os chunks já enfileirados continuam sendo escritos depois de um FAILED por
  cancelamento ou falha do final (no estresse de 1 ms, os 3 000 foram escritos); só o final é cancelado.
- **O E2 usa `--engine mock`**, que não publica `TaskOutput`: o caminho de saída é exercitado pelos testes do pool,
  pelos unitários do agente e pelos dois cenários com observador DDS, não pelo E2.
- O pulo continua configurável (`WRITER_POOL_SKIP_CLOSED_ACK=0`, A/B do P1-10): desligado, o worker escreve o final
  mesmo cancelado e o produtor que estoura o prazo desiste (`Abandoned`) — o comportamento antigo, sem garantia.

## 4. T03 — expiração, recuperação e ownership

### 4.1 O que havia

- **PENDING vencido sem desfecho.** O agente não claima task com `deadline_ns` vencido (`claim::is_eligible`, P0-3 do
  review de 2026-12-18) e o orquestrador só publicava `QoS.Violation("requested_deadline_missed")`: a task ficava PENDING
  para sempre e o cliente esperava até o próprio timeout. A máquina de estados não tinha a transição PENDING → FAILED.
- **Tentativa tomada morta aos 60 s.** Quando a reatribuição não ganha a arbitragem (o writer do dono anterior continua
  registrado), a entrada fica no republisher. O republisher só reconhecia dois desfechos: o mesh em PENDING, ou o TTL de
  60 s estourado. Se a nova tentativa era tomada — mesmo `retry_count`, fora de PENDING —, aos 60 s saía
  `FAILED(REASSIGN_NOT_VISIBLE)` com ownership por cima da execução. Era o caso do próprio dono reaparecendo: o reaper
  o deu por morto pelo heartbeat, reatribuiu, e o write dele (strength 100) seguiu vencendo a arbitragem. No mesmo
  caminho, a reatribuição por **progresso estagnado** (60 s sem transição) publicava o terminal por cima de uma execução
  cujo dono estava vivo, com heartbeat em dia — uma inferência longa.
- **Republicação do terminal recriava chave evictada** (achado da T-914-08b, §2.9): o agente reescreve o terminal a cada
  2 s durante 12 s contados da confirmação do claim (O-4b/P1-11), para o caso de o terminal ter perdido a arbitragem para
  o writer de um agente morto. Cada reescrita que encontrava a chave fora do cache local recriava a chave e evictava outra
  terminal.

### 4.2 Teste falhando antes, passando depois

| Vermelho | Árvore | O que falhou |
|---|---|---|
| `red_t03_1` — unitários de `state_machine`, sem DDS | `8822048` + os testes | 16 passaram, 2 falharam: `transicao_de_expiracao_pending_para_failed` ("PENDING com prazo vencido tem que poder expirar") e `reassign_tomada_nao_vira_terminal` (`left: Expired`, `right: Expired` — a tentativa tomada caía no terminal) |
| `red_t03_2` — integração, domínio 232 | `8822048` + os testes | `t914_pending_com_deadline_vencido_expira_com_causa_visivel`: "PENDING vencido não chegou a FAILED em 20 s" |
| `red_t03_3` — unitário de `agent`, sem DDS | `8822048` + o teste, decisão que sempre reescreve | `republish_pula_quando_o_terminal_ja_saiu_do_cache_local`: esperava `Skip`, veio `Rewrite` |
| `red_t03_4` — controle da proteção do dono vivo, integração, domínio 231 | árvore final com a proteção desligada | `t914_tentativa_tomada_nao_vira_terminal` falha aos 122 s: `Some((4, "REASSIGN_NOT_VISIBLE"))` |

O quarto vermelho é de um defeito que o teste achou no caminho. A primeira correção (`Taken`) passou no unitário, mas o
teste de integração continuou falhando aos 60 s (`grn_t03_tomada`, `grn_t03_reaper`: 5 passaram, 1 falhou). O teste
tinha uma premissa errada: o agente reaparecia e **não retomava o heartbeat** — meio segundo depois o reaper voltava a
dá-lo por morto, reatribuía de novo (retry 2) e, sem ninguém para tomar a tentativa, o TTL publicava o terminal: é o
comportamento esperado para um dono que está mesmo morto. Reescrito com o heartbeat retomado, o mesmo teste expôs a
segunda entrada que o reaper cria — a da reatribuição por progresso estagnado, cujo TTL estoura 60 s depois —, e por
leitura do caminho `Expired` a proteção do dono vivo foi acrescentada junto. Por isso ela foi controlada à parte
(`red_t03_4`): sem ela, o terminal sai aos 122 s.

### 4.3 O que mudou (`d637346`, T-914-11 e T-914-12)

**Expiração.** A máquina de estados ganhou PENDING → FAILED e `expire` (só a partir de PENDING, motivo
`DEADLINE_EXCEEDED`). A decisão é pura e vem depois da releitura do mesh (`decide_expiry`): sem prazo, isenta; dentro
do prazo, nada; mesh terminal, nada; mesh fora de PENDING (alguém reivindicou) ou amostra ausente, nada; vencida e
ainda PENDING, expira a partir da cópia do mesh. No tick do monitor, `expire_pending_tasks` publica o
`FAILED(DEADLINE_EXCEEDED)` **sem ownership** (strength de cliente: um claim de agente, 100+, sempre vence) e confere a
visibilidade a cada tick (`decide_expiry_visibility`): visível, a entrada sai; a task saiu de PENDING por outro caminho,
a entrada sai sem publicar nada; ainda PENDING, republica; depois de 5 s sem visibilidade, e com o mesh ainda em
PENDING, o terminal sobe **com ownership** — o mesmo caminho do republisher de reatribuições. `deadline_ns == 0`
continua isento e `reassign` segue preservando o prazo absoluto.

**Tentativa tomada e dono vivo.** `decide_reassign_visibility` ganhou o desfecho `Taken`: mesmo `retry_count` e estado
fora de PENDING — a entrada sai, sem terminal. `Expired` fica para tentativa antiga (retry menor) ou amostra ausente. No
caminho `Expired`, o terminal só é publicado sobre uma task que continua PENDING, que já é terminal (fica como está) ou
que está em ASSIGNED/RUNNING **com o heartbeat do dono parado**; uma task em andamento de dono vivo não recebe terminal,
e a entrada sai — o reaper de progresso tenta de novo na janela seguinte.

**Republicação do terminal** (agente). A decisão de cada iteração virou uma função pura (`republish_decision`): terminal
de outro dono no mesh, encerra; terminal deste agente no mesh **e chave já fora do cache local**, não reescreve; nos
outros casos, reescreve. Sem a reescrita, a chave não é recriada e nenhuma outra terminal é evictada; se o writer morrer
depois, a leitura seguinte não acha a task no mesh e a reescrita acontece.

**Ciclo de reaper.** O tick do monitor passou a chamar `run_reaper_cycle` (agentes mortos, progresso estagnado,
republicação das reatribuições, expiração), público para medir o ciclo sem o laço do monitor.

### 4.4 Verde e validação

Tudo abaixo está em `evidence/t03/t03_runs` (`.63`) e `evidence/t03/t03_e2` (`.62`), sobre `8822048` + o patch da T03
(hash `94e11c3b` da árvore nas execuções finais).

**Sem DDS** (`.63`): `state_machine` 21 passaram (`grn_t03_unit2`; os mesmos 21 já passavam sobre a primeira correção,
`grn_t03_unit`); crate `agent` 89 passaram (`grn_t03_agentlib`).

**Com DDS real** (`.63`):

| Teste | Resultado | O que prova |
|---|---|---|
| `t914_pending_com_deadline_vencido_expira_com_causa_visivel` (domínio 232; `grn_t03_expira`) | passou em 5,4 s | o cliente vê `FAILED` com `finish_reason == "DEADLINE_EXCEEDED"` e `completed_at_ns > 0`; a task com `deadline_ns == 0` continua PENDING |
| `t914_tentativa_tomada_nao_vira_terminal` (domínio 231; `grn_t03_tomada2`) | passou em 126 s | agente dado por morto, reatribuição sem visibilidade, agente de volta com heartbeat e RUNNING: em 124 s de observação nenhum terminal sai, e a task termina RUNNING, retry 1, dono original |
| arquivo `reaper` inteiro (`grn_t03_reaper2`) | 6 passaram em 143 s | os três testes novos e os três anteriores, juntos |
| `t914_ciclo_de_reaper_com_5000_tasks_medido` (domínio 228; `grn_t03_ciclo`) | passou; **ciclo de 418 ms** | 5 000 tasks estagnadas, nenhuma evictada: um ciclo completo não trava a ingestão |
| crate `agent` em série, no modo do gate (`grn_t03_agent_seq2`) | 16 binários, 110 passaram, 0 falharam, 1 ignorado | inclui os dois cenários do observador da T04 repetidos sobre a T03 (`output_ghost_final`: 1 ms → FAILED sem final; prazos normais → DONE com um) |

**fmt + clippy** na árvore final: 0 / 0 em `dds-dataspace` + `agent` + `benchmarks` e em `orchestrator`, com e sem
`dds`, `--all-targets` (`chk_t03_5a`, `5an`, `5o`, `5on`, `6o`). O clippy pegou uma correção no caminho: a primeira
versão do teste do agente (`chk_t03_3a`, rc 101, `field_reassign_with_default`) foi reescrita e todo o gate do agente
foi repetido sobre a árvore corrigida.

**Sobre o commit limpo `d637346`** (árvore sem patch; `c03_*`): fmt + clippy 0 / 0 em `dds-dataspace` + `agent` +
`benchmarks` e em `orchestrator`, com e sem `dds`, `--all-targets` (`c03_chk`, `c03_chk_n`, `c03_chk_o`, `c03_chk_on`);
`state_machine` 21 passaram (`c03_unit`); arquivo `reaper` em série: 6 passaram em 169 s (`c03_reaper`); crate `agent` em
série, no modo do gate: 16 binários, 110 passaram, 0 falharam, 1 ignorado (`c03_agent_seq`).

**E2 de regressão** (`t03_e2b`, `.62`, debug, domínio 231, seed 7): 64 w shared 3 008/3 008, 128 w shared
5 939/5 939, 128 w per-worker 5 695/5 695 — sem erro nem timeout. Uma execução anterior (`t03_e2`) **não é evidência
desta tarefa**: o `bins.sh` não aplica o patch e a árvore da `.62` estava limpa, ou seja, rodou `8822048` puro; ela
entra no relatório só como mais uma rodada do controle.

**Antes e depois, alternado** (`.62`, debug, domínio 231, seed 7, 12 s por célula, três rodadas alternando o binário do
agente de `8822048` puro — sha `77a88b1f…`, build de `ws-t03c`, árvore limpa — com o da T03 — sha `ce25492a…`; o
`dds-bench` é o mesmo binário nas duas pontas, sha `09005cfe…`):

| Célula | Controle — tarefas nas 3 rodadas | T03 — tarefas nas 3 rodadas | Mediana | Janela do bench (mediana) |
|---|---|---|---|---|
| 64 w shared | 2 976 · 2 945 · 2 752 | 3 008 · 2 967 · 3 008 | 2 945 → 3 008 (+2%) | 14,6 → 14,7 s |
| 128 w shared | 4 034 · 3 992 · 4 047 | 5 933 · 5 910 · 5 943 | 4 034 → 5 933 (**+47%**) | 16,1 → 14,7 s |
| 128 w per-worker | 2 585 · 2 577 · 2 530 | 5 697 · 5 586 · 5 710 | 2 577 → 5 697 (**+121%**) | 21,9 → 14,7 s |

Tarefas submetidas e concluídas nos 12 s de envio. As 18 execuções terminaram com `ok` igual ao número de
tarefas, 0 erros e 0 timeouts (`evidence/t03/t03_ab`; a tabela completa, com CPU e RSS, está em `TABELA.md`). As
faixas não se sobrepõem nas duas células de 128 workers — controle 3 992–4 047 em shared e 2 530–2 585 em per-worker,
T03 5 910–5 943 e 5 586–5 710 —, e a janela do bench, que no controle passava dos 12 s de envio esperando as respostas
atrasadas, fica em 14,7 s. A 64 workers as faixas se cruzam (2 752–2 976 contra 2 967–3 008): os 2% das medianas
estão dentro da variação entre rodadas.

O mecanismo está no log do agente: cada terminal é reescrito a cada 2 s durante a janela de 12 s — `attempts=5` em toda
task no controle. Com a T03, a iteração lê o mesh e o cache local antes de reescrever; a 128 workers a janela de
reescrita cai para `attempts=2 skipped=3` (a 64, `attempts=4 skipped=1`): três de cada cinco reescritas deixam de sair
porque a chave já tinha saído do cache de 2 048. Cada reescrita que saía era um `dds_write` a mais no pool de writers do
agente e uma amostra nova na malha, recebida e admitida pelo cliente.

### 4.5 Limites

- **Desvio de relógio.** A expiração usa o relógio do orquestrador; o agente usa o seu. Um agente com relógio atrasado
  pode claimar uma task que o orquestrador já considera vencida: a janela é a distância entre a última releitura do mesh
  e o write com ownership, e o TTL de 5 s com releitura a cada tick é o que a estreita. O claim em si é rejeitado pelo
  agente depois do prazo, pelo relógio dele.
- **Igualdade de strength.** Com dois writers de strength 10 (o do cliente que publicou a task e o do orquestrador), o
  CycloneDDS decide pelo GUID (`dds_rhc_default.c`, `inst_accepts_sample_by_writer_guid`): o write de expiração sem
  ownership pode ser aceito ou descartado conforme os GUIDs. Por isso a visibilidade é conferida e o terminal sobe com
  ownership depois do TTL — no teste de integração foi o caminho de 5 s que decidiu. Um strength entre o do cliente e o
  do agente tiraria essa loteria; não foi medido e fica como candidato.
- **Tentativa antiga ainda com dono.** No caminho `Expired` das reatribuições, uma tentativa antiga (retry menor) em
  ASSIGNED/RUNNING recebe o terminal quando o heartbeat do dono está parado, como antes. Dono vivo e sem progresso não
  recebe mais: o terminal só sai de outro caminho (falha do próprio agente, ou o dono parar o heartbeat). O custo é que
  uma execução travada com heartbeat vivo fica RUNNING enquanto o heartbeat existir.
- **Lado do cliente.** A republicação do terminal continua chegando ao cache do cliente, que não tem como saber que é
  uma republicação: as recriações de chave no cliente (12 055 evicções para 4 090 tasks no E2 de `t04_e2`) continuam,
  só que menos. Uma política de admissão que não evicte terminal por amostra de chave ausente é candidata a T10, com
  medição. O sinal exato para só republicar o terminal que perdeu a arbitragem é o status de ownership perdido do
  writer (`dds_get_ownership_lost_status`), que a lib não expõe (P1-11) — candidato na lib.
- **O E2 usa `--engine mock` e não sobe o orquestrador**: as mudanças do orquestrador são exercitadas pelos testes de
  integração do `reaper`, e o E2 só cobre a mudança do agente. A vazão do E2 em debug não é a da matriz: a comparação
  definitiva é em release (T-914-22).
- **Ciclo de reaper medido em debug**, em uma VM, com 5 000 tasks todas estagnadas (o pior caso do caminho de
  reatribuição): 418 ms. Com `check_every` de 2 s, a pausa na ingestão de `AgentRegistry` é de 0,4 s por tick; não
  bloqueia. Não foi medido em release nem com o republisher cheio de entradas não visíveis por vários ciclos.
- **"Versão" da task.** O IDL não tem campo de versão: a identidade da tentativa é `retry_count`, e é ela que as regras
  comparam.

## 5. T05 — CPU ociosa e ciclo de vida do WaitSet

### 5.1 O que havia

- **O driver girava parado.** Cada `DataSpace` tem um `WaitSet` compartilhado por todos os `stream_*()`, com um driver
  (uma task em laço de `wait_async`) que notifica o consumidor de cada leitor disparado. Sem nenhuma stream registrada,
  o WaitSet fica sem entidades — e `dds_waitset_wait` não espera nesse caso (`dds_waitset.c`, laço
  `while (ws->nentities > 0 && ws->ntriggered == 0 …)`, com o comentário "Only wait/keep waiting when we have something
  to observe"): devolve na hora. O driver entrava no regime quente (oito voltas imediatas, depois pausas de 250 µs a
  1 ms) **sem nada para entregar**. Era o estado permanente de todo processo que só faz presença, como o `studio-node`,
  e toda janela entre a saída do último registro e a entrada do próximo.
- **Medido antes da correção** (`.63`, debug, domínio 231; sonda `waitset_backlog_probe` e instância de teste do
  `studio-node`, §5.4): 439–440 wakeups/s e 11,0% de um núcleo sem nenhuma stream; `studio-node` com DDS e zero
  streams em 11,7% de um núcleo, com ~1 760 trocas de contexto por segundo — contra 0,00% do mesmo binário sem DDS.
- **O mesmo estado era o que `driver_restarts` contornava.** O contador existe como rede de segurança para a corrida
  "waitset momentaneamente sem entidades" (`PRECONDITION_NOT_MET`), que matava o driver em silêncio. Em repouso, esse
  estado não era momentâneo: era o regime de trabalho.

### 5.2 O que mudou (`19bad5a` + `3168b41`, T-914-13 e T-914-14)

Duas mudanças complementares em `crates/dds-dataspace/src/dispatch.rs`:

1. **Auto-anexação (`19bad5a`):** `SharedWaitSet::new` anexa o **próprio WaitSet a si mesmo**, com o cookie 0 (fora da
   faixa dos leitores, que começa em 1). O gatilho de um WaitSet é *level-triggered* e só muda com
   `dds_waitset_set_trigger`; o `Drop` já o arma (`set_trigger(true)`) para acordar o driver no encerramento. Até lá o
   cookie 0 nunca aparece entre os resultados e o driver bloqueia de verdade; quando aparece, o laço o ignora. Como o
   WaitSet nunca mais fica sem entidades, a corrida de `PRECONDITION_NOT_MET` deixa de ter onde acontecer e o teste de
   registro e liberação concorrentes passou a exigir `driver_restarts == 0`.
2. **Início sob demanda do driver (`3168b41`):** o gate `c05_dataspace` sobre `19bad5a` revelou um travamento real de
   shutdown no teste `tests/monitor.rs::liveliness_changed_fires_on_join_and_drop` (preso >15 min em
   `futex_wait_queue`). O teste cria um `DataSpace` (`ds_b`) que nunca abre nenhuma `stream_*()` e chama
   `std::mem::forget(ds_b)` para simular `SIGKILL` (mesmo padrão de `orchestrator/tests/qos_monitor.rs`). Como `19bad5a`
   já iniciava o driver em `SharedWaitSet::new` com `wait_async(i64::MAX)`, a thread de `spawn_blocking` ficava bloqueada
   para sempre em `dds_waitset_wait` impedindo o `Drop` do runtime Tokio. Em `3168b41`, `SharedWaitSet::new` inicia
   `driver = None` e `ensure_driver_started()` lança o driver apenas no primeiro `register()`. Processos sem `stream_*`
   não criam task nem thread de blocking-pool; uma vez iniciado, `SELF_COOKIE = 0` mantém o bloqueio sem giro mesmo após
   a remoção do último leitor.

### 5.3 Teste falhando antes, passando depois

| Vermelho | Árvore | O que falhou |
|---|---|---|
| `red_t05_1` — arquivo `shared_waitset`, DDS real, em série (`.63`) | `d637346` + os testes e a sonda, **sem** a correção (hash `dbd764e9…`) | 7 passaram, 2 falharam: `sem_nenhum_stream_o_driver_nao_gira` ("driver girou sem nenhuma entidade anexada: 228 wakeups em 500 ms — 221 pausas") e `registro_apos_ociosidade_entrega_e_remocao_volta_a_ociosidade` ("driver voltou a girar depois da remoção do último reader": 220 wakeups em 500 ms) |
| `c05_dataspace` — suíte `dds-dataspace` em série (`.63`) | `19bad5a` (auto-anexação sem início sob demanda) | `tests/monitor.rs::liveliness_changed_fires_on_join_and_drop` travou >15 min em `futex_wait_queue` no `Drop` do runtime Tokio (`std::mem::forget(ds_b)` com thread de `spawn_blocking` bloqueada em `wait_async(i64::MAX)`) |

Quatro testes novos em `tests/shared_waitset.rs`, um domínio por teste:

| Teste | Domínio | O que exige |
|---|---|---|
| `sem_nenhum_stream_o_driver_nao_gira` | 209 | com zero registros, 500 ms sem nenhum wakeup nem pausa quente |
| `registro_apos_ociosidade_entrega_e_remocao_volta_a_ociosidade` | 208 | depois de 500 ms parado, um registro novo recebe a primeira amostra em menos de 500 ms; com o leitor removido, 500 ms sem nenhum wakeup |
| `rajada_acima_de_64_registros_entrega_a_todos` | 207 | 70 streams — mais do que o buffer de 64 cookies de `wait_async` — recebem todas a mesma amostra: as que sobram no buffer continuam disparadas e vêm na volta seguinte |
| `dataspace_esquecido_sem_stream_nao_trava_shutdown_do_runtime` | 206 | `DataSpace` sem stream esquecido via `std::mem::forget` não trava o `Drop` do runtime Tokio (limite 5 s) |

### 5.4 Antes e depois

Mesma VM (`.63`), debug, rustc 1.95.0, domínio 231; ligações estáticas (`NEEDED_ddsc=0`). O "antes" são os binários
construídos sobre `d637346` com os testes e a sonda novos, sem a correção (probe sha `75086ccc…`, `studio-noded` sha
`8a5eb3f6…`); o "depois" final é sobre `3168b41` limpo (probe sha `b2eb9456…`, `studio-noded` sha `3d9d7007…`; a rodada
anterior `19bad5a` — `d47829af…`/`3a4b3aa0…` — também fica arquivada em `evidence/t05/t05_runs`). A CPU é `utime+stime`
de todas as threads do processo, lida em `/proc`.

| Condição | Antes (`d637346`) | Depois (`3168b41`, `19bad5a` p/ ocioso/sem DDS) |
|---|---|---|
| **Sonda, nenhuma stream** (60 s) — CPU do processo | **11,0%** · 11,0% de um núcleo | **0,0%** (`p_t05_depois2_vazio`) |
| — wakeups do driver | 26 328 (439/s) · 26 399 (440/s) | **0** |
| — pausas quentes | 26 295 · 26 319 | **0** |
| — trocas de contexto | ~1 765/s | **~1/s** (31 em 57,59 s) |
| — primeira entrega depois do repouso | 174 µs · 177 µs | 175 µs |
| — desligamento | 130 µs · 144 µs | 150 µs |
| **Sonda, uma stream ociosa** (60 s) — CPU | 0,1% | 0,2% (`p_t05_depois_ocioso`) |
| — wakeups do driver | 296 (5/s) | 289 (5/s) |
| — trocas de contexto | ~3/s | ~34/s |
| — primeira entrega depois do repouso | 982 µs | 1 190 µs |
| — desligamento | 198 µs | 254 µs |
| **`studio-node` de teste, sem DDS** (3 janelas de 60 s) | 0,00% · 0,00% · 0,00%; nenhuma troca | 0,00% · 0,00% · 0,00%; nenhuma troca |
| **`studio-node` de teste, com DDS e zero streams** (3 janelas de 60 s) — CPU | **11,80% · 11,67% · 11,77%** | **0,00% · 0,02% · 0,00%** (`s_t05_depois2_dds_zero`) |
| — trocas de contexto | ~1 759/s · ~1 768/s · ~1 761/s | **~1/s** nas três (87, 90, 88 em 60 s) |
| — desligamento (SIGTERM) | 3 ms sem DDS · 6 ms com DDS | 3 ms · **4 ms** |

Duas leituras da tabela. (1) A condição sem stream é a que a correção elimina: o processo parado deixa de consumir CPU
e de trocar contexto, a primeira amostra depois do repouso segue em ~175 µs (incluindo o spawn sob demanda do driver) e
o desligamento do runtime não trava mesmo sem `Drop`. (2) Com uma stream ociosa nada mudou de relevante: o driver já
bloqueava e continua a acordar ~5 vezes por segundo nas duas versões (§5.6).

A primeira execução "antes, nenhuma stream" mediu 0 trocas de contexto por defeito do script — `/proc/<pid>/status` só
traz as da thread principal. O script passou a somar `/proc/<pid>/task/*/status` e a medição foi repetida
(`p_t05_antes_vazio2`, a segunda coluna de "Antes").

### 5.5 Verde e validação sobre o commit limpo (`3168b41`)

Evidência empacotada em `evidence/t05/t05_runs` (41 execuções, `INDEX.txt` + `SHA256SUMS.txt`):

- **fmt + clippy (`--all-targets`, `-D warnings`):** 0 / 0 com `dds` (`c05_2_chk`, `c05_2_chkb`) e sem `dds`
  (`c05_2_chkn`) cobrindo `dds-dataspace`, `agent`, `benchmarks`, `client`, `llm-gateway`, `studio-node` e
  `orchestrator`.
- **Suítes completas em série pela fila (`--features dds --no-fail-fast -- --test-threads=1`, `.63`):**
  - `dds-dataspace` (`c05_2_dataspace`, 22 binários): **118 passaram, 0 falhas, 2 ignorados** em 123 s (`monitor` 2/0/0
    em 6,06 s; `shared_waitset` 10/0/0 em 6,41 s; antes da T05 eram 114/0/2 + 4 testes novos = 118/0/2).
  - `agent` (`c05_2_agent`, 16 binários): **110 passaram, 0 falhas, 1 ignorado** em 235 s.
  - `client` (`c05_2_client`, 6 binários): **14 passaram, 0 falhas, 0 ignorados** em 24 s.
  - `studio-node` (`c05_2_studio`, 5 binários): **55 passaram, 0 falhas, 0 ignorados** em 12 s.
  - `orchestrator::qos_monitor` (`c05_2_qosmon`): **2 passaram, 0 falhas, 0 ignorados** em 2,08 s (confirma o segundo
    teste com `std::mem::forget` sem travamento).
- **E2 de regressão (`t05_e2`, `.62`, `3168b41`, `difflinhas=0`, domínio 231, seed 7; `evidence/t05/t05_e2`):**
  - `64 w × 12 s shared`: **3 008 / 3 008 ok**, 0 erros, 0 timeouts, 0 recusas, janela 14,7 s (`t03_e2b`: 3 008).
  - `128 w × 12 s shared`: **5 939 / 5 939 ok**, 0 erros, 0 timeouts, 0 recusas, janela 14,7 s (`t03_e2b`: 5 939).
  - `128 w × 12 s per-worker`: **5 711 / 5 711 ok**, 0 erros, 0 timeouts, 0 recusas, janela 14,8 s (`t03_e2b`: 5 695).

### 5.6 Limites

- **Medido em debug, numa VM.** Os 11% do "antes" e o 0,00–0,02% do "depois" valem para a build de debug da `.63`; a
  matriz em release (T-914-22) repete a linha "Repouso e retomada".
- **Uma stream ociosa ainda acorda o driver ~5 vezes por segundo** (0,1–0,2% de um núcleo), antes e depois, e a taxa de
  trocas de contexto nessa condição foi de ~3/s antes e ~34/s depois, em uma execução cada. A causa dos 5 wakeups/s não
  foi investigada.
- **`DataSpace` com stream ativa que seja `std::mem::forget`ado.** O início sob demanda resolve todos os casos sem
  stream (os únicos do workspace). Se um chamador abrir uma `stream_*` e depois vazar o `DataSpace` com `mem::forget`,
  o driver já iniciado continuaria bloqueado em `wait_async(i64::MAX)` (sem `Drop` para armar `set_trigger(true)`).
- **A correção vale para o código da branch.** O `studio-noded` instalado nas VMs é o binário de outubro (63% de um
  núcleo na medição de 2026-12-20); continua parado e desabilitado no boot por decisão do autor. Reabilitar o serviço
  só com um binário construído a partir de `3168b41` ou posterior.
- **`driver_restarts` continua exposto.** Passar a crescer é sinal de outro erro em `wait_async`, não da corrida de
  entidades.

## 6. T06 — instrumento de medição

### 6.1 O que havia

Quatro defeitos estruturais no driver de benchmark (`crates/benchmarks/src/{driver,metrics,main}.rs`) e visibilidade
incompleta nos leitores internos de `DdsClientDds` (`crates/client/src/lib.rs`):

1. **Dupla contagem de `status_samples` em `shared`.** A bomba em `run_workers_shared_stream` incrementava
   `status_samples` ao ler cada amostra de `stream_tasks()`, e `submit_observed_shared` incrementava `status_samples`
   uma segunda vez quando o worker lia da caixa do `TaskEventBus`. Além disso, `TaskEventBus` só contava `dropped`
   (misturando `TrySendError::Full` e `TrySendError::Closed`, sem separar `routed`, `consumed` e `no_subscriber`).
2. **Leitores internos do cliente invisíveis.** `DdsClientDds::new` abre dois pumps internos persistentes
   (`stream_tasks` e `stream_task_outputs`), inclusive em corridas E2 que só observam status; antes não havia
   contadores públicos de quantas amostras esses pumps drenaram.
3. **Desfechos colapsados e sem `instrument_version`.** `RequestStatus` só tinha `Ok`/`Error`/`Timeout`/`NotRun`
   (fechamento de stream `None` virava `Timeout` em `submit_observed_shared`; `EventLagged`, `IncompleteStream`,
   `EventChannelClosed` e `DdsError` viravam `Error`), e o JSONL não identificava a versão do instrumento.
4. **E4 e E5.** Em E4, `--arm` era só anotação no JSONL (nunca chegava ao writer de `Tasks`) e `open_loop` aguardava o
   término da request anterior antes de sortear o próximo intervalo (geração serializada). Em E5, `base_record` era
   chamado antes de `submit_stream`, gravando `finished_at_ns` no instante da submissão, e `one_stream` acumulava
   `first_chunk`/`itl_sum`/`n_chunks` sem separar tentativas em caso de retry.

### 6.2 Vermelho antes da correção (`red_t06_1`)

Sobre `2a056e9` (`.63`, `--features dds`, `evidence/t06/t06_runs`): 0 passaram, 3 falharam (`rc=101`):

| Teste em vermelho | Falha observada antes da correção |
|---|---|
| `red_e5_finished_at_ns_e_instrument_version` | `wall_ms=0.008ms vs latency_ms=133.443ms` (`finished_at_ns` capturado na submissão) |
| `red_e4_arm_registra_qos_efetiva` | `E4 nao registrou qos_effective (nem aplicou --arm ao writer)` |
| `red_shared_nao_duplica_status_samples` | `status_samples=618 submitted=76 (8.13 amostras/task)` — o dobro das 4 transições por task |

### 6.3 O que mudou (`191aa95`, T-914-15 e T-914-16)

- **Núcleo puro sem DDS (`crates/benchmarks/src/instrument.rs`):** `StatusBusCounters`, `TaskEventBus` (partição exata
  `read = routed + no_subscriber + box_full + box_closed`; consumo conta apenas `consumed`), `classify_client_error`
  (mapeamento mutuamente exclusivo), `StreamTimingTracker` (isola tentativa vencedora por `seq_num / ATTEMPT_SEQ_STRIDE`,
  descartando parciais/finais superados e gravando `finished_at_ns` no evento terminal real), `resolve_arm_decider` (9
  braços de `available_arms()` + perfis canônicos `QoS_*`), `E2Observe` (`status`|`stream`, default `status`) e
  `E4Arrival` (`serialized`|`open`, default `serialized`).
- **Schema retrocompatível (`crates/benchmarks/src/metrics.rs`):** `INSTRUMENT_VERSION = 2` com `#[serde(default)]`
  (JSONL legado lê como `0`); `RequestStatus::{Ok, Error, Timeout, StreamEnded, DdsError, Rejected, Cancelled, NotRun}`;
  campos aditivos opcionais `qos_requested`, `qos_applied`, `qos_effective`, `arrival_lag_ms`, `queue_depth` e
  `terminal_retry_count`.
- **Inspeção real de QoS e pumps (`dds-dataspace`, `client`):** `DataSpace::tasks_writer_effective_qos()` lê a QoS
  efetiva diretamente do CycloneDDS (`get_qos()`); `DdsClientDds::internal_pump_counts()` expõe `(tasks_pumped,
  outputs_pumped)` dos dois leitores internos.
- **Defaults preservados (`driver.rs`, `main.rs`):** `--tasks-reader per-worker`, `--e2-observe status`,
  `--e4-arrival serialized`; E1, E2, E3, E5 e OP1–OP4 mantêm a QoS default de `Tasks` (`tprio=8`, `strength=10`), e o
  decisor de `--arm` atua somente em E4, preservando `STRENGTH_CLIENT = 10` e registrando explicitamente as limitações
  do CycloneDDS (`latency_budget` retorna `OUT_OF_MEMORY` em `dds_set_qos`; políticas estruturais são imutáveis após a
  criação e fixas em `Tasks` para matching RxO com os agentes).

### 6.4 Verde, validação e medição A/B em release (`t06_ab`)

**Gates sobre `191aa95` limpo** (`.63`, `evidence/t06/t06_runs`):
- `fmt` + `clippy -D warnings --all-targets`: 0 / 0 com `dds` (`c06_chk3`) e sem `dds` (`c06_chk3_nodds`).
- Testes sintéticos sem DDS (`grn_t06_unit`, `-p benchmarks`): **29 passaram, 0 falhas** (23 unitários + 6 em
  `tests/instrument_t06.rs`, cobrindo partição exata do bus, leitura direta, classificação mutuamente exclusiva, JSONL
  antigo, `StreamTimingTracker` com retry e resolução de todos os braços de E4).
- Suítes completas com DDS em série pela fila (`--features dds --no-fail-fast -- --test-threads=1`):
  `benchmarks` (`c06_benchmarks_dds`): **40 passaram, 0 falhas** (inclui 4 testes novos de loopback em `dds_loopback.rs`,
  domínios 224–227); `client` (`c06_client_dds`): **14 passaram, 0 falhas**.

**A/B em release na VM `.62`** (`t06_ab`, commit `191aa95`, `difflinhas=0`, domínio 231, seed 7, `NEEDED_ddsc=0`;
`evidence/t06/t06_ab`):

| Caso | Submetidas / OK | Erros / TO | `read` (`routed` + `no_sub`) | `consumed` | Pumps cliente (`Tasks` / `Out`) | CPU `dds-bench` / agente | RSS pico `dds-bench` / agente |
|---|---:|---:|---|---:|---|---|---|
| `e2_w64_per_worker_status` (12 s) | 3 008 / 3 008 | 0 / 0 | 1 266 078 (`0 + 0`, direto) | 1 266 078 | 19 853 / 15 040 | 14,10 s / 5,64 s | 126,6 MB / 124,5 MB |
| `e2_w64_shared_status` (12 s) | 3 008 / 3 008 | 0 / 0 | 19 834 (`12 026 + 7 808`) | 12 026 | 19 840 / 15 040 | **2,71 s** / 4,56 s | **61,4 MB** / 123,8 MB |
| `e2_w64_stream` (12 s) | 3 008 / 3 008 | 0 / 0 | 0 (`submit_stream`) | 0 | 19 840 / 15 040 | **7,52 s** / 4,44 s | **58,1 MB** / 123,4 MB |
| `e4_static_serialized` (8 s) | 24 / 24 | 0 / 0 | 140 (direto) | 140 | 140 / 120 | 0,11 s / 0,10 s | 7,7 MB / 12,9 MB |
| `e4_critical_open` (8 s, cap 16) | **145 / 145** | 0 / 0 | 837 (`580 + 257`) | 580 | 837 / 725 | 0,30 s / 0,35 s | 10,8 MB / 17,2 MB |
| `e5_streaming` (8 s) | 16 / 16 | 0 / 0 | 0 (`submit_stream`) | 0 | 95 / 80 | 0,53 s / 0,07 s | 7,3 MB / 12,6 MB |

Achados quantificados em `t06_ab`:
- **Custo do modo `per-worker` vs `shared`:** a 64 workers em release, `shared` corta o CPU do `dds-bench` em **80,8%**
  (`14,10 s` → `2,71 s`) e o pico de RSS em **51,5%** (`126,6 MB` → `61,4 MB`), mantendo a mesma vazão (3 008 tarefas).
  A leitura `19 834` bate 1:1 com o pump interno de `Tasks` (`19 840`) e particiona exatamente em `12 026` roteadas
  (`consumed = 12 026`) + `7 808` sem assinante (republicações pós-`unsubscribe`), com `box_full = 0` e `box_closed = 0`.
- **Custo do observador completo (`--e2-observe stream`):** observar todos os 5 chunks (`15 040` blocos) com validação de
  contiguidade e `is_final` custa `+4,81 s` de CPU no `dds-bench` sobre `shared+status` (`7,52 s` vs `2,71 s`), ainda
  46,7% mais barato que o `per-worker` histórico (`14,10 s`).
- **E4 real (`--arm` e `--e4-arrival open`):** `e4_static_serialized` aplicou `tprio=1` (`qos_effective` confirmou
  `tprio=1;strength=10`), e `e4_critical_open` aplicou `tprio=2` (`tprio=2;strength=10`, `qos_set_failures = 0`). No
  mesmo regime `MODERADA` (8 s), `--e4-arrival open` gerou **145** chegadas contra **24** no modo serializado (6,0×),
  com `arrival_lag_ms` e `queue_depth` registrados por linha e `open_loop_dropped = 0`.
- **E5 (`e5_streaming`):** `finished_at_ns - started_at_ns = 307,878 ms` contra `latency_ms = 307,877 ms`,
  `ttfc_ms = 104,155 ms`, `icl_mean_ms = 50,931 ms`, `n_chunks = 5`, `terminal_retry_count = 0`, `instrument_version = 2`.

### 6.5 Limites

- **Uma rodada por célula em `t06_ab`:** serve para validar os modos do instrumento e quantificar a ordem de grandeza;
  a comparação confirmatória (≥ 5 pares alternados) fica na matriz em release (T-914-22).
- **Políticas estruturais em E4:** `Tasks` é compartilhado com os agentes em `Reliable + TransientLocal + Exclusive`, de
  modo que apenas `transport_priority` muda a quente no writer de E4; mudanças estruturais exigiriam recriar tanto o
  writer quanto os readers compatíveis no mesmo domínio, o que fica registrado explicitamente em `qos_applied` e
  `qos_effective`.
- **Pumps internos do `DdsClientDds`:** mesmo em `--e2-observe status`, o `DdsClientDds` mantém os dois leitores
  internos (`Tasks` e `TaskOutput`) para suportar `submit()`/`submit_stream()`. Agora o volume drenado por ambos é
  contabilizado e exibido (`client_pumps`), mas eles continuam ativos no processo do `dds-bench`.

## 7. T07 — latência de confirmação do claim

### 7.1 Instrumentação monotônica (`b90e0dd`, T-914-17)

Em `crates/agent/src/{claim,dds}.rs`:
- `t_agent_queue_ns` passou a ser medido por relógio monotônico (`Instant::now()` antes do `write_task(ASSIGNED)` até a
  publicação de `RUNNING`), eliminando exposição a ajustes de wall clock/NTP.
- `ClaimPhaseTimings` separa explicitamente seis fases locais monotônicas: `slot_wait_ns` (fila até obter permit),
  `write_assigned_ns`, `confirm_delay_ns` (espera deliberada `AGENT_CONFIRM_DELAY_MS`), `readback_ns` (+
  `readback_polls`), `exec_start_ns` (confirmação → `RUNNING`) e `inference_ns`. Quando `AGENT_CLAIM_PHASES_LOG=1`
  (opt-in, zero custo sem a variável), o agente emite `target: "claim_phases"` com a contagem bruta `exec_seq` por
  `(task_id, retry_count)` **antes de qualquer deduplicação**.
- `AGENT_CLAIM_JITTER_MS` (opt-in, default `0`) injeta atraso determinístico controlado (`0..=max_ms`) antes do write de
  `ASSIGNED` para exercitar disputa assíncrona entre agentes.
- Testes em `crates/agent/tests/claim_phases.rs` (`.63`, `c07_chk3_nodds`/`c07_chk4` 0/0, `c07_claim_phases` 3/3 em
  2,24 s no domínio 223): 3 agentes disputando 18 tasks simultâneas com `CountingEngine` bruto: 18/18 inícios, 0
  duplicatas.

### 7.2 A/B em release (`t07_ab`, VM `.62`, `b90e0dd`, 33 execuções)

Build `--release` (`b_t07_rel`, `difflinhas=0`, `NEEDED_ddsc=0`, domínio 231, processos novos por rodada;
`evidence/t07/t07_ab/t07_ab/ANALISE_T07.txt`). Cinco triplas alternadas (`50/25/10`, `25/10/50`, `10/50/25`,
`50/10/25`, `25/50/10`) em cada condição de carga (6 s medidos, 64 workers, `shared`, `MockEngine` 5×50 ms), mais
queda abrupta do dono (`kill -9` no agente 1 com 3 agentes + orchestrator, 10 s medidos):

| Grupo / Condição | Delay (ms) | Rodadas | OK med | p50 med (ms) | p99 med (ms) | Dupes brutas (total) | `conf_dly` p50 (ms) | `non_delay` p50 (ms) | `infer` p50 (ms) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `a1` (1 agente × 64 slots) | 50 | 5 | 1 280 | 309,33 | 313,19 | **0** | 51,206 | **0,121** | 255,60 |
| `a1` (1 agente × 64 slots) | 25 | 5 | 1 344 | 284,32 | 288,41 | **0** | 26,198 | **0,116** | 255,63 |
| `a1` (1 agente × 64 slots) | 10 | 5 | 1 408 | 269,29 | 273,29 | **0** | 11,123 | **0,118** | 255,65 |
| `a3` (3 × 22 slots + jitter 15 ms) | 50 | 5 | 1 107 | 346,28 | 376,97 | **0** | 51,054 | **0,109** | 255,29 |
| `a3` (3 × 22 slots + jitter 15 ms) | 25 | 5 | 1 259 | 306,22 | 331,39 | **0** | 26,055 | **0,105** | 255,28 |
| `a3` (3 × 22 slots + jitter 15 ms) | 10 | 5 | 1 311 | 292,77 | 318,83 | **321** | 11,088 | **0,107** | 255,30 |
| `k9` (3 × 8 slots + orch + `kill -9`, jitter 10 ms) | 50 | 1 | 297 | 313,24 | 322,03 | **0** | 51,079 | **0,112** | 255,38 |
| `k9` (3 × 8 slots + orch + `kill -9`, jitter 10 ms) | 25 | 1 | 265 | 288,68 | 11 113,92 | **0** | 26,078 | **0,108** | 255,39 |
| `k9` (3 × 8 slots + orch + `kill -9`, jitter 10 ms) | 10 | 1 | 300 | 273,53 | 11 245,02 | **1** | 11,111 | **0,102** | 255,38 |

Todas as 33 rodadas fecharam com `0` erros e `0` timeouts (incluindo duas rodadas `a1` com cauda alta preservadas sem
exclusão: `a1_r1_d10` p99 3 607 ms e `a1_r2_d50` p99 2 167 ms). Os p99 de ~11 s em `k9_d25`/`k9_d10` correspondem às
tasks recuperadas pelo reaper do orchestrator após o `kill -9` do dono e a expiração do lease DDSI de 10 s.

### 7.3 Achados e decisão

1. **Custo real do DDS no claim:** as fases locais fora da espera deliberada (`write_assigned` ~30–39 µs + `readback`
   ~35–56 µs + `exec_start` ~22–28 µs) somam **0,105–0,121 ms** (~110 µs). A mediana histórica de 51 ms em
   `t_agent_queue_ns` é 99,8% a espera deliberada de 50 ms.
2. **Fronteira de segurança sob disputa assíncrona:** com atraso variável controlado de 15 ms entre 3 agentes (`a3`),
   reduzir `AGENT_CONFIRM_DELAY_MS` para **10 ms** causou **321 execuções duplicadas brutas** (`71, 47, 74, 63, 66` nas
   5 rodadas, ~4% das tentativas executadas por dois agentes antes de qualquer deduplicação) e **1 duplicata** em
   `k9_d10` (jitter 10 ms). Quando a janela de confirmação fica menor ou igual à diferença de chegada entre dois claims
   concorrentes, o primeiro agente confirma a si mesmo antes de o write do rival (com maior strength) chegar ao RHC.
3. **Decisão:** **manter `AGENT_CONFIRM_DELAY_MS = 50 ms` como default.** Embora `25 ms` tenha zerado duplicatas sob
   jitter local de 15 ms (reduzindo p50 em ~11,6% em `a3` e ~8,1% em `a1`), ele oferece margem estreita para picos de
   rede/scheduler em LAN multi-host, onde o precipício comprovado em `10 ms` se manifestaria. O parâmetro permanece
   configurável via variável de ambiente para cenários com skew estritamente limitado.

## 8. T08 — QoS do `llm-gateway` com provedor simulado

### 8.1 Tópicos e QoS reais verificados

Auditoria em `crates/dds-dataspace/src/qos.rs`, `crates/llm-gateway/src/dds.rs` e
`crates/agent/src/engine_dds_cloud.rs`:
- **`LLM.CloudRequest`** e **`LLM.CloudError`** (keyless, instância única): usam `profiles::llm()` —
  `Reliable(10 s)`, `TransientLocal`, `KeepLast(10)`, `ResourceLimits(10, 1, 10)`, sem `DurabilityService` explícito
  (default CycloneDDS `KeepLast(1)` para late joiners).
- **`LLM.CloudResult`** (keyless, streaming): usa `profiles::llm_result()` — `Reliable(10 s)`, `TransientLocal`,
  `KeepLast(256)`, `ResourceLimits(256, 1, 256)`, `DurabilityService(KeepLast 256, 256/1/256)`.

### 8.2 Medições com DDS real e servidor HTTP loopback (`c08_qos_burst`, `1c2c943`, VM `.63`)

Teste em `crates/llm-gateway/tests/qos_burst_dds.rs` (domínios 216–220, zero chamadas pagas; `OpenRouterCloudProvider`
real apontado para `127.0.0.1:0`, cache desligado com `temperature=0.1`; evidência em `evidence/t08/t08_runs`).
Gates: `c08_chk_nodds` e `c08_chk2` (`fmt` + `clippy` 0/0), `c08_qos_burst` 2/2, `c08_engine_overhead` 1/1 (`0` perdas
no `DdsEngine` legado até concorrência 16 nessa corrida).

**1. `LlmGatewayDds` real sob `profiles::llm()` atual (`KeepLast(10)`):**

| Rajada | Enviadas | Hits HTTP | Respostas OK | Erros | Perdidas (silenciosas) | VmRSS (kB) |
|---:|---:|---:|---:|---:|---:|---:|
| 10 | 10 | 10 | 10 | 0 | **0** | 13 784 |
| 32 | 32 | 10 | 10 | 0 | **22** | 13 976 |
| 64 | 64 | 21 | 21 | 0 | **43** | 14 444 |
| 128 | 128 | 57 | 57 | 0 | **71** | 15 792 |

**2. Varredura controlada recriando entidades DDS por política imutável (leitor rápido, atrasado 200 ms e ingresso
tardio de 16 pedidos já consumidos):**

| Candidato (`LLM.CloudRequest`) | Modo | Rajada 10 | Rajada 32 | Rajada 64 | Rajada 128 | Replay tardio (/16) | VmRSS pico (kB) |
|---|---|---:|---:|---:|---:|---:|---:|
| `atual_kl10_tl` (`KeepLast 10`, `TransientLocal`) | `fast` | 10/10 | **10/32** | **10/64** | **10/128** | — | 15 888 |
| `atual_kl10_tl` | `delayed_200ms` | 10/10 | **10/32** | **10/64** | **10/128** | **1 / 16** | 15 972 |
| `cand_kl64_volatile` (`KeepLast 64`, `Volatile`) | `fast` | 10/10 | 32/32 | 64/64 | **64/128** | — | 17 856 |
| `cand_kl64_volatile` | `delayed_200ms` | 10/10 | 32/32 | 64/64 | **64/128** | **0 / 16** | 18 776 |
| `cand_kl128_volatile` (`KeepLast 128`, `Volatile`) | `fast` | 10/10 | 32/32 | 64/64 | **128/128** | — | 20 652 |
| `cand_kl128_volatile` | `delayed_200ms` | 10/10 | 32/32 | 64/64 | **128/128** | **0 / 16** | 21 696 |
| `cand_kl128_tl_ds128` (`KeepLast 128`, `TransientLocal` + `DS 128`) | `fast` / `delayed_200ms` | 10/10 | 32/32 | 64/64 | **128/128** | **16 / 16** | 22 840 |

Em todas as células entregues, `http_hits == req_rx == res_ok` e `errs == 0`.

### 8.3 Menor configuração proposta (sem alterar `qos.rs` silenciosamente)

1. **`LLM.CloudRequest`:** **`Reliable(10 s) + Volatile + KeepLast(128) + ResourceLimits(128, 1, 128)`** — menor
   configuração medida que sustenta rajadas até 128 tanto em leitor rápido quanto sob atraso de 200 ms sem perda
   silenciosa (`128/128`) e com **`0` replay em ingresso tardio** (evitando reexecução paga de chamadas cloud ao
   reiniciar o `llm-gateway`, ao contrário de `TransientLocal + DurabilityService(128)` que reenviou `16/16` e de
   `atual_kl10_tl` que reenviou `1/16`). Para cargas estritamente limitadas a ≤ 64 requisições em rajada, `KeepLast(64)
   + Volatile` é suficiente.
2. **`LLM.CloudError`:** acompanhar `KeepLast(128) + ResourceLimits(128, 1, 128)` para que uma rajada de 128 erros
   (política negada ou 429) não descarte notificações.
3. **`LLM.CloudResult`:** manter `profiles::llm_result()` (`KeepLast(256) + TransientLocal + DurabilityService(256)`),
   que entregou 100% das respostas em todas as rajadas.
4. **Custo de memória:** ~2,9 MB adicionais de VmRSS no pico com 128 requisições simultâneas sobre `cand_kl64_volatile`
   (incluindo conexões HTTP). Como trocar `Durability` de `TransientLocal` para `Volatile` afeta o matching RxO entre
   `agent` e `llm-gateway`, `crates/dds-dataspace/src/qos.rs` foi mantido inalterado nesta entrega conforme `spec.md`
   (§Não-objetivos) até adoção em lockstep nos dois lados.

## 9. T09 — biblioteca `cyclonedds-rust` (`edf3751`, `3.1.3`/`1.2.3`) e integração

### 9.1 Dois ensaios separados (`t09_lib`, VM `.63`, `evidence/t09/t09_lib`)

1. **Ensaio reprodutível (checkout canônico `ws-dev` em `3cbb1ec`, `=3.1.2` / `=1.2.2` do registry):**
   - `cargo test --locked -p dds-contract --test t809_reproducibility`: **3 passaram, 0 falhas** (`repro_t809`).
   - `cargo tree --locked -i cyclonedds` / `cyclonedds-rust-sys`: ambos no crates.io (`v3.1.2` / `v1.2.2`).
2. **Ensaio experimental (cópia descartável `ws-t09-exp`, removida ao final; `ws-dev` intocado):**
   - `Cargo.toml` atualizado para `=3.1.3`/`=1.2.3` com `[patch.crates-io]` nos 5 crates apontando para `<HOME>/dds-e2-2026-12-21/lib` (`edf3751`) + aplicação de `p1_7_loan_last.patch` (`Loan::last()` em `read_task_mesh`/`read_tool_call_mesh`) e teste adicional de falha de conversão em `clone_out`.
   - **Origem efetiva comprovada por três fontes independentes** (`exp_tree.txt`, `exp_metadata.txt`, `exp_mesh_last.log`):
     - `cyclonedds=3.1.3`, `cyclonedds-build=3.1.3`, `cyclonedds-derive=3.1.3`, `cyclonedds-rust-sys=1.2.3`,
       `cyclonedds-src=1.0.3` — todos com `source=None`, `manifest=<HOME>/dds-e2-2026-12-21/lib/...` e linhas
       `Compiling <crate> v... (<HOME>/dds-e2-2026-12-21/lib/...)` no log de build.
   - **Incompatibilidade de `t809` registrada honestamente (não mascarada):** `exp_t809_expected_fail` → **2 passaram,
     1 falhou** (`candidate_dependencies_use_exact_crates_io_versions`: `workspace must pin exact cyclonedds crates.io
     version`).
   - **Validação de `Loan::last()` e regressão na integração:** `exp_mesh_last` **3/0** (versão mais recente, releitura
     repetida, falha de conversão em `clone_out` com contagem `1` e devolução do loan), `exp_dataspace_lib` **42/0/1**,
     `exp_writer_pool` **19/0/0**, `exp_shared_waitset` **10/0/0**.

### 9.2 Gates do CI da biblioteca e sanitizers (`edf3751`, `.63` e `.64`)

| Gate / Comando | VM | Resultado | Contagens / Observações |
|---|---|---|---|
| `cargo fmt --all -- --check` | `.63` | `rc=0` | — |
| `bash scripts/ci/check-unsafe-contracts.sh` | `.63` | `rc=0` | todos os contratos `SAFETY` íntegros |
| `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings -A missing_docs` | `.63` | `rc=0` | 0 avisos |
| `cargo test --workspace --all-features --locked --no-fail-fast -- --test-threads=1` | `.63` | `rc=0` | **679 passaram, 0 falhas, 4 ignorados** (inclui `loan_last` 3/0: vazio, dispose, 3 amostras com 1 clone; `error::tests` 10/0: `is_transient()` sem `OutOfMemory` e `retry_while`) |
| `cargo check --locked -p cyclonedds --no-default-features --features no_std` | `.63` | `rc=0` | `no_std` íntegro |
| `cargo check --locked -p cyclonedds --features security` / `--no-default-features --features async` | `.63` | `rc=0` / `rc=0` | alternância de features íntegra |
| `cargo +1.85.0 check --workspace --locked` (MSRV declarada) | `.63` | `rc=0` | MSRV 1.85.0 preservada |
| `cargo test --doc --workspace --all-features --locked` | `.63` | `rc=101` | `cyclonedds` **20/0/1**, `cyclonedds-build` 0/0/2; **1 falha em código gerado pelo `bindgen`** (`cyclonedds-rust-sys` `bindings.rs:8597`, comentário C `dds_loaned_sample_t *ls = ...` tratado como doctest Rust) |
| `cargo +nightly miri test -p cyclonedds --lib -- error::tests` | `.64` | `rc=0` | **10 passaram, 0 falhas** (sem UB em `is_transient`/`retry_while`) |
| `RUSTFLAGS="-Zsanitizer=address" ASAN_OPTIONS="detect_leaks=0" cargo +nightly test ... -p cyclonedds --test loan_last` | `.64` | `rc=0` | **3 passaram, 0 falhas** (devolução de `Loan` e FFI sem erro de memória) |

### 9.3 Dependência de publicação e entregável

A biblioteca `cyclonedds-rust` (`edf3751`, `3.1.3`/`1.2.3`) **não foi publicada** (ato exclusivo do autor, após decisão
entre `3.1.3` e `3.2.0` pela mudança de `is_transient()` em `OutOfMemory`, na ordem `cyclonedds-src` →
`cyclonedds-derive` → `cyclonedds-build` → `cyclonedds-rust-sys` → `cyclonedds`). O patch de integração testado
(`p1_7_loan_last.patch`) está versionado em `evidence/t09/p1_7_loan_last.patch`, pronto para aplicação assim que a
nova versão estiver no crates.io.

## 10. T10 — otimizações orientadas por perfil (`993c269` vs `72e04e3`)

### 10.1 Perfil base e candidato (`t10_base`, `t10_cand`, `t10_distinct`, VM `.62`, release)

Medições na mesma VM (`.62`, `--release`, `CYCLONEDDS_STATIC=1`, alvo `target/bench`; evidência em `evidence/t10/`).
Baseline `t10_ctrl` salva sobre `ws` (`993c269`) com Criterion (`--save-baseline t10_ctrl`); comparada primeiro contra
`2e50e9f` (`t10_base`) e depois contra `72e04e3` (`t10_cand`):

| Benchmark | `993c269` (`t10_ctrl`) | `2e50e9f` (`t10_base`) | `72e04e3` (`t10_cand`) | Δ final vs `993c269` |
|---|---:|---:|---:|---:|
| `push_output / stream_chunks / 64` | 34,82 µs | 32,39 µs (−7,9%) | **31,41 µs** | **−9,65%** (p < 0,05) |
| `push_output / stream_chunks / 512` | 314,05 µs | 272,89 µs (−13,6%) | **266,88 µs** | **−16,60%** (p < 0,05) |
| `push_output / stream_chunks / 2048` (2 048 blocos de **1 ID**) | 1,267 ms | 1,122 ms (−11,8%) | **1,090 ms** | **−13,84%** (p < 0,05) |
| `upsert_and_read_task` (500 IDs) | 262,18 ns | 240,54 ns (−8,7%) | **243,63 ns** | **−6,90%** (p < 0,05) |
| `2048_distinct_tasks_and_outputs` (**2 048 IDs distintos**) | — (novo) | — | **4,595 ms** (`t10_distinct`) | 4,2× o custo de 1 ID |
| `cache_hasher` (`ahash` insert / lookup, 10k chaves) | 1,961 ms / 420,1 µs | 1,927 ms / 428,6 µs | inalterado | `ahash` mantido |
| `write_loan` (`write_output_loan`, DDS dom 63) | 5,229 µs | 4,944 µs (−4,9%) | inalterado | **−4,93%** |
| DHAT (`dhat_cache_profile`, 2 048 chunks + 200 tasks) | 727 961 B / 9 233 bl. | 727 153 B / 9 232 bl. | **727 681 B / 9 232 bl.** | neutro (`At t-end: 1 112 B`) |

### 10.2 Alterações mantidas vs descartadas

- **Mantidas (`72e04e3`):**
  1. Extração de `#[cold] #[inline(never)] fn upsert_task_new` em `crates/dds-dataspace/src/cache.rs`, isolando o
     caminho de chave nova e evicção sob pressão do caminho quente (`get_mut`), para estabilidade de inlining sob LTO.
  2. Busca única (`get_mut` antes de `accepts_key` + `entry`) e eliminação de `.clone()` desnecessário nos updates de
     `upsert_agent`, `upsert_system_metric` e `upsert_server_status`.
  3. Benchmark explícito `topic_caches_2048_distinct_tasks_and_outputs` em
     `crates/dds-dataspace/benches/cache_hotpath.rs`, separando 2 048 tarefas distintas (`4,595 ms`, ~2,24 µs/task) de
     2 048 blocos de um único ID (`1,090 ms`, ~532 ns/bloco).
  4. Nenhuma alteração introduziu `unsafe`, novo hasher, lock global ou mudança na FFI; `c10_chk` (`clippy -D warnings`
     0) e `c10_unit` (`dds-dataspace --lib` 40/0/1) verdes na `.63`.
- **Descartadas:**
  1. **Recusar terminais (`DONE`/`FAILED`) ausentes no cache sob pressão no cliente:** descartada por segurança — se o
     cliente perder os estados intermediários (`PENDING`/`ASSIGNED`/`RUNNING`) ou assinar tarde, o terminal é a única
     amostra observada e não pode ser descartado.
  2. **Troca de hasher ou reescrita de FFI:** descartadas por ausência de evidência de gargalo (DHAT e Criterion mostram
     `ahash` e `write_loan` já estáveis e rápidos).

## 11. Testes finais no código entregue (T-914-21)

Todos os testes finais do workspace rodaram sobre o commit limpo **`9dde636`** (`difflinhas=0`, `CYCLONEDDS_STATIC=1`,
`rustc 1.95.0`, nightly `1.103.0-nightly (1e69bab43 2026-12-19)` nos sanitizers/Miri), pela fila única `lan_coord.py`.
Evidências empacotadas em `evidence/t11_final/{final_61,final_63,final_64_nodds,final_64_asan}/` e `evidence/t09/`
(biblioteca `edf3751` e integração experimental).

### 11.1 Matriz consolidada por VM

| VM | Escopo / Árvore | Comando | `rc` | Aprov. | Falhos | Ignor. | Bloq. | Observações / Evidência |
|---|---|---|---:|---:|---:|---:|---:|---|
| `.61` | Oficial (`9dde636`, `=3.1.2`) | `cargo fmt --all -- --check` | 0 | — | 0 | 0 | 0 | 2 s (`final_61/01_fmt_log.txt`) |
| `.61` | Oficial (`9dde636`, `=3.1.2`) | `cargo test --locked -p dds-contract --test t809_reproducibility` | 0 | 3 | 0 | 0 | 0 | 12 s (`final_61/02_t809_log.txt`) |
| `.61` | Oficial (`9dde636`, `=3.1.2`) | `cargo test --locked -p dds-dataspace --features dds --test writer_pool -- --test-threads=1` | 0 | 19 | 0 | 0 | 0 | 100 s (`final_61/03_wpool_log.txt`) |
| `.61` | Oficial (`9dde636`, `=3.1.2`) | `cargo test --locked -p dds-dataspace --features dds --test shared_waitset -- --test-threads=1` | 0 | 10 | 0 | 0 | 0 | 15 s (`final_61/04_waitset_log.txt`) |
| `.61` | Oficial (`9dde636`, `=3.1.2`) | `cargo test --locked -p agent --features dds --test output_ghost_final -- --test-threads=1` | 0 | 2 | 0 | 0 | 0 | 36 s (`final_61/05_ghost_log.txt`) |
| `.61` | Oficial (`9dde636`, `=3.1.2`) | `bash tools/ws_clippy.sh` | 0 | — | 0 | 0 | 0 | 450 s; **`WS_CLIPPY_FAIL=0`**, **`WS_CLIPPY_ENV_BLOCKED=0`** (`final_61/06_ws_clippy_log.txt`) |
| `.61` | Oficial (`9dde636`, `=3.1.2`) | `bash tools/ws_test.sh` | 0 | **1 754** | 0 | 2 | 0 | 1 538 s (326 blocos); **`WS_TEST_FAIL=0`**, **`WS_TEST_ENV_BLOCKED=0`** (`final_61/07_ws_test_log.txt`) |
| `.63` | Oficial (`9dde636`, `=3.1.2`) | 7 suítes novas da fase 914 (`cache_admission_dds`, `output_cache_flow`, `reaper`, `claim_phases`, `instrument_t06`, `dds_loopback`, `qos_burst_dds`) | 0 | **28** | 0 | 0 | 0 | 2+1+6+3+6+8+2 (`final_63/01_*..07_*_log.txt`) |
| `.63` | Oficial (`9dde636`, `=3.1.2`) | `cargo check --locked -p <crate> --all-targets --features security` (5 crates afetadas) | 0 | 5/5 | 0 | 0 | 0 | `dds-contract`, `dds-dataspace`, `agent`, `orchestrator`, `llm-gateway` (`final_63/08_sec_*`) |
| `.63` | Lib (`edf3751`, `3.1.3`) | Gates CI da lib (`fmt`, `check-unsafe-contracts.sh`, `clippy --all-features`, `test --workspace --all-features`, `no_std`, `security`, `async`, MSRV `1.85.0`) | 0 | **679** | 0 | 4 | 0 | `evidence/t09/t09_lib`; `doctests` `rc=101` (20/0/1 em `cyclonedds`, 1 falha em comentário C gerado pelo `bindgen` em `cyclonedds-rust-sys`) |
| `.63` | Experimental (`[patch]` `3.1.3`) | `mesh_last`, `dds-dataspace --lib`, `writer_pool`, `shared_waitset`, `t809` | 0 / 101* | 74 (+2) | 0 (+1*) | 1 | 0 | Origem local comprovada por `cargo tree`+`metadata`+build log; `*t809` falha esperada (2/1) registrada sem mascarar (`evidence/t09/`) |
| `.64` | Oficial (`9dde636`, sem DDS) | `bash tools/ws_tsan.sh` | 0 | **706** | 0 | 0 | 0 | 1 129 s; **`WS_TSAN_OK=23`**, **`WS_TSAN_RACE=0`**, **`WS_TSAN_FAIL=0`**, **`WS_TSAN_RELATORIOS=0`** (`final_64_nodds/01_ws_tsan_log.txt`) |
| `.64` | Oficial (`9dde636`, Rust puro) | `cargo +nightly miri test` (`instrument_t06`, `state_machine`, `claim::tests`) | 0 | **31** | 0 | 0 | 0 | 6+21+4, `MIRIFLAGS=-Zmiri-disable-isolation` (`final_64_nodds/02..04_miri_*`) |
| `.64` | Oficial (`9dde636`, Rust puro) | `cargo +nightly miri test -p dds-dataspace --lib -- budget_tests` | 1 | 0 | 0 | 0 | 1 | Bloqueado por dependência upstream: `parking_lot_core 0.9.12` (`linux.rs:112`, `SYS_futex` variádico recebe `&Atomic<i32>` vs `*mut u32` no Miri nightly); 0 UB no código do projeto; coberto por `ws_tsan` (0 corridas) |
| `.64` | Oficial (`9dde636`, DDS estático) | ASan estático (`-Zsanitizer=address`, `detect_leaks=0`, **0 novas supressões**) em `writer_pool`, `shared_waitset`, `cache_admission_dds`, `output_ghost_final` | 0 | **33** | 0 | 0 | 0 | 19+10+2+2 em 306 s (`final_64_asan/01..04_asan_*`) |
| `.64` | Lib (`edf3751`, `3.1.3`) | Miri `error::tests` + ASan estático `loan_last` | 0 | **13** | 0 | 0 | 0 | 10+3 (`evidence/t09/t09_san`) |

*Nota sobre não executados:* `tokio-console`, `heaptrack`, `iai-callgrind`, `Loom` e fuzzing não compõem os gates desta fase (já documentados em `CODE_REVIEW_RUST_2026-12-18.md` §10.4; substituídos por Criterion+DHAT, `/proc` RSS/CPU, TSan 23/23, ASan estático e Miri).

## 12. Matriz de medição em release (T-914-22) e conclusão

Todas as medições abaixo rodaram em **`--release`** com ligação estática comprovada (`NEEDED_ddsc=0` em todos os binários no manifest: `agent` `4209464b…`, `dds-bench` `4aee9e5e…`, `orchestrator` `cc02c7d6…`, controle `993c269` `agent` `a90ff728…`/`dds-bench` `2626f231…`, e na `.63` `studio-noded` `f9292218…`/`probe` `1a619b31…`), domínio `231`, fila única `lan_coord.py`, nenhuma execução lenta descartada. Evidências em `evidence/t12_matrix/`.

### 12.1 A/B principal em release (`.62`, 12 s, `shared`, 5 pares alternados, mesmo instrumento `dds-bench` v2)

População das latências: requisições `ok` fora do aquecimento (`!warmup`). Vazão útil = `ok_total / wall_s` (janela de envio + dreno).

| Nível | Variante | `ok` / `timeout` (mediana; faixa) | Vazão útil (`/s`, med. [faixa]) | `p50` (ms) | `p99` (ms) | CPU total/ok (ms) | RSS pico agente / bench (MB) | Veredito (`PREREG` §3.2) |
|---|---|---|---:|---:|---:|---:|---:|---|
| `16 w` | Controle (`993c269`) | 752 / 0 | 51,60 [51,55–51,62] | 308,07 | 311,39 | 3,10 [2,90–3,16] | 39,9 / 23,2 | — (`ctrl_full`: 51,5/s, p99 310,9) |
| `16 w` | Entregue (`9dde636`) | 752 / 0 | 51,57 [49,86–51,66] | 308,04 | 311,68 | 2,95 [2,89–3,14] | 40,0 / 23,3 | **Empate técnico** (Δ CPU −4,8% 4/5 neg., dentro do span ctrl 0,27 ms) |
| `64 w` | Controle (`993c269`) | 2 048 / **64** | 50,56 [50,52–51,08] | 309,34 | 312,76 | 3,17 [3,06–3,41] | 109,1 / 51,8 | — (`ctrl_full`: 51,1/s, 64 to) |
| `64 w` | Entregue (`9dde636`) | **3 008 / 0** | **199,59** [198,92–199,67] | 309,40 | 313,23 | **2,19** [2,15–2,39] | 121,3 / 60,2 | **Ganho claro** (+294,8% vazão, 5/5; −30,9% CPU/ok, 5/5; sem regressão de p99; +12 MB RSS por completar +47% tarefas) |
| `128 w` | Controle (`993c269`) | 2 048 / **128** | 57,89 [57,77–58,32] | 309,93 | 313,97 | 2,45 [2,34–2,66] | 111,0 / 53,1 | — (`ctrl_full`: 55,2/s, 128 to, p99 671,3) |
| `128 w` | Entregue (`9dde636`) | **5 890 / 0** [5 513–6 016] | **390,67** [364,59–399,40] | 310,25 | **426,09** [314,0–1 248,0] | **1,77** [1,68–1,80] | 198,8 / 96,4 | **Barreira removida (+574,8% vazão, 0 timeouts, 5/5)**, mas com **ressalva de cauda (`p99` > 10% sobre ctrl em r3–r5)** e RSS proporcional a ~3× mais instâncias publicadas |

*Nota sobre `w=128`:* no controle `993c269`, o sistema travava em `t = 5 s` ao atingir 2 048 tarefas (e o `ctrl_full` registrou `p99 = 671,3 ms`); no entregue `9dde636`, os 128 workers sustentaram ~400 tasks/s por toda a janela de 15 s em 8 vCPUs (gerando picos pontuais de agendamento em r3 `1 248 ms`, r4 `535,7 ms` e r5 `426,1 ms`, enquanto r1 `314,4 ms` e r2 `314,0 ms` ficaram colados ao piso; todas as rodadas preservadas sem exclusão).

### 12.2 Sustentado em release (`.62`, `shared`, 95 s medidos, ≥ 10 000 IDs distintos por nível)

| Nível | Total / IDs distintos / `ok` / falhas | Parede / Vazão | `p50` / `p95` / `p99` (ms) | Progresso 10 s (`w0..w11`) | RSS agente `t30 → t90` (pico) | RSS bench `t30 → t90` (pico) | Meta `PREREG` §2 |
|---|---|---:|---:|---|---|---|--|
| `64 w` | 23 614 / **23 614** / 23 614 / **0** | 115,24 s / **204,9/s** | 309,2 / 311,8 / **313,1** | 2 048–2 112 / janela (100%) | `253,0 → 745,4 MB` (**+492,4 MB / +194,6%**, pico 936,6 MB) | `113,2 → 311,2 MB` (**+198,0 MB / +174,9%**, pico 392,1 MB) | Progresso **PASS** · RSS **FAIL** |
| `128 w` | 47 074 / **47 074** / 47 074 / **0** | 116,24 s / **405,0/s** | 309,9 / 312,9 / **321,3** | 4 096–4 224 / janela (100%) | `408,5 → 1 185,6 MB` (**+777,1 MB / +190,2%**, pico 1 494,3 MB) | `190,9 → 534,9 MB` (**+344,1 MB / +180,3%**, pico 783,4 MB) | Progresso **PASS** · RSS **FAIL** |

**Diagnóstico comprovado da reprovação no critério de estabilização de RSS (`< 20%` e `< 200 MB` entre 30 s e 90 s):**
A telemetria `DDS_CACHE_STATS_EVERY_MS=10000` em `sust_w64_d95/agent.log` prova que os caches em Rust ficaram **100% limitados e constantes** ao longo de toda a corrida (`tasks_len=2048`, `tasks_rejected=0`, `tasks_evicted=1 920 → 20 644`, `outputs_len=0`, `output_bytes=0`), enquanto o RSS do processo cresceu de forma estritamente linear a **`+81,5 MB / 10 s` (~40,3 kB por tarefa concluída)** no agente e **`+33,2 MB / 10 s` (~16,0 kB por tarefa)** no `dds-bench`. A causa raiz está na camada C do CycloneDDS (`crates/dds-dataspace/src/qos.rs:29-85`): os tópicos chaveados `Tasks` (`Durability::TransientLocal`, `History::KeepLast(50)` por instância) e `TaskOutput` (`Durability::TransientLocal`, `History::KeepLast(64)` por chave `(task_id, seq_num)`, 5 instâncias por tarefa) **não chamam `dispose`/`unregister_instance` nem impõem `ResourceLimits.max_instances`** — logo o Writer History Cache (WHC) e o RHC nativos do CycloneDDS retêm todas as instâncias chaveadas criadas durante a vida do processo (235 370 instâncias de `TaskOutput` + 47 074 de `Tasks` em `sust_w128_d95`). Alterar QoS estrutural ou semântica de `TransientLocal` está fora do escopo congelado desta fase (`spec.md` §Não-objetivos) e fica registrado como **achado bloqueante para processos de longa duração (> 20k–50k tarefas sem reinício)**.

### 12.3 Sobrecarga e falha em release (`.62`, domínio `231`, `shared`)

| Cenário | Configuração | Desfechos (mutuamente exclusivos) | Verificação / Achado |
|---|---|---|---|
| Recusa controlada (`ov_cap_reject`) | `DDS_MAX_TASKS_IN_CACHE=16`, 64w, 6 s, timeout 5 s | `384 ok`, `96 timeout` (480 IDs) | Contabilidade 1:1 exata: `tasks_len=16`, `tasks_evicted=368`, **`tasks_rejected=96`** (`rejections_by_kind=Tasks=96`), 0 tarefas ativas evictadas |
| Leitor lento (`ov_slow_reader`) | 16w, 18 s; `SIGSTOP` no `dds-bench` em `t=5 s` por 10 s → `SIGCONT` | **`624 ok`, `0 timeout`, `0 erro`** (21,89 s) | Recuperação integral após pausa de 10 s do leitor sem travamento nem perda silenciosa |
| Prazo vencido (`ov_deadline_expired`) | Sem agente, `orchestrator` ativo, 4w, 4 s, timeout 3 s | `8 timeout` (8 IDs) | Orquestrador expirou **8/8** tarefas `PENDING` com `DEADLINE_EXCEEDED` (e `reaper` em `final_63` comprova entrega `FAILED(DEADLINE_EXCEEDED)` ao cliente quando prazo do cliente > deadline da task) |
| Dono interrompido (`ov_kill9_restart`) | `orchestrator` + `ov-k9-a1` (16 slots), `kill -9` em `t=4 s`, sobe `ov-k9-a2` em `t=5 s` | `325 ok`, `9 timeout` (334 IDs); `39` reatribuições do reaper | **Achado crítico ligado ao WHC `TransientLocal`:** ao morrer `ov-k9-a1`, suas 192 amostras `DONE` sumiram da malha, mas o writer `TransientLocal` do cliente manteve os 192 `PENDING` históricos vivos; quando `ov-k9-a2` entrou, o CycloneDDS entregou todos os 192 `PENDING` antigos, gerando **192 reexecuções zumbi** (`ov-k9-a1: 192`, `ov-k9-a2: 334`, `same_attempt_dups=192`) e atrasando 9 tarefas vivas até o timeout |
| Ack final de 1 ms (`ov_ack_1ms`) | `AGENT_FINAL_WRITE_ACK_TIMEOUT_MS=1`, 16w, `--e2-observe stream`, 6 s | `384 ok`, `0 timeout`, `0 erro` (7,45 s) | Em `--release` loopback local, o `dds_write` do final completa em < 1 ms (sem estourar o ack); o caminho de cancelamento forçado (1 ms estourado → `FAILED` com `0` chunk final na malha) é comprovado em `output_ghost_final` (2/0 em `.61` e sob ASan em `.64`) |

### 12.4 Repouso e retomada do Studio em release (`.63`, `9dde636`, 30 s estabilização + 3×60 s)

| Condição | CPU nas 3 janelas de 60 s | Trocas de contexto (`/s`) | Wakeups / Pausas / Restarts | 1ª entrega pós-repouso | Desligamento | Meta `PREREG` §2 |
|---|---|---:|---:|---:|---:|---|
| `studio-noded` sem DDS | **0,000% · 0,000% · 0,000%** | 0,0 · 0,0 · 0,0 | — | — | **3 ms** (SIGTERM) | **PASS** |
| `studio-noded` com DDS (0 streams) | **0,000% · 0,000% · 0,000%** | **1,5 · 1,4 · 1,5** | — | — | **4 ms** (SIGTERM) | **PASS** (< 1%) |
| Sonda `SharedWaitSet` `vazio` (0 streams) | **0,000% · 0,000% · 0,000%** | 0,5 · 0,5 · 0,5 | **0 / 0 / 0** | **103–146 µs** | **32–56 µs** | **PASS** (< 1%) |
| Sonda `SharedWaitSet` `ocioso` (1 stream) | **0,000% · 0,000% · 0,000%** | 0,5 · 0,5 · 0,5 | **0 / 0 / 0** | **96–146 µs** | **20–73 µs** | **PASS** (< 3%) |

Comparado ao estado de referência (`.61`, `studio-noded` de outubro em `63%` de um núcleo; branch pré-T05 em `9%`–`11,7%` e ~1 760 ctxt/s), o `studio-noded` entregue em `--release` opera em **`0,000%` de CPU** e `1,5` troca/s.

### 12.5 Decisão fundamentada sobre os experimentos da dissertação e reversão

- **O que pode prosseguir imediatamente (com o código entregue `9dde636`, `=3.1.2`):**
  - **EXP0, EXP1, EXP2 (E1/E2/E4/E5) e campanhas curtas/médias (< 10 000 tarefas por vida de processo, ~10–60 s por run independente com reinício de processos entre runs):** **LIBERADOS.** A barreira de 2 048 foi eliminada, os 1 754 testes do workspace + 23/23 TSan + 33/0 ASan estático estão verdes, `dds-bench` v2 mede sem dupla contagem, E4 aplica QoS real no writer com registro efetivo, `SharedWaitSet` zerou CPU ociosa (`0,000%`), e não há final fantasma nem perda silenciosa sob carga normal admitida (`0` timeouts em 3 008–47 074 tarefas).
- **O que exige correção prévia ou mitigação explícita antes de rodar:**
  1. **Campanhas de longa duração sem reinício de processo (> 20 000 tarefas no mesmo `agent`/`client`) e experimentos de `kill -9` + ingresso de novo agente (EXP3/failover com cliente contínuo):** **COM RESSALVA / BLOQUEADO PARA LONG-RUN CONTÍNUO** até implementar ciclo de vida de instâncias DDS (`dispose` + `unregister_instance` após confirmação terminal / TTL, ou revisão de `Durability`/`ResourceLimits` em `qos.rs` em lockstep com Python). Sem isso, o WHC `TransientLocal` cresce linearmente (~40 kB/task no agente, ~16 kB/task no cliente) e reenvia `PENDING` históricos quando um agente novo entra após a morte do anterior.
  2. **Rajadas de inferência > 10 simultâneas no `llm-gateway`:** aplicar a proposta da T08 (`KeepLast(128) + ResourceLimits(128,1,128) + Volatile` em `profiles::llm()`) em lockstep antes de campanhas cloud/gateway com rajada > 10.
  3. **Upgrade para `cyclonedds-rust` `3.1.3`/`3.2.0` + `p1_7_loan_last.patch`:** aguarda publicação manual pelo autor no crates.io (`cyclonedds-src` → `cyclonedds-derive` → `cyclonedds-build` → `cyclonedds-rust-sys` → `cyclonedds`).
- **Instruções de reversão:** nenhuma tarefa alterou IDL, esquema XCDR ou migração de banco. Qualquer correção individual é reversível via `git revert <commit>` na branch `fix/review-2026-12-18` (ou `git checkout 993c269` para restaurar integralmente o estado pré-914). Para reativar o `studio-noded` de produção nas VMs `.61`/`.62`/`.64`, ver `PROGRESS.md` (recomenda-se substituir antes o binário de outubro pelo binário `--release` da branch).
