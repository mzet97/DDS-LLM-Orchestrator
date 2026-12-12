# EXP offline — cenário forkjoin, três braços (2026-12-12)

Mesmo ambiente e desenho da coleta `seq`: VM .62, servidor determinístico local
em `127.0.0.1:18080`, dois agentes `agent --engine http` no domínio 79,
**30 runs + 10 de warmup por braço**, round-robin, warmup excluído. Nenhuma
inferência paga.

## Tempo total por workflow (s)

| Braço | n | p50 | p95 | média |
|---|---|---|---|---|
| langgraph | 30 | 0,1070 | 0,1197 | 0,1093 |
| maf | 30 | 0,2480 | 0,2691 | 0,2509 |
| DDS (legado) | 30 | 0,2248 | 0,3237 | 0,2368 |

**120 runs, 120 concluídos.**

## Diferenças pareadas (Hodges-Lehmann, s)

| Comparação | Δ HL | IC 90% |
|---|---|---|
| langgraph → DDS | +0,1201 | 0,1146 a 0,1404 |
| maf → langgraph | −0,1410 | −0,1455 a −0,1377 |

Observação para o artigo: neste cenário o braço **DDS legado é mais rápido que o
maf** (p50 0,2248 s contra 0,2480 s), ao contrário do que acontece no `seq` —
o grafo em forkjoin permite paralelismo entre B e C, e o custo fixo por estágio
do caminho legado pesa menos.

## Ressalvas

As mesmas da coleta `seq`: backend determinístico (mede orquestração e
transporte, não latência de modelo); braço DDS no **caminho legado**
(`submit-one` por estágio); margens TOST (±20 ms) **não pré-registradas** — o
veredicto do `baselines.analysis` é descritivo.
