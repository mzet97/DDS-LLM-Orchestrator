# Pré-registro da campanha 914 — previsões, matriz e critérios de invalidação

**Registrado em 2026-12-21, antes da primeira execução da campanha.** Nada aqui é editado depois de uma corrida;
corrida que contraria uma previsão fica registrada como tal. Previsão não é medição.

Condições comuns: VM `.62` (8 núcleos, Xeon E5-2680 v4), debug com `CARGO_PROFILE_DEV_DEBUG=0`, rustc 1.95.0,
`CYCLONEDDS_STATIC=1`, domínio 231, seed 7, `dds-bench --scenario E2 --timeout-ms 30000`, agente
`--engine mock --slots <workers>`, sem override de `AGENT_FINAL_WRITE_ACK_TIMEOUT_MS`, `AGENT_CONFIRM_DELAY_MS` nem
`WRITER_POOL_SKIP_CLOSED_ACK`. Janela de envio = duração + 2,4 s de aquecimento.

## 1. T01 — hipótese do cache de tarefas

Constantes históricas usadas na previsão: motor mock ≈ 255 ms por tarefa, ponta a ponta ≈ 310 ms, prazo do cliente
30 s, capacidade 2 048 IDs **por processo** (agente e cliente do bench).

### 1.1 Controle sem alterações (`993c269`)

| Caso | Previsão |
|---|---|
| 16 workers, 12 s | ≈ 750 submetidas, 0 timeouts, total ≈ 14,6 s |
| 64 workers, 12 s | 2 112 submetidas (2 048 + 64), 64 timeouts, primeira recusa 9,9 s (± 1 s) depois do início do bench, total ≈ 40 s |
| 128 workers, 12 s | 2 176 submetidas (2 048 + 128), 128 timeouts, primeira recusa em 5,0 s (± 1 s), total ≈ 35 s |
| 64 workers, 12 s, `per-worker` | mesmas contagens do `shared`; `amostras_status` na casa de 1,18 milhão |
| 128 workers, 12 s, `per-worker` | 2 176 / 128 timeouts |
| 64 workers, 6 s | ≈ 1 730 submetidas (abaixo de 2 048), 0 timeouts, total ≈ 8,6 s |
| 128 workers, 6 s | 2 176 / 128 timeouts (enche em 5,0 s, antes do fim da janela de 8,4 s), total ≈ 35 s |

Se a hipótese valer, espera-se também:

- os IDs com timeout são exatamente as tarefas submetidas logo após o instante do enchimento, uma por worker;
- esses IDs não aparecem em `task concluída` no log do agente;
- na variante instrumentada, `tasks_rejected` termina em 64 ou 128 **nos dois processos**, `tasks_len` para em
  2 048, `tasks_evicted` fica em 0 durante a corrida, e os instantes da primeira recusa do agente e do bench
  distam menos de 100 ms.

### 1.2 Intervenções (capacidade 2 048 → 4 096 em builds descartáveis)

| Variante | Caso | Previsão |
|---|---|---|
| só o agente em 4 096 | 64 w, 12 s | bench: 2 112 / 64 timeouts / ≈ 40 s e `tasks_rejected` = 64; agente: `finished` ≈ 2 112, `tasks_rejected` = 0 |
| só o cliente em 4 096 | 64 w, 12 s | bench: 2 112 / 64 timeouts / ≈ 40 s e `tasks_rejected` = 0; agente: `finished` = 2 048, `tasks_rejected` = 64 |
| ambos em 4 096 | 64 w, 12 s | ≈ 2 970 submetidas, **0 timeouts**, ≈ 14,6 s; nenhuma recusa nos dois processos |
| ambos em 4 096 | 128 w, 12 s | 4 224 (4 096 + 128) / 128 timeouts / ≈ 40 s; recusa em 9,9 s |
| ambos em 4 096 | 64 w, 6 s | ≈ 1 730 / 0 timeouts / ≈ 8,6 s (inalterado) |

### 1.3 Regra de classificação

- **Confirmada** se valerem, juntos: (a) alinhamento temporal (primeira recusa dentro de ± 1 s da previsão, nos dois
  processos); (b) correspondência dos IDs (os IDs com timeout são os primeiros recusados, em número igual ao de
  workers); (c) a intervenção altera o resultado previsto (ambos em 4 096 com 64 workers passa a 0 timeouts);
  (d) os contadores instrumentados mostram recusas = timeouts em pelo menos um processo, sem outra perda (sem erro
  de DDS, sem fim de stream).
