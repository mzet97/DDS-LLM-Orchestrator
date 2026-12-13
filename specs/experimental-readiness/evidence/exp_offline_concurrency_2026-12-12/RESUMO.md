# EXP offline — cenário concurrency, três braços (recoleta com o código final)

Recoleta de 2026-12-12, depois de todas as correções (dedup no `seq_gap`, driver, B5).
**120 registros = 90 runs medidos (30 por braço) + 30 de warmup**, todos
concluídos; o warmup é excluído da análise.

## Tempo total por workflow (s)

| Braço | n medido | p50 | p95 | média |
|---|---|---|---|---|
| langgraph | 30 | 0,4008 | 0,4449 | 0,4089 |
| maf | 30 | 0,5435 | 0,5851 | 0,5488 |
| DDS (legado) | 30 | 0,6161 | 0,7112 | 0,6205 |

## Diferenças pareadas (Hodges-Lehmann, s)

| Comparação | Δ HL | IC 90% |
|---|---|---|
| langgraph → DDS | +0,2119 | 0,1910 a 0,2321 |
| maf → DDS | +0,0709 | 0,0519 a 0,0913 |

Manifesto da campanha: `dds_output_bytes_peak` = **84960** (B5 — pico de bytes
do cache de `TaskOutput` no braço DDS).

Métrica: **makespan** do lote com 4 workflows concorrentes (`--concurrency 4`).

## Ressalvas

Backend determinístico local (mede orquestração e transporte, não latência de
modelo); braço DDS no **caminho legado** (`submit-one` por estágio); margens TOST
(±20 ms) **não pré-registradas** — o veredicto do `baselines.analysis` é descritivo.
