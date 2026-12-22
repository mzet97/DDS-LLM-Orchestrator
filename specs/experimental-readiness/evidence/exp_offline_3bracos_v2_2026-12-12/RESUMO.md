# EXP offline — cenário seq, três braços (recoleta com o código final)

Recoleta de 2026-12-12, depois de todas as correções (dedup no `seq_gap`, driver, B5).
**120 registros = 90 runs medidos (30 por braço) + 30 de warmup**, todos
concluídos; o warmup é excluído da análise.

## Tempo total por workflow (s)

| Braço | n medido | p50 | p95 | média |
|---|---|---|---|---|
| langgraph | 30 | 0,0998 | 0,1260 | 0,1040 |
| maf | 30 | 0,2509 | 0,2659 | 0,2531 |
| DDS (legado) | 30 | 0,3042 | 0,3534 | 0,3082 |

## Diferenças pareadas (Hodges-Lehmann, s)

| Comparação | Δ HL | IC 90% |
|---|---|---|
| langgraph → DDS | +0,2028 | 0,1969 a 0,2115 |
| maf → DDS | +0,0516 | 0,0487 a 0,0614 |

Manifesto da campanha: `dds_output_bytes_peak` = **14160** (B5 — pico de bytes
do cache de `TaskOutput` no braço DDS).

A coleta anterior (`../exp_offline_3bracos_2026-12-12/`) registra o defeito de
duplicata que esta recoleta já não apresenta.

## Ressalvas

Backend determinístico local (mede orquestração e transporte, não latência de
modelo); braço DDS no **caminho legado** (`submit-one` por estágio); margens TOST
(±20 ms) **não pré-registradas** — o veredicto do `baselines.analysis` é descritivo.
