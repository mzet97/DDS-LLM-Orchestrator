# TOKEN_POLICY

## 1. Sete conceitos que não podem ser confundidos

| # | Conceito | Onde vive |
|---|---|---|
| 1 | Janela de contexto do modelo | descoberta de capacidades (REQ-MODEL-001) |
| 2 | Limite máximo de saída do endpoint | descoberta de capacidades |
| 3 | Limite de saída **solicitado** pela aplicação | `AdminPolicy` / perfil |
| 4 | Tokens **efetivamente consumidos** | telemetria (`usage`) |
| 5 | Tokens de raciocínio | telemetria, quando o provedor separar |
| 6 | Orçamento **agregado** do workflow | `intent.max_tokens` (contrato v1) |
| 7 | Orçamento **financeiro** | ledger (REQ-FINOPS-001) |

## 2. Limites independentes (REQ-TOKEN-001)

Nomes propostos (ajustáveis às convenções do crate):

```text
max_output_tokens_per_node
max_planner_output_tokens
max_workflow_output_tokens
max_input_tokens_per_call
max_context_tokens
max_reasoning_tokens
max_retries
max_parallelism
max_workflow_nodes
max_workflow_cost_micro_usd
```

**Regra central:** nenhum limite é derivado de outro de forma implícita. O
teto por nó vem da política; o agregado limita o workflow inteiro; a reserva do
planner é separada (REQ-TOKEN-004).

## 3. Perfis (REQ-TOKEN-002)

| Perfil | Limite por chamada | Observação |
|---|---:|---|
| `standard-16k` | 16 384 | |
| `standard-32k` | 32 768 | padrão operacional dos agentes |
| `extended-64k` | 65 536 | |
| `stress-128k` | 131 072 | só quando o endpoint suportar |
| `model-max` | limite descoberto e autorizado | respeita endpoint e janela restante |

Configuração inicial: agentes até 32 768 por chamada; planner até 16 384.
**Esses limites não autorizam consumo financeiro.**

## 4. Limite efetivo (REQ-TOKEN-003)

```text
efetivo = min(
    solicitado,
    limite de saída do endpoint,
    janela de contexto − tokens de entrada − reserva protocolar,
    agregado restante do workflow,
    orçamento financeiro restante
)
```

No **modo científico**, se o mesmo limite solicitado não puder ser atendido
igualmente pelos três braços, a configuração é **rejeitada antes da execução**.
Nunca reduzir silenciosamente o limite de um único framework.

## 5. Migração versionada

- `AdminPolicy` ganha `policy_revision`.
- `intent.max_tokens` (contrato v1) continua válido e passa a ser lido como
  **teto agregado do workflow** — nenhuma mudança de IDL nesta etapa.
- O teto por nó é campo novo e versionado; conversores antigos continuam
  funcionando (o agregado não desaparece).
- O compilador v2 deixa de calcular `(agregado − planner_tokens)/nós` como
  teto por nó; passa a usar o campo explícito da política, mantendo o agregado
  como limite do workflow.

## 6. Paridade (REQ-TOKEN-005)

Os três braços recebem, na mesma condição experimental: modelo resolvido,
endpoint (quando fixável), temperatura, top-p, limite de saída, política de
raciocínio, streaming, timeout, retries, ferramentas, structured outputs e
formato de mensagens. Seeds são enviadas quando suportadas, **sem** assumir
determinismo do provedor.

## 7. Estado atual e o que muda

Hoje o compilador deriva o teto por nó (`compiler_v2.rs:253-255`), o que
produziu **526** tokens por nó no braço DDS contra **512** por chamada nos
braços Python (medido no piloto 4: 24 de 30 inferências do DDS em 526; 19 de 24
do LangGraph em 512). Esta política substitui essa derivação.
