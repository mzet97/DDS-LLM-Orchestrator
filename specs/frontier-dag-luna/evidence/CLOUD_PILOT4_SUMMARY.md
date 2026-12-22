# Piloto cloud 4 (G19) — 2026-12-09: os três braços completam

## Protocolo (idêntico ao piloto 3, com as correções desta rodada)

VM .62, emenda experimental aprovada, chave do `.env` carregada por `source`
(nunca em argv/log). Modo B, condição `medium` (`z-ai/glm-5.3`), cenário `seq`,
caso `caso-04`, **8 runs medidos + 2 warmup por braço, intercalados**,
`--max-tokens 512`, `--max-retries 5`, planner `mock` no braço DDS, agente
`pilot-agent-4` externo (`--engine cloud`, `--slots 2`), domínio DDS **104**
(limpo). Teto por chamada do driver: 150 000 µUSD.

## Resultado medido (warmup excluído)

| braço | completas | t_total médio (s) | DP | IC95 | mín | máx | custo/chamada (µUSD) | tokens/chamada |
|---|---|---|---|---|---|---|---|---|
| LangGraph | **8/8** | 20,49 | 15,14 | ±10,49 | 13,11 | 57,82 | 679,1 | 652,9 |
| MAF | **8/8** | 15,36 | 1,56 | ±1,08 | 13,71 | 18,18 | 685,4 | 666,9 |
| DDS (ativo) | **8/8** | 17,97 | 2,73 | ±1,89 | 15,45 | 22,59 | 721,4 | 666,3 |

Agente do braço DDS (30 inferências, incluindo warmup): **0 falhas**,
`z-ai/glm-5.3`, 4 757 tokens de prompt, 15 105 de completion,
**21 480 µUSD** no total (US$ 0,021), 716 µUSD por inferência.

Gasto medido dos três braços (sem warmup): **50 062 µUSD ≈ US$ 0,050**; com a
verificação de admissão anterior (10 928 µUSD), o total desta rodada fica em
torno de **US$ 0,06** — muito abaixo do teto de US$ 4,50 do dry-run.

## O que mudou em relação ao piloto 3 (DDS 4/8, journal vazio)

1. **Admissão do workflow** — a semente passou a ser republicada **dentro** do
   laço principal do runtime (até o journal registrar a chamada ao planner).
   Era a causa das 4 execuções sem admissão. Ver `DDS_ADMISSION_FIX.md`.
2. **Capacidade de stream** — `MAX_CHUNKS_PER_KEY` 256 → 8192.
3. **`max_tokens` coerente** entre o intent publicado e a política do adaptador.
4. **Chunk final retido** no stream do cliente OpenRouter (tokens e custo por
   chamada), e `--max-retries` no agente.

## Ressalvas de comparabilidade (importantes)

1. **Teto de tokens assimétrico.** O `max_tokens` do intent é o **teto
   agregado** do workflow (IDL: "teto agregado do workflow") e o compilador
   deriva o teto por nó como `(agregado − tokens do planner) / nós`. O driver
   publica `512 × 3 + 64 = 1600`; com 20 tokens do planner, o teto por nó do
   braço DDS é **526**, não 512. Medido: **24 de 30** inferências do DDS
   terminaram em 526 tokens de completion, contra **19 de 24** do LangGraph em
   512. Os dois braços truncam a maior parte das respostas, mas **não no mesmo
   teto**. Correção possível: campo explícito de teto por nó na política (muda a
   semântica do que o intent publica — decisão do autor).
2. **Montagem de prompt estruturalmente diferente** (já registrada em
   `BASELINE_CLOUD_PARITY.md`): tokens de prompt por nó no DDS 71/164/250 contra
   92/180/249 (LangGraph) e 92/242/311 (MAF).
3. **Outlier no LangGraph:** uma execução de 57,82 s infla a média (20,49 s) e o
   DP (15,14); sem ela a média seria ~15,2 s. Nenhuma causa foi investigada.
4. **`content` nulo do provedor:** não apareceu nesta rodada (todas as
   execuções completaram).
5. **Não é campanha confirmatória:** n = 8 por braço, um único caso, um único
   cenário, planner `mock`, sem repetição independente nem análise
   pareada. **Nenhum vencedor é declarado** e nenhuma conclusão de desempenho,
   custo ou equivalência decorre deste arquivo.

## Arquivos

- `CLOUD_PILOT4_langgraph-seq.jsonl`, `CLOUD_PILOT4_maf-seq.jsonl`,
  `CLOUD_PILOT4_dds-seq.jsonl` — uma linha por execução;
- `CLOUD_PILOT4_manifest.json` — parâmetros do comando;
- `CLOUD_PILOT4_agent_telemetry.jsonl` — uma linha por inferência do agente.
