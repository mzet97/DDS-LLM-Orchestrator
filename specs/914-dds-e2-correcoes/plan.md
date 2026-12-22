# Fase 914 — Plano técnico

## 1. Ambiente e campanha

| VM | Trabalho | Árvores e alvos |
|---|---|---|
| `.61` | fmt, `tools/ws_clippy.sh`, `tools/ws_test.sh`, instância de teste do Studio | `ws`, `target/gate` |
| `.62` | T01, A/B, sustentado, sobrecarga e falha, T07, T08, T10 | `ws` e variantes descartáveis; um alvo por árvore e perfil |
| `.63` | lib (fases do CI), `security`, integração `[patch]` | `ws`, `lib` |
| `.64` | Miri, TSan, ASan estático, valgrind | `ws`, `lib` |

- Diretório da campanha: `~/dds-e2-2026-12-21/{scripts,logs,runs,target,ws,lib}`. `~/tese-review-2026-12-20/` fica intacto.
- **Fila única de DDS na LAN.** `lan_coord.py`, na máquina do autor, é o único lançador. `run --dds` só entra sem execução ativa e sem processo da campanha em qualquer VM; a execução só libera a fila quando o script acaba e os PIDs que ele registrou são encerrados. Limite externo em `--timeout`, com o estouro registrado à parte. Domínio 231 para experimentos; 232 para testes de integração novos.
- Ambiente fixo: `CYCLONEDDS_STATIC=1`, `CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0`, `RUST_LOG_STYLE=never`. Comprovante de link por `objdump -p | grep NEEDED | grep -c ddsc` no manifest.
- `lib914.sh` (VM): manifest por execução (`manifest_begin/src/bin/end`), `spawn` com limpeza por PID, sentinela `<label>_DONE rc=N`. `launch.sh` inicia o script em sessão própria, para o coordenador matar o grupo inteiro.
- Código nas VMs: clone do GitHub; entre marcos, commits via `git bundle` + SFTP. Push da branch só ao fim de cada marco.

## 2. Desenho por tarefa

### T01 — Barreira de 2.048
Controle em `993c269` sem alteração (`t01_run.sh`: pares agente × bench, amostragem de CPU e RSS a cada 500 ms). A
instrumentação é opt-in e sem efeito quando desligada: `DDS_CACHE_STATS_EVERY_MS` (linha por processo com
`task_cache_stats`, `cache_rejections`, `output_bytes_rejected`, bytes de saída e RSS, a cada intervalo e a cada
mudança nas recusas), `AGENT_STATS_EVERY_MS` (fila de claim, tentativas em curso, contadores do pool de writers) e
`BENCH_STATS_EVERY_MS` (submetidas, amostras de status, caixas descartadas). Variantes de capacidade em worktrees
descartáveis (`git apply`, sem commit), uma por combinação. Previsões e regra de classificação: `PREREG_T914.md` §1.

### T02 — Admissão e memória
`TopicCaches` recebe capacidade (default `MAX_TASKS_IN_CACHE`, sob `/` de variável de ambiente `DDS_MAX_TASKS_IN_CACHE`)
e as funções de pressão recebem o instante como argumento. Sob pressão: (1) terminais com mais de 30 s; (2) se ainda
cheio, terminal mais antiga, revalidando o estado sob o guard do shard (`remove_if`); (3) se só há ativas, recusa
tipada (`TaskUpsert::Rejected` com motivo `CacheFull` ou `Regression`) e contador por tópico. `OutputBudget` ganha
reserva atômica do delta (CAS no total, guard de shard na chave) com reversão. `InMemoryDataSpace` espelha. A limpeza
dos caches de LLM passa a remover a família `{task_id}` e `{task_id}#…`.

### T03 — Expiração, recuperação e ownership
`state_machine::expire` (PENDING → FAILED, motivo `DEADLINE_EXCEEDED`) chamado por uma varredura no mesmo tick dos
reapers, só para `deadline_ns > 0` vencido, após releitura do mesh; publicação sem ownership (força 10) e verificação
de visibilidade, com escalada para terminal com ownership apenas se não ficou visível. `decide_reassign_visibility`
ganha o desfecho `Taken` (mesmo `retry_count`, estado fora de `PENDING`). Duração de um ciclo de reaper com 5.000
tarefas medida antes de qualquer mudança de estrutura.

### T04 — Escrita final
`OutputAck` carrega um `FinalTicket` com um `AtomicBool` disputado por CAS: o worker vence para iniciar, o produtor
para cancelar. `await_final_outcome` não descarta o receptor; no estouro do primeiro prazo tenta cancelar e espera a
resposta do worker num segundo prazo curto. Respostas: `Written(Ok)`, `Written(Err)`, `Skipped`, `Unresolved`.
`non_final_error` passa a tratar prazo de dreno estourado como perda (`FAILED` com contador `output_drain_timeouts`).
Testes em `tests/writer_pool.rs` com `WriteFn` e `std::sync::Barrier`; `tests/output_ghost_final.rs` com observador DDS.

### T05 — WaitSet
Sonda (exemplo descartável) com `WaitSet::wait_async(INFINITY)` e zero entidades + leitura do `dds_waitset.c` da
versão linkada. Medição em instância de teste do `studio-noded` (domínio 231, porta própria, `STUDIO_NODE_DB` em
`runs/`). Correção candidata: `SharedWaitSet::new` anexa o próprio waitset com `SELF_COOKIE` (fora da faixa de
leitores), gatilho inativo até o `Drop`; alternativa: inicialização sob demanda.

### T06 — Instrumento
Contadores: leitura (uma vez, na bomba ou no leitor do worker), roteado, consumido, sem assinante, caixa cheia,
caixa fechada. Desfechos: `ok`, `error`, `timeout`, `stream_ended`, `dds_error`, `rejected`, `cancelled`.
`instrument_version` com `#[serde(default)]`. E2: `--e2-observe status|stream` (default `status`). E4: `--arm` aplica
o perfil no writer do driver (entidade recriada por braço) e grava QoS solicitada, aplicada e efetiva;
`--e4-arrival serialized|open` (default `serialized`). E5: tempos do evento que define o desfecho; TTFC e intervalos
da tentativa terminal.

### T07 — Claim
Spans estruturados no agente com microssegundos monotônicos desde o início do processo: fila, escrita de `ASSIGNED`,
espera configurada, releitura, início da execução, inferência. A/B em release com processos novos.

### T08 — Gateway
Servidor HTTP falso local (padrão de `crates/agent/tests/cloud_e2e.rs`) atrás do `llm-gateway` real sobre DDS;
rajadas de 10 a 128, leitor rápido e atrasado, ingresso tardio. Medição por perfil com entidades recriadas.

### T09 — Lib
Ensaios separados (ver spec). O ensaio experimental usa cópia descartável com `=3.1.3`, `=1.2.3` e
`[patch.crates-io]` para os cinco crates; verificação obrigatória da origem antes de qualquer veredito.

### T10 — Perfil
Criterion `--save-baseline` contra a árvore de `993c269`, perf e DHAT; dois casos separados (2.048 blocos de um ID,
2.048 IDs).

## 3. Ordem

Etapa 0 → T01 → T02 → T04 → T03 → T05 → T06 → T07 → T08 → T09 → T10 → testes finais → matriz em release → relatório.
A fila de DDS é o gargalo: enquanto uma VM roda algo com DDS, as outras fazem fmt, clippy, Miri e TSan. Tarefa
bloqueada fica registrada com o motivo e as independentes seguem.
