# EXPERIMENTAL_PROTOCOL

## 1. Fases

| Fase | Custo | Autorização |
|---|---:|---|
| A — Desenvolvimento | US$ 0 | **ativa** |
| B — Smoke real | pequeno | **não autorizada** |
| C — Piloto científico | configurável | **não autorizada** |
| D — Confirmatória | configurável | **não autorizada** |

## 2. Matriz experimental (identificadores preservados)

| Experimento | Finalidade | Referência candidata | Modo |
|---|---|---|---|
| EXP0 | equivalência funcional | Agent Spec | fixtures |
| EXP1 | desempenho e overhead | ProtocolBench | A |
| EXP1a | DDS × InMemoryDataSpace | literatura DDS | A |
| EXP1b | ablação de coordenação | ProtocolBench | A |
| EXP2 | workflows multiagentes | MultiAgentBench / REALM-Bench | A (planos congelados) |
| EXP3 | escalabilidade e QoS | ProtocolBench | A (e B reportado à parte) |
| EXP4 | resiliência e recuperação | ProtocolBench / AgentChaos | A (falha injetada) |
| EXP-C | contenção de tarefas | extensão do Streaming Queue | A |

Definições vigentes permanecem em `specs/880-campanha/`; qualquer mudança entra
como **emenda rastreada**, sem renumeração silenciosa.

## 3. Desenho amostral

- Repetições independentes; `n ≥ 30` por condição **quando compatível** com o
  protocolo — não tratar 30 como suficiente por definição.
- Ordem aleatorizada/intercalada entre sistemas; warmup registrado e descartado.
- Janelas de execução em UTC por run; consumo contabilizado por run.
- `p99` tratado como exploratório quando `n` for pequeno.

## 4. Congelamento

Modelos, catálogo, prompts, configuração e timestamps congelados **antes** da
coleta; hash do catálogo e dos prompts no manifesto. Pin de endpoint quando
possível; quando não, registrar a variação e limitar a conclusão. Preço é
variável: revisar antes e depois.

## 5. Métricas por run

Tempo total e por estágio, percentis, throughput, CPU/RAM, sucesso, retries,
duplicações, tempo de recuperação, custo total e por workflow (`usage.cost`;
ausente = desconhecido, nunca zero), qualidade e intervalo de confiança.

Em workflows sequenciais, permitir latência residual após subtração dos
intervalos de inferência; em workflows concorrentes, **não** somar intervalos
sobrepostos como se fossem sequenciais. Não denominar todo tempo residual como
overhead exclusivo do DDS: distinguir ferramentas, filas, coordenação,
persistência e comunicação.

## 6. Análise

Percentis e intervalos de confiança; Hodges–Lehmann onde aplicável; **TOST
apenas com margens pré-registradas**. As MEIs da Tab. 7 da dissertação valem
para o modo A; para modos com inferência real, qualquer afirmação de equivalência
exige margens cloud pré-registradas **antes** da coleta — ainda não definidas.
Nunca inferir equivalência por `p > 0,05`.

## 7. Comando

Ver `RUNBOOK.md`. Comandos de campanha paga ficam **preparados e não executados**.
