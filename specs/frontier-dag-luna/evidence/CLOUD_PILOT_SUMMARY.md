# Piloto cloud (G19) — 2026-12-09

## Desenho

- Modo B (cloud-fixed), condição única `medium` (`z-ai/glm-5.3`), cenário `seq` (3 chamadas por workflow), planner `mock` no braço DDS (nenhuma chamada paga ao planejador).
- 8 runs + 2 warmup por braço, ordem intercalada; teto imposto `90 x 50 000 µUSD = 4 500 000 µUSD` (US$ 4,50), registrado em `BUDGET_DRY_RUN_CLOUD_PILOT.json`.
- VM .62, domínio DDS 97, agente `pilot-agent` com `--telemetry-jsonl`; chave carregada de `~/.env-openrouter` (modo 0600) por `source` — nunca em argv nem em log.

## Resultado (execuções medidas; warmup excluído)

| Braço | medidos | ok | t_total médio (s) | DP | IC95 | chamadas | tokens/chamada | custo/chamada (µUSD) |
|---|---|---|---|---|---|---|---|---|
| LangGraph | 8 | 7 | 12,81 | 1,29 | ±0,95 | 21 | 665 | 707 |
| MAF | 8 | 6 | 11,82 | 1,72 | ±1,37 | 18 | 635 | 648 |
| DDS (caminho ativo) | 8 | 0 | — | — | — | — | — | — |

- Falhas nos braços Python: `content não é string` (1 em LangGraph, 2 em MAF).
- Falhas no braço DDS: 8/8 com `luna-run rc=1: Error: timeout: 0 workflows concluidos (esperava 1)`.

## Achados (com evidência)

1. **Capacidade de stream insuficiente no caminho ativo.** As respostas reais têm 121–474 chunks (`CLOUD_PILOT_agent_telemetry.jsonl`). O tópico `TaskOutput` tem `KeepLast(64)` e o cache do leitor limita `MAX_CHUNKS_PER_KEY = 256`. No journal de um workflow que falhou (`tools/journal_dump.py`): o nó `a` (168 chunks) conclui; o nó `b` (457 chunks) fica `published` e nunca vira `done`. A montagem de artefato (`assemble_task_output`) detecta o buraco de `seq_num` e **falha o nó de forma tipada** após 20 ticks — sem truncar — e o `luna-run` não conta o workflow como concluído (timeout de 180 s).
2. **Divergência de `max_tokens` entre os braços.** Os braços Python usam `--max-tokens 512` (default do driver); o braço DDS usa o `executor_max_tokens` da política (4096). Observado: ~635–665 tokens por chamada nos Python contra 121–474 chunks no DDS. Sem alinhar, a comparação não é válida.
3. **Uso (tokens/custo) perdido no stream do cliente Rust.** A telemetria do agente mostra `prompt_tokens=0`, `completion_tokens=0` e `cost=None` nas 12 inferências, enquanto os braços Python (não-stream) têm custo real por chamada. O laço de stream do cliente encerra no primeiro `finish_reason`; se o `usage` chegar num chunk posterior, ele não é lido.
4. **`content` nulo no provedor.** O `_parse_completion` do provider Python trata `message.content` não-string como erro; o provedor real devolveu `null` em 3 das 16 execuções medidas dos braços Python.

## O que isso significa para o G19

- O piloto **não** produziu comparação válida entre os três braços: o braço DDS não completa.
- Nenhuma afirmação de equivalência, desempenho ou campanha foi feita.
- Custo real observado nos braços Python: ~0,65–0,71 mUSD por chamada (o teto imposto por chamada é 50 000 µUSD — folga de ~70x).

## Decisões necessárias (não tomadas aqui)

1. Capacidade de `TaskOutput`: aumentar `KeepLast` e `MAX_CHUNKS_PER_KEY` (mudança de contrato/QoS) **ou** coalescer chunks no agente **ou** acumular no runtime a partir do stream.
2. Alinhar `max_tokens` entre os braços (parâmetro do piloto).
3. Corrigir o laço de stream para consumir o `usage` final (tokens/custo por chamada no braço DDS).
4. Tratar `content` nulo no provider Python (erro tipado vs string vazia) — decisão de semântica.
5. Reexecutar o piloto após 1–4.

## Arquivos

- `CLOUD_PILOT_langgraph-seq.jsonl`, `CLOUD_PILOT_maf-seq.jsonl`, `CLOUD_PILOT_dds-seq.jsonl`, `CLOUD_PILOT_manifest.json`, `CLOUD_PILOT_agent_telemetry.jsonl`, `BUDGET_DRY_RUN_CLOUD_PILOT.json`.
