# DATA_MANAGEMENT_PLAN

## 1. Telemetria por execução (REQ-TELEM-001)

Campos obrigatórios, quando aplicáveis:

```text
campaign_id, experiment_id, benchmark_id, benchmark_case_id, run_id,
framework, framework_version, git_commit, dataset_revision,
workflow_id, task_id, node_id, agent_id, request_id, generation_id,
attempt_id, trace_id, requested_model, resolved_model, provider, endpoint,
catalog_revision, prompt_hash, execution_plan_hash,
input_tokens, output_tokens, reasoning_tokens, cached_tokens,
cost_micro_usd, cost_status,
start_time, end_time, duration, ttft, itl,
queue_time, claim_time, coordination_time,
retry_count, finish_reason, status, error_class
```

Regras:

- Durações com **clock monotônico**; entre máquinas, documentar sincronização e
  incerteza temporal — não calcular latência entre hosts com relógios não
  sincronizados como se fossem precisas.
- **Allowlist**: nunca registrar API keys, tokens de autenticação, segredos,
  credenciais ou conteúdo confidencial. A allowlist atual do
  `agent --telemetry-jsonl` é preservada.

## 2. Manifestos (REQ-REPRO-001)

Por campanha/run: git SHA, estado do working tree, dependências, versões Rust e
Python, versões dos frameworks, versão do CycloneDDS, configuração de QoS,
configuração de processos, SO, CPU, RAM, topologia de rede, hosts, catálogo de
modelos, endpoint, parâmetros LLM, dataset, seeds, planos, hashes, políticas
financeiras e versões dos benchmarks.

Distinguir **reprodutibilidade da configuração** de **determinismo das respostas
remotas** — o segundo não é garantido pelo provedor.

## 3. Exportação

JSONL, JSON, CSV e Parquet quando necessário. Scripts para tabelas e gráficos da
dissertação.

## 4. Retenção e integridade

- Dados de campanha são append-only; correções geram nova revisão.
- Evidências desta etapa ficam em `specs/experimental-readiness/evidence/`.
- Nada é apagado; nada é regravado.

## 5. Estado atual

O `agent --telemetry-jsonl` já emite uma linha por inferência com allowlist
(`request_id`, `generation_id`, `model_resolved`, tokens, custo, TTFT, RTT,
ITL, chunks, falha). O manifesto do `driver.py` cobre parte dos campos; o
schema acima é o alvo.