- **Parcial**: as recusas explicam só parte dos timeouts, ou as contagens divergem com o tempo batendo.
- **Refutada**: timeouts sem recusa de cache, ou a capacidade maior não os elimina.
- **Inconclusiva**: execuções inválidas ou resultados contraditórios entre repetições.

Se o cache não explicar, segue-se o primeiro evento ausente do primeiro ID com falha (envio, admissão, claim,
execução, blocos, terminal, roteamento, leitura) e investiga-se histórico DDS, stream fechado, saturação de canais,
ownership e prazos.

## 2. Matriz de medição (release, exceto a reprodução)

| Ensaio | Configuração mínima | População e métricas |
|---|---|---|
| Reprodução | debug, seed 7, 16/64/128 workers, controles da T01 | por ID: desfecho, tempo de envio, primeiro evento ausente |
| A/B principal | release, mesma VM, 16/64/128 workers, 12 s, ≥ 5 pares alternados por comparação decisiva | totais brutos e sem aquecimento; vazão útil = conclusões úteis ÷ (janela de envio + dreno); p50/p95/p99 da população explicitada; CPU por processo e por conclusão; RSS ao longo do tempo e pico |
| Sustentado | release, 64 e 128 workers em `shared`, ≥ 90 s medidos por nível, ≥ 10 mil IDs distintos por nível | conclusões por janela de 10 s; timeouts, recusas, erros; RSS no marco de 30 s e no de 90 s |
| Sobrecarga e falha | recusa controlada (capacidade mínima forçada), leitor lento (bench suspenso por 10 s), prazo vencido, dono interrompido (`kill -9` do agente do ensaio e reinício), ack de 1 ms | desfechos em categorias mutuamente exclusivas; inícios de execução por tentativa antes de qualquer deduplicação |
| Repouso e retomada | Studio, com e sem DDS, zero e um stream, 3 janelas de 60 s por condição após 30 s de estabilização | CPU do processo (utime+stime) por janela e por thread; wakeups, pausas quentes e reinícios; latência da primeira amostra; tempo de desligamento |

Metas de engenharia propostas (não há meta em `specs/ROADMAP.md` para estes ensaios; identificadas como propostas
no relatório):

- A/B: latência de propagação de estado de tarefa abaixo de 5 ms p99 (orçamento do ROADMAP) continua válida no
  caminho de controle; nenhum ganho é declarado sem a regra da seção 3.2.
- Sustentado: progresso em todas as janelas; memória estabilizada = crescimento do RSS entre os marcos de 30 s e
  90 s abaixo de 20% e abaixo de 200 MB em cada processo.
- Repouso: CPU média abaixo de 1% de um núcleo com zero streams e abaixo de 3% com um stream ocioso.

## 3. Critérios de invalidação

### 3.1 Uma execução é inválida (fica registrada e é repetida) se

1. havia outro processo DDS da campanha vivo durante ela (histórico e sonda do coordenador);
2. estourou o limite externo de segurança (registrado como estouro, à parte);
3. a descoberta falhou (`amostras_status = 0`, ou o agente não ficou pronto antes do bench);
4. o binário não está ligado estaticamente (`NEEDED_ddsc ≠ 0`) ou o manifest não identifica o código;
5. o bench terminou com rc ≠ 0, ou o agente com rc fora de {0, 143}.

Uma execução nunca é excluída por ser lenta.

### 3.2 Declarar ganho

Só com ≥ 5 pares alternados candidato × controle na mesma VM e no mesmo instrumento, mediana das diferenças por par
com sinal consistente em pelo menos 4 dos 5 pares, fora da dispersão de controle × controle, e sem regressão de
cauda (p99 acima de 10% do controle) nem de pico de memória. O que não se distingue do ruído é inconclusivo.

### 3.3 Funcionalidade na carga normal admitida

Ausência observada de timeout, recusa, `stream_end_sem_final`, lacuna de `seq_num` e efeito duplicado (um início de
execução por tarefa e tentativa); terminal coerente com a saída (`DONE` se e somente se o final da tentativa
terminal foi observado e os blocos são contíguos).
