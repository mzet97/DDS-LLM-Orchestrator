# Campanha real com tools MCP — relatório de execução (2026-12-13)

Documento de trabalho: o que foi construído, como foi validado, o que medido e o que ficou pendente.
Branch `candidate/cloud-only-2026-12`. **Nada foi commitado nesta sessão.**

## 1. Contexto e objetivo

O pedido do autor foi sair de uma cadeia sintética A→B→C com frases de uma linha e rodar uma
campanha com **inferência real via API**, **prompts reais**, **agentes reais**, **chamadas MCP reais**
e **problemas reais**, com o braço DDS nos **dois modos** (ativo com planner `openai/gpt-6-luna`
criando o DAG, e legado com `submit-one`), e gasto controlado por ledger fail-closed.

Restrições fixadas:

- inferência paga só via OpenRouter, com opt-in explícito e teto;
- chave só do `.env`/ambiente, nunca em comando, log ou arquivo versionado;
- tools **somente leitura** (o claim do gateway é permanente por `call_id`: reentrega at-least-once
  reexecutaria efeitos de escrita);
- um único host com testes DDS por vez (VM .62).

## 2. O que foi construído

### 2.1 Cliente OpenRouter com function calling — `crates/openrouter`

- `ChatRequest` ganhou `tools`; `ChatMessage` ganhou `tool_calls`/`tool_call_id`
  (omitidos quando ausentes: o wire antigo não muda); `ChatResponse` devolve `tool_calls`.
- `parse_chat_response_lenient` + `chat_lenient`: caminho tolerante a
  `finish_reason=length` (resposta truncada deixa de ser erro), usado nos turnos com tools.
  O caminho estrito continua igual.
- Testes: 49 no crate (lib).

### 2.2 Loop de tools do agente Rust — `crates/agent`

- `tool_loop.rs`: protocolo de turnos (um turno = uma chamada não-streaming com tools; se vierem
  `tool_calls`, executa na ordem do modelo, anexa `assistant.tool_calls` + mensagens `tool`
  correlacionadas e chama de novo). Teto de turnos, soma de tokens, `call_id` determinístico
  (`{request_id}#t{turno}#c{indice}`).
- `CloudTurnModel` (`engine_cloud.rs`): turno não-streaming com telemetria por turno
  (`{request_id}#t{turno}`).
- `DdsToolExecutor` (`dds.rs`): publica `ToolCall.Request` **sem ownership**, faz polling da
  mesma instância até estado terminal (PENDING 0, DENIED 2, EXECUTING 3, COMPLETED 4, FAILED 5) e
  grava telemetria JSONL por chamada (sem argumentos e sem resultado).
- Flags novas no binário: `--tools-file`, `--tool-max-turns`, `--tool-call-timeout-ms`,
  `--tool-telemetry-jsonl`.
- Testes: 54 no crate (lib).

### 2.3 Gateway do braço DDS como cliente MCP real — `crates/mcp-gateway`

- Cliente JSON-RPC 2.0 sobre stdio (`initialize`, `notifications/initialized`, `tools/list`,
  `tools/call`), com timeout por chamada e falha tipada.
- Registro dinâmico das tools anunciadas pelo servidor; sem a flag `--mcp-server` o comportamento
  antigo (tools nativas + stubs) fica intacto.
- Regra única de nomes nos três lados: **barramento = nome MCP com o primeiro `_` virando `.`**;
  **MCP = barramento com todos os `.` virando `_`**. Nome sem correspondência → FAILED, sem adivinhar.
- Testes: 35 sem `dds`, 37 com `dds`; clippy e fmt limpos.

### 2.4 Servidor MCP real + cliente — `baselines/py/baselines/mcp`

- Servidor com o SDK oficial `mcp` (stdio), tools somente leitura:
  `filesystem_read_file`, `filesystem_list_directory`, `filesystem_search_text`; com
  `MCP_DATABASE_URL` registra `database_list_tables`, `database_describe_table`,
  `database_query` (só `SELECT/EXPLAIN/SHOW/WITH…SELECT`, sem múltiplos comandos, LIMIT ≤ 200,
  `statement_timeout` 5 s); com `MCP_REDIS_URL` registra tools de leitura de Redis.
- Cliente assíncrono reutilizável pelos braços Python (`list_tool_defs`, `call`, `aclose`,
  mapeamento de nomes).
- Testes: 42 (protocolo real por subprocesso + validação de somente leitura).

### 2.5 Tool calling nos braços Python — `ports.py` / `providers/openrouter.py`

- `ToolLoopPort`: o laço de turnos roda **dentro da porta**; LangGraph e MAF continuam chamando
  `port.acomplete` sem mudança de topologia. Uso agregado (tokens e custo somados, custo ausente
  permanece `None`), `tool_calls` e `turns` por estágio.
