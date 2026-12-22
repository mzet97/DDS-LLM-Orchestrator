# Fase 914 — Corrigir e validar o DDS-LLM em Rust nas VMs

Fonte: prompt master `PROMPT_MASTER_DDS_RUST_CORRECOES_E_TESTES.md` (2026-12-21), sobre o review de 2026-12-18
(`CODE_REVIEW_RUST_2026-12-18.md` §10, `CODE_REVIEW_CYCLONEDDS_RUST_2026-12-18.md` §10 e
`specs/913-code-review-2026-12-18/evidence/vm-2026-12-20/`). Referência de código: workspace
`993c269ccd31186f819fc05a059707c0cf806188` e lib `edf37516bbb24f77acc236fcf0f320976118da32`, ambos na branch
`fix/review-2026-12-18`.

## Contexto e evidência

- Objetivo: eliminar perdas silenciosas e resultados contraditórios sob concorrência, preservar a recuperação de
  falhas e só então reduzir CPU e latência. As medições decidem se o sistema está pronto para os experimentos da
  dissertação.
- **Barreira de 2.048 tarefas (E2).** `crates/dds-dataspace/src/cache.rs:54` fixa `MAX_TASKS_IN_CACHE = 2048` e
  `:80` fixa `TERMINAL_TTL_UNDER_PRESSURE = 30 s`, sem variável de ambiente. Cheio, o cache só libera terminais com
  mais de 30 s; a tarefa nova é recusada e `stream_tasks` descarta a amostra (`lib.rs:927`). Vale em todo processo
  com `DataSpace`, agente e cliente do bench inclusive. Nos logs de 2026-12-20 (`.62`, `f3893fb`) o aviso
  `task cache full … cache_size=2048` aparece no agente e no bench no mesmo instante, 9,87 s depois do início do
  bench, em todas as corridas de 64 e 128 workers.
- **Final fantasma (item 25 do review).** O produtor entrega o receptor do ack ao `tokio::time::timeout`, que o
  descarta no estouro; o worker confere `ack.is_closed()` e escreve depois
  (`crates/dds-dataspace/src/writer_pool.rs:414-470`, `crates/agent/src/output_terminal.rs:64-80`). Dreno dos blocos
  anteriores estourado sem erro registrado vira `DONE` (`output_terminal.rs:89-97`).
- **Republisher.** `decide_reassign_visibility` só reconhece a reatribuição se o mesh mostra `PENDING`; tentativa
  já reivindicada vira `FAILED(REASSIGN_NOT_VISIBLE)` aos 60 s, publicado com ownership
  (`crates/orchestrator/src/state_machine.rs:204-223`, `crates/orchestrator/src/dds.rs:708-780`). A máquina de
  estados não tem a transição de `PENDING` para `FAILED`: tarefa `PENDING` que vence sem dono fica sem desfecho.
- **Instrumento.** `status_samples` conta duas vezes no modo `shared` (`crates/benchmarks/src/driver.rs:743,889`).
  Em E4, `--arm` é só anotação e `open_loop` espera a resposta anterior (`driver.rs:627-648`). Em E5,
  `finished_at_ns` é a hora de montar o registro (`driver.rs:282`).
- **Caches de LLM.** `evict_terminal_tasks` remove por `task_id` puro (`cache.rs:1045-1049`), mas as chaves são
  `{task_id}#{retry}` (`agent/src/dds.rs:1040`), `…#t{n}` (`engine_dds_cloud.rs:78`) e `…#t{n}#c{m}`
  (`tool_loop.rs:182`): nunca saem.
- **WaitSet.** `crates/studio-node/src/presence.rs:129` cria um `DataSpace` só para presença, sem nenhum `stream_*`;
  o `SharedWaitSet` fica com zero entidades anexadas. O binário de produção gasta 63% de um núcleo com DDS; o da
  branch, 9% (medido em 2026-12-20 na `.61`).

## Requisitos

