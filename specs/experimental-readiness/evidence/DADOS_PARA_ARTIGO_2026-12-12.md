# Dados para o artigo — 2026-12-12 (recoleta com o código final)

Consolidação do que foi medido e está pronto para uso. Todos os números vêm de
execuções **offline** (servidor determinístico local), sem inferência paga e sem
rede externa. Esta é a recoleta feita depois de todas as correções (dedup no
`seq_gap`, driver e B5).

**Contagem:** cada cenário tem 120 registros = **90 runs medidos (30 por braço)**
+ 30 de warmup; o warmup é excluído da análise. Nos três cenários: **270 runs
medidos + 90 de warmup = 360 registros**, todos concluídos.

## 1. Cenário `seq` (A→B→C)

| Braço | n medido | p50 (s) | p95 (s) | média (s) |
|---|---|---|---|---|
| langgraph | 30 | 0,0998 | 0,1260 | 0,1040 |
| maf | 30 | 0,2509 | 0,2659 | 0,2531 |
| DDS (legado) | 30 | 0,3042 | 0,3534 | 0,3082 |

Δ HL: langgraph → DDS **+0,2028 s** (IC90 0,1969–0,2115); maf → DDS **+0,0516 s**
(IC90 0,0487–0,0614). Dataset: `evidence/exp_offline_3bracos_v2_2026-12-12/`.

## 2. Cenário `forkjoin`

| Braço | n medido | p50 (s) | p95 (s) | média (s) |
|---|---|---|---|---|
| langgraph | 30 | 0,1040 | 0,1365 | 0,1096 |
| maf | 30 | 0,2465 | 0,2824 | 0,2519 |
| DDS (legado) | 30 | 0,2591 | 0,3154 | 0,2603 |

Δ HL: langgraph → DDS **+0,1511 s** (IC90 0,1390–0,1624); maf → DDS **+0,0076 s**
(IC90 −0,0038 a 0,0205) — **o IC cruza o zero: maf e DDS são indistinguíveis**
neste cenário. Dataset: `evidence/exp_offline_forkjoin_2026-12-12/`.

## 3. Cenário `concurrency` (makespan, 4 workflows)

| Braço | n medido | p50 (s) | p95 (s) | média (s) |
|---|---|---|---|---|
| langgraph | 30 | 0,4008 | 0,4449 | 0,4089 |
| maf | 30 | 0,5435 | 0,5851 | 0,5488 |
| DDS (legado) | 30 | 0,6161 | 0,7112 | 0,6205 |

Δ HL: langgraph → DDS **+0,2119 s** (IC90 0,1910–0,2321); maf → DDS **+0,0709 s**
(IC90 0,0519–0,0913). Dataset: `evidence/exp_offline_concurrency_2026-12-12/`.

## 4. O que esses números medem — e o que não medem

- **Medem** o custo de orquestração e transporte do fluxo: encadeamento,
  claim/ownership, publicação e leitura de `TaskOutput`.
- **Não medem** latência de modelo: o backend é determinístico e devolve uma
  fixture mínima.
- O braço DDS medido é o **caminho legado** (`submit-one` por estágio). O caminho
  ativo (`luna-run` + `agent --engine cloud`) **não é exercitável offline**,
  porque exigiria provedor pago.
- As margens TOST (±20 ms) **não estão pré-registradas** (item A4): o veredicto do
  `baselines.analysis` é descritivo e não sustenta afirmação formal de equivalência.
- Entre coletas os números do braço DDS variam (p50 do `seq` foi 0,3693 s numa
  coleta anterior e 0,3042 s nesta): a variação entre runs é real e deve ser
  tratada como tal no artigo.

## 5. Qualidade da medição

- **270 runs medidos + 90 de warmup, todos concluídos** nesta recoleta. A coleta
  anterior (`exp_offline_3bracos_2026-12-12/`) registra o defeito de duplicata
  que já não aparece aqui.
- Os manifestos trazem `dds_output_bytes_peak` (B5): 14160 (`seq`), 28320
  (`forkjoin`) e 84960 (`concurrency`).
- A telemetria do agente segue o schema do SDD §29 (`crates/agent/src/telemetry.rs`),
  com allowlist que impede vazamento de chave, token ou credencial.
- A captura ponta a ponta das requisições por braço não acusou divergência
  (`evidence/exp_offline_capture_2026-12-12/`).

## 6. Reprodutibilidade

```bash
python -m baselines.backends.serve --port 18080 &
agent --agent-id offline-a1 --dds-domain 79 --engine http \
  --allow-local-inference --llama-url http://127.0.0.1:18080 --slots 4 &
python -m baselines.driver --systems langgraph,maf,dds --scenario seq \
  --runs 30 --warmup 10 --case caso-04 --provider llama \
  --llama-url http://127.0.0.1:18080 --model gemma-4-12b --max-tokens 512 \
  --dds-bin <target>/debug/submit-one --dds-domain 79 --out <dir>
python -m baselines.cli report <dir>
python -m baselines.analysis --baseline <dir>/maf-seq.jsonl \
  --comparison <dir>/dds-seq.jsonl
```

## 7. Ainda não medido

- Caminho ativo do braço DDS (exige provedor pago; não autorizado nesta etapa).
- Latência com modelo real (campanha confirmatória, bloqueada por decisão).
- Adaptadores por braço do ProtocolBench (W4 — dependem da seleção do autor).
