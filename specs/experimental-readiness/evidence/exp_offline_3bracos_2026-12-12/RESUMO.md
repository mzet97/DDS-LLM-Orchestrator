# EXP offline — três braços contra o servidor determinístico (2026-12-12)

**Ambiente.** VM .62, venv do harness (`langgraph` + `agent-framework`), servidor
determinístico local em `127.0.0.1:18080`. **Nenhuma inferência paga, nenhuma rede
externa, nenhum DDS fora do host.**

**Braços.** `langgraph`, `maf` e `dds` (modo **legado**: `submit-one` por estágio,
com 2 agentes `agent --engine http --allow-local-inference` no domínio 79).

**Desenho.** Cenário `seq` (A→B→C), caso `caso-04`, `seed_base` 1000, **30 runs +
10 de warmup por braço**, intercalados round-robin; warmup excluído da análise.

## Resultado (tempo total por workflow, em segundos)

| Braço | n | p50 | p95 | média |
|---|---|---|---|---|
| langgraph | 30 | 0,1018 | 0,1160 | 0,1036 |
| maf | 30 | 0,2549 | 0,2788 | 0,2578 |
| dds (legado) | 29 | 0,3506 | 0,3983 | 0,3558 |

Total: **120 runs, 118 concluídos** (`report.json`).

## Diferenças pareadas (Hodges-Lehmann, segundos)

| Comparação | Δ HL | IC 90% |
|---|---|---|
| maf → dds | +0,0936 | 0,0848 a 0,1108 |
| maf → langgraph | −0,1523 | −0,1573 a −0,1511 |
| langgraph → dds | +0,2458 | 0,2388 a 0,2654 |

## Ressalvas obrigatórias para o artigo

1. O backend é o **servidor determinístico local**: o que se mede é orquestração e
   transporte, **não** latência de modelo.
2. O braço DDS medido é o **caminho legado** (um subprocesso `submit-one` por
   estágio). O caminho ativo (`luna-run` + `agent --engine cloud`) **não é
   exercitável offline**, porque exigiria provedor pago.
3. As margens TOST usadas pelo `baselines.analysis` (±20 ms) **não estão
   pré-registradas** (item A4 do checklist). O veredicto `NÃO-equivalente` é
   descritivo e **não** deve ser apresentado como teste formal de equivalência.
4. O braço DDS tem `n = 29` por causa de 2 falhas (abaixo).

## Falhas observadas (defeito a corrigir)

2 runs do braço DDS falharam com:

```
submit-one stage=A rc=1: stream incompleto da task <id>:
esperado seq_num 1, recebido 0 (chunk perdido)
```

As duas ocorrências foram em runs de warmup (`run_index` 9 e outra). O
consumidor esperava `seq_num` 1 e recebeu 0 — ou seja, **um chunk foi perdido ou
reordenado** no caminho `submit-one` → agente → `TaskOutput`. Este é um defeito
real do caminho legado, exposto pela coleta, e está em investigação.

## Reprodutibilidade

- `manifest.json` (cenário, sistemas, runs, warmup, caso, modelo, sementes,
  domínio, versão do Python e diretório de prompts);
- `langgraph-seq.jsonl`, `maf-seq.jsonl`, `dds-seq.jsonl` (uma linha por run, com
  `t_total_s`, `stages`, `stage_timings` e `content_head`);
- `report.json` / `report.md` gerados por `python -m baselines.cli report`.

Comando (VM .62), com o servidor determinístico em `127.0.0.1:18080` e dois
agentes `agent --engine http` no domínio 79:

```bash
python -m baselines.backends.serve --port 18080 &
agent --agent-id offline-a1 --dds-domain 79 --engine http \
  --allow-local-inference --llama-url http://127.0.0.1:18080 --slots 4 &
python -m baselines.driver --systems langgraph,maf,dds --scenario seq \
  --runs 30 --warmup 10 --case caso-04 --provider llama \
  --llama-url http://127.0.0.1:18080 --model gemma-4-12b --max-tokens 512 \
  --dds-bin <target>/debug/submit-one --dds-domain 79 --out <dir>
```
