# Dados para o artigo — 2026-12-12

Consolidação do que foi medido e está pronto para uso. Todos os números abaixo
vêm de execuções **offline** (servidor determinístico local), sem inferência
paga e sem rede externa.

## 1. Cenário `seq` (A→B→C) — três braços

30 runs + 10 de warmup por braço, round-robin, warmup excluído. VM .62,
`seed_base` 1000, caso `caso-04`, `max_tokens` 512.

| Braço | n | p50 (s) | p95 (s) | média (s) |
|---|---|---|---|---|
| langgraph | 30 | 0,1018 | 0,1332 | 0,1065 |
| maf | 30 | 0,2550 | 0,2692 | 0,2578 |
| DDS (legado) | 30 | 0,3693 | 0,4679 | 0,3758 |

Diferenças pareadas (Hodges-Lehmann): langgraph → DDS **+0,2626 s**
(IC90 0,2541–0,2846); maf → DDS **+0,1121 s** (IC90 0,1034–0,1326).

Dataset: `evidence/exp_offline_3bracos_v2_2026-12-12/` (JSONL por braço,
`manifest.json`, `report.json`, `RESUMO.md`).

## 2. O que esses números medem — e o que não medem

- **Medem** o custo de orquestração e transporte do fluxo A→B→C: encadeamento,
  claim/ownership, publicação e leitura de `TaskOutput`.
- **Não medem** latência de modelo: o backend é determinístico e devolve uma
  fixture mínima.
- O braço DDS medido é o **caminho legado** (`submit-one` por estágio, um
  subprocesso por estágio). O caminho ativo (`luna-run` + `agent --engine
  cloud`) **não é exercitável offline** porque exigiria provedor pago.
- As margens TOST (±20 ms) **não estão pré-registradas** (item A4 do checklist):
  o veredicto do `baselines.analysis` é descritivo e não sustenta afirmação
  formal de equivalência.

## 3. Reprodutibilidade

```bash
# servidor determinístico
python -m baselines.backends.serve --port 18080 &
# dois agentes do braço DDS (inferência local em loopback)
agent --agent-id offline-a1 --dds-domain 79 --engine http \
  --allow-local-inference --llama-url http://127.0.0.1:18080 --slots 4 &
# coleta
python -m baselines.driver --systems langgraph,maf,dds --scenario seq \
  --runs 30 --warmup 10 --case caso-04 --provider llama \
  --llama-url http://127.0.0.1:18080 --model gemma-4-12b --max-tokens 512 \
  --dds-bin <target>/debug/submit-one --dds-domain 79 --out <dir>
python -m baselines.cli report <dir>
# análise pareada
python -m baselines.analysis --baseline <dir>/maf-seq.jsonl \
  --comparison <dir>/dds-seq.jsonl
```

## 4. Qualidade da medição

- **120 runs, 120 concluídos** na coleta v2 (a v1 teve 2 falhas, que expuseram
  o defeito de duplicata corrigido em `crates/client/src/lib.rs`).
- A telemetria do agente segue o schema do SDD §29 (`crates/agent/src/telemetry.rs`),
  com allowlist que impede vazamento de chave, token ou credencial.
- O harness de injeção de falhas (`baselines/py/baselines/faults.py`) permite
  repetir cenários de falha de forma determinística (agenda por índice).

## 5. Ainda não medido

- Caminho ativo do braço DDS (exige provedor pago; não autorizado nesta etapa).
- Latência com modelo real (campanha confirmatória, bloqueada por decisão).

## 6. Cenário `forkjoin` (três braços, 120/120 runs)

| Braço | n | p50 (s) | p95 (s) | média (s) |
|---|---|---|---|---|
| langgraph | 30 | 0,1070 | 0,1197 | 0,1093 |
| maf | 30 | 0,2480 | 0,2691 | 0,2509 |
| DDS (legado) | 30 | 0,2248 | 0,3237 | 0,2368 |

Δ HL: langgraph → DDS +0,1201 s (IC90 0,1146–0,1404); maf → langgraph −0,1410 s
(IC90 −0,1455 a −0,1377). Neste cenário o DDS legado é **mais rápido que o maf**.
Dataset: `evidence/exp_offline_forkjoin_2026-12-12/`.

## 7. Cenário `concurrency` (três braços, 120/120 runs)

Métrica: makespan do lote com 4 workflows concorrentes.

| Braço | n | p50 (s) | p95 (s) | média (s) |
|---|---|---|---|---|
| langgraph | 30 | 0,4050 | 0,4583 | 0,4139 |
| maf | 30 | 0,5426 | 0,5875 | 0,5485 |
| DDS (legado) | 30 | 0,5859 | 0,6661 | 0,5823 |

Δ HL: langgraph → DDS +0,1716 s (IC90 0,1468–0,1899); maf → DDS +0,0356 s
(IC90 0,0142–0,0533). Dataset: `evidence/exp_offline_concurrency_2026-12-12/`.
