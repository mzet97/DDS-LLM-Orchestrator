# M7 — Protocolo de benchmark cloud (revisado, sem perder os controles)

Data: 2026-12-08. Status: **proposta** — depende da aprovação da emenda
(`EXPERIMENTAL_AMENDMENT.md`) **antes** de qualquer coleta nova.

## 1. Três modos, separados explicitamente

| Modo | Inferência | Serve para | Não serve para |
|---|---|---|---|
| **A — infrastructure-only** | nenhuma LLM; simulador de resposta fixa (`det-responder`/fixtures) | overhead, coordenação, escalabilidade, recuperação (EXP1, EXP1a/1b, controles de EXP3/EXP4) | qualidade de resposta, custo de tokens |
| **B — cloud-fixed** | OpenRouter, **um** modelo remoto congelado por condição, mesmo workflow/prompts/limites/carga | comparação principal com inferência real (EXP2) | overhead fino (jitter do provedor domina) |
| **C — cloud-tiered** | OpenRouter com tier por nó; plano Luna congelado **antes** da janela cronometrada | custo/latência/qualidade da execução distribuída; tempo e custo do planejamento medidos em experimento próprio | comparação de overhead entre frameworks |

Regras:
- A, B e C **nunca** são misturados na mesma tabela de resultados.
- O modo A não viola a regra de não usar modelos locais: é um simulador de
  resposta fixa.
- No modo C, **nunca** se atribui ao DDS vantagem causada por plano ou modelo
  diferente: o `execution-plan.v2` é congelado (com hash) para os três braços.

## 2. Mapa dos experimentos

| Experimento | Modo | Observação |
|---|---|---|
| EXP0 | — (fixtures) | equivalência lógica; **inalterado** |
| EXP1 e ablações (EXP1a/1b) | **A** | overhead e coordenação, sem inferência |
| EXP2 | **B** | comparação principal com inferência real |
| EXP3 | **A** e **B** reportados separadamente | escala: `c ∈ {1,2,4}` (makespan/p95) |
| EXP4 | **A** e, opcionalmente, **B** | falha injetada; mesmo cenário de falha em todos os braços |

## 3. Desenho amostral

- `n ≥ 30` por condição quando compatível com o protocolo; replicações
  independentes; `p99` tratado como exploratório se `n` for pequeno.
- Ordem **aleatorizada/intercalada** entre sistemas (round-robin já
  implementado no `driver.py`) para amortecer variação temporal.
- Warmup registrado e descartado na análise; nenhum cache indevido.
- Rate limits comparáveis entre braços; janelas de execução registradas
  (início/fim UTC por run).
- Consumo de créditos contabilizado por run.

## 4. Freeze

- Modelos, catálogo (`models.openrouter.toml`), prompts, configuração e
  timestamps congelados antes da coleta; hash do catálogo e dos prompts em
  `evidence/workflow_fixture.json`.
- OpenRouter pode trocar o provedor upstream: **pin de endpoint quando
  possível**; quando não, registrar a variação e limitar a conclusão.
- Preço é variável: revisar antes e depois; o dry-run usa o teto enforced, não
  uma estimativa de preço.

## 5. Métricas

Por run: tempo total, tempos por estágio, percentis p50/p95/p99, throughput,
CPU/RAM, sucesso, retries, duplicações, tempo de recuperação, **custo total e
custo por workflow** (`usage.cost`; ausente = desconhecido, nunca zero),
qualidade da resposta e intervalo de confiança.

`T_extra` (overhead) mantém a definição coerente: no modo A é a diferença
total − inferência simulada; nos modos B/C **não** se deriva `T_extra` de
jitter de provedor.

## 6. Análise

- Percentis e intervalos de confiança; Hodges–Lehmann onde aplicável.
- **TOST apenas com margens pré-registradas** e desenho apropriado.
- As MEIs da Tab. 7 da dissertação (±20 ms; ±0,10 fração; ±15% vazão; ±20%
  p95 — REQ-907-011) valem para o **modo A**. Para os modos B/C, qualquer
  afirmação de equivalência exige margens cloud pré-registradas **antes** da
  coleta — ainda não definidas.