- **REQ-914-01 — Diagnóstico da barreira de 2.048 (T01).** Reproduzir o comportamento sem alterações no código de
  referência, em VM, e classificar a hipótese do cache em confirmada, parcial, refutada ou inconclusiva, com
  previsões registradas antes de cada corrida (`PREREG_T914.md`), alinhamento temporal, correspondência dos IDs e
  uma intervenção que altere o resultado previsto. *Aceite:* seção do `REPORT.md` com evidências favoráveis e
  contrárias, primeiro ID afetado anonimizado e grau de certeza.
- **REQ-914-02 — Admissão e memória do `DataSpace` (T02).** Nenhuma tarefa ativa é removida sob pressão; sob
  pressão sai primeiro a terminal mais antiga; quando tudo está ativo a recusa é tipada e contada por tópico, nunca
  silenciosa; a remoção revalida o estado sob o guard do shard; a capacidade é configurável (default 2.048);
  `OutputBudget` reserva o delta de forma atômica; `InMemoryDataSpace` espelha o comportamento; os caches de LLM
  são limpos por família de chave. *Aceite:* testes logo abaixo do limite, no limite, acima, com 5.000 IDs e fluxo
  contínuo; o teste de proteção de `tests/writer_pool.rs` continua verde e há um teste de progresso.
- **REQ-914-03 — Expiração, recuperação e ownership (T03).** `PENDING` com `deadline_ns > 0` vencido recebe
  desfecho observável `FAILED(DEADLINE_EXCEEDED)`; `deadline_ns == 0` segue isento; `reassign` preserva o prazo
  absoluto; o republisher diferencia dono antigo, tentativa posterior e bloqueio real e não publica terminal sobre
  tentativa que já progrediu; terminal e reenfileiramento validam versão, tentativa, estado e dono. *Aceite:* um
  desfecho lógico por tarefa, tentativas rastreáveis, nenhum dono obsoleto executando depois de perder a disputa,
  nenhum efeito repetido nos testes; republicação idempotente distinguida de execução duplicada.
- **REQ-914-04 — Escrita final e integridade da saída (T04).** Nenhum final é escrito depois de a tarefa ter ido a
  `FAILED` por cancelamento; timeout local nunca é lido como ausência de escrita; `DONE` exige final confirmado pelo
  worker e blocos anteriores drenados. *Aceite:* testes determinísticos com `WriteFn` injetado e barreiras (não
  sleeps) para cancelamento antes da escrita, escrita em andamento, ack atrasado, retry, erro definitivo, canal
  encerrado, falha tardia de bloco do meio e dois workers com ordem invertida; observador DDS independente.
- **REQ-914-05 — CPU ociosa e ciclo de vida do WaitSet (T05).** Comportamento de `dds_waitset_wait` com zero
  entidades confirmado no C linkado; CPU de processo ocioso medida em instância de teste; nenhuma consulta
  periódica nova, starvation ou desligamento pendurado. *Aceite:* RAII, desligamento do trabalho bloqueante,
  latência da primeira amostra, registro após ociosidade, remoção do último leitor, zero e um stream ocioso, leitor
  lento e rajada acima de 64 registros cobertos; 3 janelas de 60 s por condição.
- **REQ-914-06 — Instrumento de medição (T06).** Leitura, roteado, consumido, sem assinante, caixa cheia e caixa
  fechada separados e exatos com eventos sintéticos; desfechos mutuamente exclusivos (timeout, fim de stream, falha
  DDS, recusa, cancelamento, erro terminal); campo `instrument_version`; JSONL antigo legível; E2 preserva a
  observação por status; E4 registra QoS solicitada, aplicada e efetiva; E5 atribui cada tempo ao evento correto.
  Defaults do driver inalterados.
- **REQ-914-07 — Latência de confirmação do claim (T07).** Fases separadas (fila, escrita de `ASSIGNED`, espera
  deliberada, releitura, início da execução, inferência) com relógio monotônico; A/B em release de
  `AGENT_CONFIRM_DELAY_MS` em 50, 25 e 10 com pelo menos 5 pares alternados, 1 e 3 agentes, disputa, backlog e
  queda do dono. *Aceite:* decisão documentada; o default 50 ms fica sem evidência de segurança e de ganho.
