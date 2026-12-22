# SPEC — Prontidão experimental

## 1. Objetivo

Deixar a infraestrutura experimental **pronta e validada offline** para a
campanha científica, corrigindo os pontos que hoje bloqueiam a validade
experimental, **sem gastar nada** e **sem iniciar campanha**.

## 2. Fases

| Fase | Custo | Estado nesta etapa |
|---|---|---|
| **A — Desenvolvimento** | US$ 0 | **em execução** (testes, fixtures, mocks, dry-runs, validação de manifestos e ledger) |
| B — Smoke real | pequeno | **não autorizada** |
| C — Piloto científico | configurável | **não autorizada** |
| D — Campanha confirmatória | configurável | **não autorizada** |

## 3. Modos experimentais

| Modo | Inferência | Serve para |
|---|---|---|
| **A — execução controlada** | plano congelado, mesmo workload/modelo/prompts/parâmetros/ferramentas/regras | comparação arquitetural principal |
| **B — sistema completo** | entrada comum, planejamento próprio de cada sistema | avaliação do sistema completo (complementar, depende de aprovação) |

Resultados dos dois modos **nunca** são misturados.

## 4. Escopo

**Dentro:** política de tokens; controle financeiro global (ledger); streaming
de respostas longas; paridade entre os três frameworks; recuperação (O-4b);
integração fundamentada de benchmarks publicados; harness; telemetria;
reprodutibilidade; infraestrutura estatística; segurança; documentação e gates.

**Fora:** iniciar campanha; coletar dados pagos; alterar o `.tex`; tocar em
credenciais; operações destrutivas; force-push; renumerar experimentos.

## 5. Restrições

Ver `README.md` (resumo) e `REQUIREMENTS.md` (REQ-ARCH-001..004,
REQ-BUDGET-001..005).

## 6. Critério de pronto

Estado final desejado (não substitui gates reais):

```text
IMPLEMENTATION_READY
OFFLINE_VALIDATED
BENCHMARKS_PREPARED
CLOUD_EXECUTION_DISABLED
PAID_CAMPAIGN_NOT_STARTED
AWAITING_AUTHOR_AUTHORIZATION
```
