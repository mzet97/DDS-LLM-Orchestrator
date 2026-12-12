# EXP offline — cenário concurrency, três braços (2026-12-12)

Mesmo ambiente e desenho das coletas anteriores: VM .62, servidor determinístico
local, dois agentes `agent --engine http` no domínio 79, **30 runs + 10 de
warmup por braço**, warmup excluído. Nenhuma inferência paga.

Métrica: **makespan** do lote (`t_total_s`) com 4 workflows concorrentes
(`--concurrency 4`); cada registro traz também `per_workflow_s`.

## Makespan por run (s)

| Braço | n | p50 | p95 | média |
|---|---|---|---|---|
| langgraph | 30 | 0,4050 | 0,4583 | 0,4139 |
| maf | 30 | 0,5426 | 0,5875 | 0,5485 |
| DDS (legado) | 30 | 0,5859 | 0,6661 | 0,5823 |

**120 runs, 120 concluídos.**

## Diferenças pareadas (Hodges-Lehmann, s)

| Comparação | Δ HL | IC 90% |
|---|---|---|
| langgraph → DDS | +0,1716 | 0,1468 a 0,1899 |
| maf → DDS | +0,0356 | 0,0142 a 0,0533 |

## Defeito encontrado nesta coleta e corrigido

Na primeira execução, 80 dos 120 runs foram marcados como falha com
`'ConcurrencyReport' object is not subscriptable`: o driver acessava o relatório
do cenário por chave (`rep["completed"]`), mas os braços Python devolvem o
dataclass `ConcurrencyReport` (só o braço DDS devolve `dict`).

Correção: `_rep_field` em `baselines/py/baselines/driver.py` aceita as duas
formas, com teste de regressão em `tests/test_concurrency_report_fields.py`.
Esta coleta (v2) passou a **120/120**.

## Ressalvas

As mesmas das coletas anteriores: backend determinístico; braço DDS no caminho
legado; margens TOST (±20 ms) não pré-registradas.
