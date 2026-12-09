# M6 — Paridade de inferência dos baselines (MAF e LangGraph) via OpenRouter

Data: 2026-12-08. Escopo: adaptar **somente o backend de inferência** dos
baselines para o OpenRouter, preservando a lógica de cada framework, e
registrar a equivalência (e as diferenças) com o braço DDS.

## 1. O que foi feito

| Artefato | Papel |
|---|---|
| `baselines/py/baselines/providers/openrouter.py` | cliente OpenRouter equivalente ao `CloudEngine` Rust |
| `baselines/py/baselines/ports.py` (`OpenRouterPort`) | adapta o cliente à porta uniforme dos baselines |
| `baselines/py/baselines/driver.py` | `--provider {llama,openrouter}`, `--tier`, `--catalog`, `--allow-paid-api`, `--budget-microusd`, `--max-retries`, `--send-seed`; manifesto registra provedor, modelo pedido, tier, hash do catálogo, teto e retries |
| `baselines/py/tests/test_openrouter_provider.py` | 10 testes (unittest, `httpx.MockTransport`): sem rede e sem gasto |
| `evidence/workflow_fixture.json` | DAG congelado + SHA-256 dos prompts + `node_id -> model_id` por condição + hash do catálogo + hash dos casos |

O driver **valida o modelo contra o catálogo**: com `--tier` resolve o ID
literal do tier; sem tier, `--model` precisa estar na allowlist — nenhum
modelo fora do catálogo entra nos baselines.

## 2. Equivalência de adaptadores (Rust × Python)

| Item | `CloudEngine` (Rust) | `OpenRouterClient` (Python) |
|---|---|---|
| Endpoint | `POST /chat/completions` | idem |
| Egress | `https://openrouter.ai/api/v1` (validado) | idem |
| Roteamento do provedor | `require_parameters=true`, `allow_fallbacks=false` | idem |
| Fallback de modelo | proibido; exceção alias móvel (`~`), registrado | idem |
| Stream | `stream_options.include_usage`; `is_final` só na completude | idem |
| Custo ausente | `None` (desconhecido); cobra a reserva | idem |
| Budget | reserva por chamada antes de abrir conexão | idem |
| Retries | só em 429/5xx, `max_retries` (default 2) | idem |
| 402 / 401 | não repete | idem |
| Chave | só ambiente/`.env`, redigida | só ambiente (`OPENROUTER_API_KEY`) |
| Tool calling | não usado | não usado |
| Seed | **não envia** | não envia, salvo `--send-seed` |

## 3. Matriz de versões

| Componente | Versão | Fonte |
|---|---|---|
| Python (venv de campanha) | 3.14.7 | `requirements-frozen.txt` (comentário) |
| Python (host desta rodada) | 3.12.10 | `python --version` |
| httpx | 0.28.1 | `requirements-frozen.txt` e host |
| langgraph / checkpoint / langchain-core | 1.2.11 / 4.2.0 / 1.6.2 | `requirements-frozen.txt` |
| agent-framework (MAF) | 1.18.0 | `requirements-frozen.txt` |
| pytest / scipy | 9.1.1 / 1.18.1 | `requirements-frozen.txt` |
| Catálogo | `models.openrouter.toml` (hash em `workflow_fixture.json`) | repositório |

## 4. Como rodar (sem gastar nada)

```bash
# testes do provider (mock, sem rede)
python -m unittest tests.test_openrouter_provider   # a partir de src/rust/baselines/py

# campanha (exige chave no ambiente + opt-in explícito + teto)
python -m baselines.driver --systems langgraph,maf --scenario seq \
  --provider openrouter --tier medium --allow-paid-api \
  --budget-microusd 500000 --runs 30 --warmup 10 \
  --out ~/.cache/tese-results-cloud/exp2-seq/
```

## 5. Regras de paridade

1. **Mesmo DAG congelado** nos três braços (`workflow_fixture.json`).
2. **Mesmo `node_id -> model_id`** por condição: no modo B todas as etapas
   usam o mesmo modelo; no modo C o mapeamento vem do `execution-plan.v2`
   congelado **antes** da janela cronometrada.
3. **Mesmos prompts e mesmos hashes** (SHA-256 por arquivo no fixture).
4. Se um baseline não puder representar o DAG de forma equivalente, a
   diferença é registrada — não se afirma comparação idêntica.

## 6. Resultado da paridade offline (2026-12-09)

Executada na VM .62 contra o mock determinístico, com o **mesmo modelo** nos
três braços (`z-ai/glm-5.3`, tier `medium` do catálogo):

| Braço | Etapa A | Etapa B | Etapa C |
|---|---|---|---|
| LangGraph | `RESPOSTA-DETERMINISTICA-5bc3dfa3ddc7aa96` | `…-1afe429d6603205a` | `…-4ad0cc932eb1abb7` |
| MAF | idem | idem | idem |
| DDS (`luna-run` + `agent --engine cloud`) | `…-0e294a9d843d8aa3` | `…-79025d9f875e188f` | `…-d1b01f8147630aad` |

- **LangGraph × MAF: byte-idênticos** nas três etapas
  (`evidence/PARITY_OFFLINE.json`, `identical: true`).