- `OpenRouterClient.achat(messages, tools, tool_choice)`; `acomplete` delega.

### 2.6 Ledger global fail-closed — `providers/openrouter.py` + driver

- Reserva no ledger **antes de qualquer chamada de rede**; sem autorização, sem teto ou com
  incidente aberto, a chamada não acontece. Conciliação com custo real; custo desconhecido vira
  reserva `unknown`, que **continua retendo o teto** (nunca vira zero).
- O planner do modo ativo também entra no mesmo ledger (`--ledger/--campaign-id/--ledger-profile`
  repassados ao `luna-run`).
- Testes: 6 no ledger do cliente (21 com regressão do laço).

### 2.7 Carga real — `baselines/prompts/real`, `fixtures/cases_real.jsonl`, `baselines/tools`

Seis problemas reais sobre artefatos reais do repositório, cinco papéis (analista, revisor crítico,
relator, especialista de corretude, especialista de segurança/dados) e dois scripts
(`make_sandbox.py` com manifesto e `make_tools_file.py`). 24 testes.

1. `real-01` — IDL `OrchestratorV4.idl` × espelho mock de `dds-contract`, campo a campo.
2. `real-02` — `deny.toml` × `.cargo/audit.toml` × o que as 26 crates declaram.
3. `real-03` — condição de corrida no claim e na terminalidade (`claim.rs`, `dds.rs`).
4. `real-04` — flags do binário do agente × documentação do crate.
5. `real-05` — retrato do schema do PostgreSQL (só tools de banco).
6. `real-06` — inventário do Redis (só tools de Redis) — **não executado** (ver pendências).

### 2.8 Política — `crates/policy-engine/policies.json` (v3)

Agentes `camp-a1..a4` autorizados com as tools de leitura; `filesystem.write_file` segue negada
(high risk). 19 testes em `rules`, incluindo o caso novo da campanha.

## 3. Ambiente de execução

- VM .62, domínio DDS 79, um processo por célula (policy-engine + mcp-gateway + agente + driver).
- Duas venvs: harness (`mcp` 1.x, exigido pelo agent-framework) e servidor MCP (`mcp` 2.3.0).
- PostgreSQL da .52 alcançável (usuário **não** superusuário, banco `appdb`); DSN em
  `~/.cache/tese-mcp/db.env` (modo 600), obtida sem expor valores.
- Catálogo da campanha: cópia por célula com `live_requests_enabled = true`; o catálogo versionado
  continua fail-closed.

## 4. Resultados

### 4.1 Rodada 1 (grade legada, 12 turnos, teto que falhava a task)

5 células × 3 braços × (3 runs + 1 warmup). Concluídos: `real-01` 3/3 nos três braços;
`real-02` e `real-03` **0/3 em todos os braços**; `real-04` e `real-05` parciais.
Causa dominante: o estágio do analista batia no teto de 12 turnos e o laço **falhava a task**.

### 4.2 Rodada 2 (grade legada, 16 turnos, teto graceful) — concluída

Cinco células × 3 braços × (3 runs + 1 warmup), 15 runs medidos por braço:

| caso | braço | n | concluídos | mediana (s) | tool calls | custo (US$) |
|---|---|---|---|---|---|---|
| real-01 | langgraph | 3 | 3 | 151,2 | 63 | 0,1838 |
| real-01 | maf | 3 | 3 | 235,2 | 92 | 0,2928 |
| real-01 | dds | 3 | 3 | 160,4 | 87 | 0,2834 |
| real-02 | langgraph | 3 | 3 | 418,2 | 387 | 0,5655 |
| real-02 | maf | 3 | 3 | 431,9 | 341 | 0,5475 |
| real-02 | dds | 3 | 2 | 339,8 | 359 | 0,4080 |
| real-03 | langgraph | 3 | 3 | 599,4 | 353 | 0,5408 |
| real-03 | maf | 3 | 3 | 559,5 | 267 | 0,5466 |
| real-03 | dds | 3 | 2 | 497,1 | 417 | 0,5180 |
| real-04 | langgraph | 3 | 3 | 412,3 | 230 | 0,4091 |
| real-04 | maf | 3 | 3 | 886,7 | 378 | 0,6595 |
| real-04 | dds | 3 | 1 | 669,6 | 358 | 0,7065 |
| real-05 | langgraph | 3 | 0 | 0,1 | 0 | 0,0000 |
| real-05 | maf | 3 | 0 | 0,2 | 0 | 0,0000 |
| real-05 | dds | 3 | 0 | 0,2 | 0 | 0,0000 |

Acumulado: **LangGraph 12/15, MAF 12/15, DDS 8/15**; 1033 / 1078 / 1221 chamadas de tool;
custo US$ 1,70 / 2,05 / 1,92.

