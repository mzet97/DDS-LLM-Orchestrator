# CLOUD_BUDGET_POLICY

## 1. Princípios

1. **Nenhuma chamada paga sem autorização explícita.** Existência de chave,
   saldo ou configuração de modelo **não** é autorização.
2. **Teto global único** para toda a campanha, com reservas atômicas.
3. **Fail-closed**: na dúvida, bloqueia.
4. **Custo desconhecido nunca vira zero.**

## 2. Teto e perfis (REQ-BUDGET-002, REQ-BUDGET-005)

| Perfil | Orçamento | Finalidade | Estado nesta etapa |
|---|---:|---|---|
| `development` | US$ 0 | desenvolvimento e testes offline | **ativo** |
| `smoke` | desabilitado por padrão | validação real mínima | **não autorizado** |
| `pilot` | configurável | campanha piloto futura | **não autorizado** |
| `confirmatory` | configurável | campanha confirmatória futura | **não autorizado** |

Teto científico global: **US$ 200**. Exemplo de planejamento futuro:
**US$ 170 operacional + US$ 30 de contingência**; a contingência **não** pode ser
usada automaticamente.

## 3. Ledger (REQ-FINOPS-001)

SQLite transacional, um arquivo por campanha, no mesmo host dos processos.
**Proibido** SQLite compartilhado em rede.

```sql
CREATE TABLE campaigns (
  campaign_id TEXT PRIMARY KEY,
  authorized_micro_usd INTEGER NOT NULL,
  created_at_ns INTEGER NOT NULL,
  revision INTEGER NOT NULL
);
CREATE TABLE authorizations (
  authorization_id TEXT PRIMARY KEY,
  campaign_id TEXT NOT NULL,
  profile TEXT NOT NULL,
  granted_micro_usd INTEGER NOT NULL,
  granted_by TEXT NOT NULL,
  granted_at_ns INTEGER NOT NULL
);
CREATE TABLE reservations (
  reservation_id TEXT PRIMARY KEY,
  campaign_id TEXT NOT NULL,
  profile TEXT NOT NULL,
  process_id TEXT NOT NULL,
  holder TEXT NOT NULL,
  reserved_micro_usd INTEGER NOT NULL,
  state TEXT NOT NULL,          -- open | reconciled | released | unknown
  created_at_ns INTEGER NOT NULL,
  settled_at_ns INTEGER
);
CREATE TABLE calls (
  call_id TEXT PRIMARY KEY,
  reservation_id TEXT,
  framework TEXT NOT NULL,      -- dds | maf | langgraph | planner | evaluator
  requested_model TEXT,
  resolved_model TEXT,
  provider TEXT,
  endpoint TEXT,
  input_tokens INTEGER,
  output_tokens INTEGER,
  reasoning_tokens INTEGER,
  cached_tokens INTEGER,
  cost_micro_usd INTEGER,
  cost_status TEXT NOT NULL,    -- known | unknown | estimated
  retry_index INTEGER,
  started_at_ns INTEGER,
  ended_at_ns INTEGER,
  status TEXT,
  error_class TEXT
);
```

Valores monetários em **inteiros de micro-USD**; nunca ponto flutuante.

## 4. Invariante (REQ-FINOPS-002)

```text
confirmed_spend + outstanding_reservations <= authorized_campaign_budget
```

Fluxo antes de qualquer chamada paga: validar autorização → resolver preços →
estimar limite conservador → **reservar atomicamente** → autorizar ou rejeitar →
registrar a requisição → reconciliar o custo após a conclusão.

## 5. Custos desconhecidos (REQ-FINOPS-003)

Falha sem custo informado: **não** registrar zero; manter a reserva ou
reconciliar com evidência confiável; estado `unknown`; reservas incertas não são
liberadas indevidamente.

## 6. Fail-closed (REQ-FINOPS-004)

Bloquear novas chamadas quando: orçamento não puder ser confirmado, ledger
indisponível, preços desconhecidos, teto atingido, autorização ausente, modelo ou
endpoint fora do manifesto, ou reserva impossível. O ledger sobrevive a
reinicialização dos processos.

## 7. Multi-host

Reservas **hierárquicas pré-concedidas** por host/processo (sub-orçamentos com
teto próprio). Se a campanha exigir hosts distintos sem hierarquia, será preciso
um serviço de admissão central — decisão do autor (ver `IMPLEMENTATION_PLAN.md`).

## 8. Estimador (REQ-FINOPS-005)

Evolui `tools/budget_dry_run.py`: número de workflows, chamadas por workflow,
chamadas do planner, tokens de entrada/saída/raciocínio, retries, custo
esperado e conservador, por benchmark/framework/modelo, em cenários otimista,
esperado e conservador, com as premissas explícitas. **Não executa inferência** e
não afirma garantia financeira absoluta.

## 9. Relatório financeiro obrigatório

Saldo conhecido (US$ 10), gasto autorizado nesta etapa (US$ 0), gasto realizado,
chamadas pagas realizadas, teto futuro (US$ 200), estimativas por
cenário/modelo/benchmark, quantidade estimada de workflows, reservas necessárias e
incerteza. Estimativas **não** são medições; não afirmar que o saldo foi
preservado sem evidência externa — demonstrar que nenhum caminho pago foi
autorizado ou executado.