- **DDS × Python: NÃO byte-idênticos** — diferença estrutural de montagem de
  prompt (abaixo), não defeito. `evidence/PARITY_CROSS_ARM.json` registra, por
  etapa e por braço, roles, contagem de mensagens, seções de input, rótulos e
  SHA-256 do último conteúdo `user`, além do veredito explícito.
- Os artefatos do braço DDS correspondem ao reply **completo** do mock
  (`dds_artifacts_match_mock_reply: true`) — só verificável depois da correção
  do truncamento descrita abaixo.
- Ferramentas: `tools/parity_offline.py` (braços Python),
  `tools/parity_dds_arm.py --tier medium` (braço DDS),
  `tools/parity_compare.py` (comparação cruzada) e
  `tools/mock_openrouter.py` (mock; registra os prompts recebidos quando
  `MOCK_REQUEST_LOG` está definido — sem mudar o comportamento).

### Diferença estrutural de montagem de prompt

| | Engine DDS | Baselines (`build_messages`) |
|---|---|---|
| Roles | 1 × `user` | `system` + N × `user` |
| Entrada do usuário | embutida no template do nó | `ENTRADA: <texto>` |
| Saídas anteriores | seções `=== input <produtor>.<saída> (sha256 …) ===` (artefatos resolvidos por `input_refs`) | uma mensagem `user` por saída: `ANALISE: …`, `REVISAO: …` |
| Efeito no mock | reply = f(modelo, hash do último conteúdo `user`) → diverge | idêntico entre LangGraph e MAF |

**Não se afirma equivalência byte a byte entre o braço DDS e os braços
Python** (M6: registrar a diferença, não alegar comparação idêntica).

### Defeito real do caminho ativo encontrado e corrigido nesta rodada

O runtime montava o artefato concatenando **apenas** os chunks de `TaskOutput`
com `is_final` — como os engines publicam deltas, toda resposta em streaming
era truncada ao último delta no artefato e no prompt dos nós consumidores.
Corrigido com `assemble_task_output` (dedup por `seq_num`, ordenação,
contiguidade desde 0, exige `is_final`, concatena todos) e falha tipada após
20 ticks sem stream completo; 5 testes unitários + 2 de integração e braço DDS
reexecutado. Detalhes em `notes.md` §I.11.

## 7. Diferenças conhecidas e pendências

- **Braço DDS no driver**: `driver.py --systems dds` usa `submit-one` por
  padrão (caminho legado, inferência local). O **caminho ativo** está disponível
  com `--dds-mode active` (`baselines/systems/dds_active.py`): publica um
  workflow por `luna-run` contra um `agent --engine cloud` EXTERNO no domínio
  informado e lê o journal (conteúdo e hash por nó, `task_id`/estado por
  tentativa, `plan_hash`, telemetria do planner). O encadeamento passa a ser do
  ENGINE — montagem de prompt diferente dos baselines (§6). Validado na VM .62
  contra o mock determinístico: `seq` 2/2 `completed` (~1,56 s), `forkjoin` e
  `serial` 1/1; evidência em `evidence/DDS_ACTIVE_ARM_EXAMPLE.jsonl`,
  `evidence/DDS_ACTIVE_ARM_FORKJOIN.jsonl` e
  `evidence/DDS_ACTIVE_ARM_MANIFEST.json`. Flags novas: `--luna-run-bin`,
  `--dds-planner {mock,luna}`, `--dds-qos-profile`, `--dds-timeout-s`,
  `--dds-max-parallelism`, `--dds-env KEY=VALUE` (repassa ambiente ao
  `luna-run`, ex.: `LD_LIBRARY_PATH` do CycloneDDS).
  **Tokens e custo por chamada**: o journal não os carrega; o agente passou a
  ter `--telemetry-jsonl <arquivo>` (uma linha por inferência, allowlist de
  campos: `request_id`, `generation_id`, `model_resolved`, tokens, custo,
  TTFT, RTT, ITL, chunks, falha — sem chave, sem prompt e sem conteúdo) e o
  driver correlaciona por `task_id` (`{task_id}#{retry}`) com
  `--dds-agent-telemetry <arquivo>`, preenchendo `tokens_*` por etapa e
  `telemetry.totals` por workflow (custo ausente é `None`, nunca zero).
  Validado na VM: 3 nós, 33/21 tokens, 1500 µUSD; evidência em
  `evidence/DDS_ACTIVE_ARM_EXAMPLE.jsonl` e
  `evidence/DDS_ACTIVE_ARM_TELEMETRY.jsonl`.
- **Backoff**: o cliente Rust usa `200 ms << tentativa` com jitter; o Python
  usa `0,2 s × 2^tentativa` sem jitter. Diferença pequena, registrada.
- **Comparação cloud** (chave, teto e decisão de campanha) — status BLOCKED.
- A matriz de versões do ambiente de campanha (venv 3.14.7) não foi
  reexecutada nesta rodada; o host usado é Python 3.12.10.
- **Restrição (P2)**: `TaskOutput` é `KeepLast(64)` + TransientLocal; streams
  com mais de 64 chunks podem falhar tipado se o reader atrasar (nunca
  truncar). Mitigação possível: acumular do stream em vez de ler o cache no
  DONE.