- **Nunca** inferir equivalência por `p > 0,05`.
- Nenhuma afirmação de vitória sem TOST (REQ-907-011).

## 7. Orçamento

- `tools/budget_dry_run.py` calcula, antes da coleta: chamadas, teto de tokens
  e **teto de gasto enforced** = chamadas × reserva por chamada.
- O custo **real** só é conhecido depois da campanha (`usage.cost`); preços por
  modelo não estão no catálogo.
- Sem autorização de cobrança: apenas testes offline.
- Exemplos gerados: `evidence/BUDGET_DRY_RUN_EXAMPLE.json` (modo B: 1 440
  chamadas, teto 72 000 000 µUSD) e `evidence/BUDGET_DRY_RUN_MODE_C.json`
  (modo C, 1 chamada de planner por workflow: 1 920 chamadas, teto
  96 000 000 µUSD).

## 8. Manifests por run

Registrar: `run_id`, modo, braço, condição, modelo pedido e resolvido,
`generation_id`, provedor, hash do catálogo e dos prompts, `plan_hash`,
janela UTC, `temperature`, `max_tokens`, retries, custo (ou desconhecido),
sucesso/erro tipado.

## 9. Ferramentas

- `tools/budget_dry_run.py` — limites de chamadas/tokens/teto.
- `tools/gen_workflow_fixture.py` → `evidence/workflow_fixture.json`.
- `baselines/py/baselines/driver.py` — campanha dos baselines (MAF/LangGraph).
- `baselines/py/baselines/analysis.py` — percentis/TOST/Hodges–Lehmann.
- Caminho ativo: `luna-run` + `agent --engine cloud`.

## 9.1 Ensaio offline dos três braços (2026-12-09) — forma do comando validada

Sem chave real e sem gasto: provedor mock determinístico em loopback + agente
com `--telemetry-jsonl`. Comando (VM .62, venv de campanha):

```
OPENROUTER_API_KEY=offline-mock python -m baselines.driver \\
  --systems langgraph,maf,dds --dds-mode active --scenario seq \\
  --runs 1 --warmup 0 --case caso-04 \\
  --provider openrouter --tier medium --allow-paid-api --budget-microusd 500000 \\
  --openrouter-base-url http://127.0.0.1:18080 --dds-domain 79 \\
  --luna-run-bin <target>/debug/luna-run \\
  --dds-env LD_LIBRARY_PATH=<cyclonedds>/lib \\
  --dds-agent-telemetry /tmp/agent-tele.jsonl --out /tmp/three-arm
```

Resultado: `langgraph` e `maf` `completed` (0,26 s, conteúdo byte-idêntico nas
três etapas) e `dds` (caminho ativo) `completed` (0,70 s, 3 nós, 11/7 tokens
por nó, 1500 µUSD, `matched=3`). O conteúdo do braço DDS difere dos braços
Python pela montagem de prompt do engine (§6 de `BASELINE_CLOUD_PARITY.md`) —
não é defeito. Evidência:
`evidence/THREE_ARM_DRY_RUN_{langgraph,maf,dds}-seq.jsonl` e
`evidence/THREE_ARM_DRY_RUN_manifest.json`.

O que isso prova: a forma do comando de campanha com os três braços funciona
ponta a ponta, incluindo tokens e custo por chamada. O que **não** prova: nada
sobre o provedor real — a coleta continua bloqueada pela aprovação da emenda
(item 1) e pela decisão de chave/teto.

## 10. Pendências

1. Aprovação da emenda pelo orientador (bloqueia qualquer coleta nova).
2. Margens cloud pré-registradas para TOST nos modos B/C.
3. ~~Ligar o braço DDS do driver ao caminho ativo.~~ **Feito em 2026-12-09**: `driver.py --dds-mode active` (`baselines/systems/dds_active.py`), validado contra o mock deterministico nos cenarios seq/forkjoin/serial; ver `BASELINE_CLOUD_PARITY.md` §7. Tokens/custo por chamada: `agent --telemetry-jsonl` + `--dds-agent-telemetry` no driver (validado na VM); o total por workflow sai da telemetria, nao do journal.
4. Definir a métrica de qualidade de resposta e seu protocolo de avaliação.