`real-05` (caso só de PostgreSQL) falhou nos três braços com **HTTP 402 — pagamento/crédito
recusado** no OpenRouter: o crédito da conta acabou durante a campanha. Não é o teto do ledger
(o ledger estava em ~US$ 10 de um teto de US$ 200). A célula precisa ser repetida depois de
recompor o crédito.

### 4.3 Ledger da campanha

Teto US$ 200,00; confirmado **US$ 10,50**; US$ 1,75 em reservas abertas (uma por célula, de chamadas
em andamento quando o agente é encerrado); 34 reservas de custo desconhecido (retêm o teto por
segurança); saldo US$ 187,75.

## 5. Problemas encontrados e corrigidos

1. **Truncamento assimétrico entre braços** — o cliente Rust tratava `finish_reason=length` como
   erro e derrubava a task; o Python tolerava. O modelo é raciocinador e gasta o teto em raciocínio.
   Correção: turno com tools tolerante (paridade), streaming segue estrito.
2. **Teto de tokens curto** — 1024 → 4096 → 8192 tokens por chamada.
3. **Teto de turnos** — 6 → 12 → 16, e **graceful**: ao atingir o limite, um turno final sem tools
   entrega o que já foi lido, com `cap_hit` marcado, em vez de falhar.
4. **Timeout do `submit-one`** (120 s fixos) cortava estágios com tools → agora vem de
   `--dds-timeout-s` (900 s na campanha).
5. **Fechamento do cliente MCP** quebrava o driver (cancel scope do anyio fechado em outra task) →
   a sessão sobe na task principal e o fechamento é best-effort.
6. **`vm_sync`** não copiava `.cargo/audit.toml`, `README.md` e `AGENTS.md` (comparação de
   caminho com separador do Windows) → corrigido.
7. **Registros contaminados** — a primeira validação ficou misturada em `real-01-legacy` (o driver
   anexa); a grade v2 roda em base separada (`~/.cache/tese-campanha-v2`).

## 6. Pendências

- **Crédito do provedor esgotado (bloqueia `real-05`)**: a última célula falhou com HTTP 402 em
  todos os braços. É preciso recompor o crédito da conta OpenRouter (ou usar outra chave) e repetir
  a célula `real-05`.
- **Modo ativo bloqueado**: o planner `gpt-6-luna` responde, mas a proposta volta com status
  `rejected` e o compilador v2 recusa (`proposta nao esta ready: Rejected`). Nenhuma proposta é
  gravada no journal. Precisa investigar a resposta bruta do planner no adaptador.
- **Caso de Redis (`real-06`)**: o Redis da .51 está parado (pods `Pending` por memória
  insuficiente no nó; NodePort 30379 não responde). Sem decisão do autor, a campanha segue sem ele.
- **Decisão de tamanho**: a grade roda com 3 runs + 1 warmup por célula; dá para aumentar depois.
- Evidência consolidada da base v2 ainda não gerada (a grade não terminou).

## 7. Como reproduzir

```bash
# na VM .62, com o repo sincronizado
CASE=real-01 SYSTEMS=langgraph,maf,dds DDS_MODE=legacy RUNS=3 WARMUP=1 \
  bash specs/frontier-dag-luna/tools/run_campaign.sh
# grade completa
CASES=real-01,real-02,real-03,real-04,real-05 MODES=legacy RUNS=3 WARMUP=1 \
  TOOL_MAX_TURNS=16 bash specs/frontier-dag-luna/tools/run_campaign_all.sh
# consolidação
python specs/frontier-dag-luna/tools/campaign_stats.py ~/.cache/tese-campanha-v2 real-01,...,real-05
bash specs/frontier-dag-luna/tools/collect_campaign.sh
```

Ferramentas de apoio em `specs/frontier-dag-luna/tools/`: `vm_exec.py`, `vm_sync.py`,
`vm_fetch.py`, `vm_copy.py` (copia segura de segredos entre VMs, sem imprimir conteúdo),
`pg_env.py`, `run_campaign.sh`, `run_campaign_all.sh`, `summarize_cell.py`, `campaign_stats.py`,
`collect_campaign.sh`, `inspect_journal.py`, `probe_*.py`.

## 8. Notas de segurança

- Credenciais de SSH e de banco foram informadas no chat pelo autor: **tratadas como comprometidas**;
  nunca reproduzidas em comando, log ou arquivo versionado. Recomenda-se rotacionar após a campanha.
- O homelab isolado não cobre as VMs da campanha (que têm saída para a API) nem o chat.
- O catálogo versionado continua com `live_requests_enabled = false`; o opt-in é por célula, em cópia
  não versionada.