- **REQ-914-08 — QoS do gateway com provedor simulado (T08).** DDS real com provedor falso local; rajadas de 10,
  32, 64 e 128; leitor rápido e atrasado; ingresso tardio. *Aceite:* IDs recebidos, respostas, erros, memória e
  replay medidos; a menor configuração que sustenta a carga prevista é proposta e só aplicada com evidência.
- **REQ-914-09 — Biblioteca e integração (T09).** Dois ensaios separados: reprodutível (checkout canônico,
  `t809_reproducibility` intacto) e experimental (cópia descartável com `[patch.crates-io]`, origem comprovada por
  `cargo tree`, `cargo metadata` e log de build; incompatibilidade do `t809` registrada, não mascarada).
  `Loan::last()` validado em loan vazio, dispose, várias amostras, último válido, falha de conversão, contagem de
  clones e devolução; mudança de `is_transient()` e limites de retry testados; gates do CI da lib verdes.
- **REQ-914-10 — Otimizações restantes por perfil (T10).** Só depois das anteriores, com Criterion (`--save-baseline`),
  perf e DHAT, candidato contra `993c269` na mesma VM, separando 2.048 blocos de um ID de 2.048 IDs distintos.
  Sem `unsafe`, hasher novo, lock global ou reescrita da FFI sem evidência.
- **REQ-914-11 — Campanha e evidência.** Fila única na LAN para toda execução que abre participante DDS;
  `CYCLONEDDS_STATIC=1` comprovado por `objdump`; manifest por execução (SHAs, hash do diff e do lock, versões,
  CPU, RAM, flags, UTC, domínio, seed, SHA-256 dos binários) sem despejo de ambiente; logs brutos nas VMs com somas
  SHA-256; testes finais no código entregue com `WS_CLIPPY_FAIL`, `WS_CLIPPY_ENV_BLOCKED`, `WS_TEST_FAIL` e
  `WS_TEST_ENV_BLOCKED` presentes e zerados.
- **REQ-914-12 — Entrega e continuidade.** `spec.md`, `plan.md`, `tasks.md`, `REPORT.md`, `PROGRESS.md` (última
  etapa comprovada e próximo comando), scripts e analisadores versionados sem credenciais; resposta final nas cinco
  partes pedidas.

## Matriz de medição e critérios de invalidação

Registrados antes da primeira execução em `PREREG_T914.md`, que prevalece sobre este resumo.

| Ensaio | Configuração mínima | Resultado a verificar |
|---|---|---|
| Reprodução | debug, seed 7, 16/64/128 workers, controles da T01 | explicar o primeiro desvio por ID |
| A/B principal | release, mesma VM, 16/64/128 workers, 12 s, ≥ 5 pares alternados por comparação decisiva | candidato e controle com o mesmo instrumento |
| Sustentado | release, 64 e 128 workers em `shared`, ≥ 90 s medidos por nível, 10 mil IDs distintos por nível | progresso em todas as janelas, memória estabilizada, nenhuma perda silenciosa |
| Sobrecarga e falha | recusa controlada, leitor lento, prazo vencido, dono interrompido, ack de 1 ms | todos os desfechos contabilizados, sem duplicação de efeitos |
| Repouso e retomada | Studio, com e sem DDS, zero e um stream, 3 janelas de 60 s por condição | CPU por processo, eventos por segundo, primeira entrega, shutdown |

## Não-objetivos

- Mudar o IDL canônico, os formatos XCDR, nomes e chaves de tópicos, papéis de ownership ou a semântica de retries.
- Mudar perfis de `qos.rs` ou defaults do driver de benchmark sem evidência medida (T08 e T06 propõem; não aplicam por conta própria).
- Tocar em `automation/`, no motor C++ ou nas linhas de base acadêmicas.
- Publicar crates, abrir PR, criar tag ou alterar produção. Push só ao fim de cada marco (decisão do autor, 2026-12-21).
- Afirmar exactly-once, fencing ponta a ponta ou vitória sobre o MAF.
