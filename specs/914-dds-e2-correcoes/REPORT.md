# Relatório da fase 914 — correções e testes do DDS-LLM em Rust nas VMs

**Estado:** em andamento. Seções fechadas até aqui: §1 (T01) e §2 (T02: T-914-06 e T-914-07). Cada seção só entra com
evidência rodada; previsão e resultado histórico são identificados como tal. Caminhos de evidência são relativos a esta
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
- **Aberto a partir da T02:** o cache de `TaskOutput` recusa bloco de tarefa nova quando tem 2 048 chaves (1 209 recusas
  no cliente a 128 workers) — T-914-08b (§2.6).
- As seções seguintes são preenchidas à medida que cada tarefa fecha.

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
paralelismo padrão do `cargo test`.

| Commit | fmt + clippy com `dds` | fmt + clippy sem `dds` | Sem DDS | Com DDS |
|---|---|---|---|---|
| `de48ca5` (T-914-06) | 0 / 0 | 0 / 0 | 21 binários: 61 passaram, 0 falhas, 1 ignorado | 21 binários: 96 passaram, 0 falhas, 2 ignorados |
| `56bf9a4` (T-914-07) | 0 / 0 | 0 / 0 | 21 binários: 66 passaram, 0 falhas, 1 ignorado | 21 binários: 101 passaram, 0 falhas, 2 ignorados |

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
  ICL por blocos — perde amostras. Aberto como T-914-08b; a causa (chaves de tarefas já terminadas, ausentes do mapa de
  tasks ou ainda ativas) será medida na tarefa.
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
