# EXP offline — cenário forkjoin, três braços (recoleta com o código final)

Recoleta de 2026-12-12, depois de todas as correções (dedup no `seq_gap`, driver, B5).
**120 registros = 90 runs medidos (30 por braço) + 30 de warmup**, todos
concluídos; o warmup é excluído da análise.

## Tempo total por workflow (s)

| Braço | n medido | p50 | p95 | média |
|---|---|---|---|---|
| langgraph | 30 | 0,1040 | 0,1365 | 0,1096 |
| maf | 30 | 0,2465 | 0,2824 | 0,2519 |
| DDS (legado) | 30 | 0,2591 | 0,3154 | 0,2603 |

## Diferenças pareadas (Hodges-Lehmann, s)

| Comparação | Δ HL | IC 90% |
|---|---|---|
| langgraph → DDS | +0,1511 | 0,1390 a 0,1624 |
| maf → DDS | +0,0076 | −0,0038 a 0,0205 |

Manifesto da campanha: `dds_output_bytes_peak` = **28320** (B5 — pico de bytes
do cache de `TaskOutput` no braço DDS).

Nesta recoleta o intervalo de confiança de **maf → DDS cruza o zero** — os dois
braços são indistinguíveis neste cenário. Na coleta anterior o DDS havia sido
mais rápido que o maf; a diferença entre coletas mostra a variação entre runs.

## Ressalvas

Backend determinístico local (mede orquestração e transporte, não latência de
modelo); braço DDS no **caminho legado** (`submit-one` por estágio); margens TOST
(±20 ms) **não pré-registradas** — o veredicto do `baselines.analysis` é descritivo.
