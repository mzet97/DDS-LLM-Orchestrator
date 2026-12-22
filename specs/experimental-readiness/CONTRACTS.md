# CONTRACTS

## 1. Contratos de wire (inalterados)

19 tópicos DataSpace e 11 de Workflow (5 v1 + 4 v2 + 2 v3) permanecem
byte-idênticos. Nenhuma mudança de IDL nesta etapa.

## 2. Representação canônica (REQ-PARITY-001)

Estrutura independente de framework, com hash estável, usada pelos três braços:

```json
{
  "schema": "canonical-workflow.v1",
  "workflow_id": "...",
  "benchmark_case_id": "...",
  "dag": { "nodes": [ { "node_id": "...", "depends_on": [], "agent_logical_id": "..." } ] },
  "prompts": { "<node_id>": { "system": "...", "user_template": "..." } },
  "messages": [ { "role": "...", "content_hash": "..." } ],
  "tools": [ { "tool_id": "...", "contract_hash": "..." } ],
  "io_contracts": { "<node_id>": { "inputs": [], "outputs": [] } },
  "model_per_node": { "<node_id>": { "requested": "...", "resolved": "..." } },
  "inference_params": { "temperature": 0.0, "top_p": 1.0, "max_output_tokens": 0, "reasoning": "...", "stream": true },
  "retry_policy": { "max_retries": 0, "backoff": "..." },
  "timeouts": { "per_call_s": 0, "per_workflow_s": 0 },
  "completion_criteria": [ "..." ],
  "allowed_resources": [ "..." ]
}
```

Hash: sha256 da serialização canônica (chaves ordenadas, sem campos voláteis).

## 3. Contrato de prompt (REQ-PARITY-002)

A comparação é feita sobre a **requisição efetivamente enviada ao provedor**
(corpo HTTP serializado), não sobre o template. Para cada nó e braço registrar:

- `request_hash` do corpo enviado;
- `prompt_hash` da representação canônica;
- diferença estrutural, quando existir, com **impacto experimental estimado**;
- proibição de normalização que remova conteúdo semanticamente relevante.

## 4. Migração da política de tokens

- `AdminPolicy.policy_revision` (novo).
- `intent.max_tokens` (v1) = **teto agregado do workflow** (semântica mantida).
- Teto por nó = campo explícito da política (novo, versionado).
- Conversores e testes existentes continuam válidos: o agregado não desaparece.

## 5. Contrato do ledger

Ver `CLOUD_BUDGET_POLICY.md` §3 (esquema) e §4 (invariante). O ledger é
contrato interno da campanha; não é tópico DDS.

## 6. Telemetria padronizada

Campos obrigatórios por execução (SDD §29), com allowlist: **sem** chave, token,
segredo, credencial ou conteúdo confidencial. Ver `DATA_MANAGEMENT_PLAN.md`.
