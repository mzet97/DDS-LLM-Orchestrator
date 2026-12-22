# CONFIRMATORY_CAMPAIGN_RUNBOOK — **NÃO EXECUTAR NESTA ETAPA**

Este runbook documenta os comandos da campanha futura. **Nenhum deles pode ser
executado agora**: as fases B, C e D não estão autorizadas e as chamadas pagas
permanecem desabilitadas.

## 1. Pré-condições (todas obrigatórias)

1. Aprovação formal do orientador (emenda experimental) — hoje **pendente**.
2. Margens TOST pré-registradas para os modos com inferência real — hoje **vazias**.
3. Autorização explícita do autor para gasto, com teto por perfil.
4. `live_requests_enabled = true` no catálogo — hoje **false**; mudar exige
   autorização explícita.
5. Ledger da campanha criado e autorizado (`openrouter::ledger`).
6. Lockfile experimental com endpoint fixado por modelo.
7. G19 e G20 com os subgates correspondentes fechados.

## 2. Preparação (offline, pode rodar hoje)

```bash
# ATENÇÃO: o catálogo é resolvido por caminho relativo ao diretório de
# execução — a partir de baselines/py, `validate` e `dry-run` falham.
# Use a forma da seção 7 (raiz do repositório + PYTHONPATH, ou --catalog).
cd src/rust
PYTHONPATH=baselines/py python -m baselines.cli plan     --profile development --out <dir>
python -m baselines.cli validate --profile development
python -m baselines.cli dry-run  --profile development
python -m baselines.cli estimate --profile confirmatory --lockfile <lock.json>
```

## 3. Fase B — smoke real (requer autorização)

```bash
# 1) autorizar o perfil no ledger (teto explícito)
# 2) habilitar live_requests_enabled = true no catálogo (autorização)
# 3) criar a campanha e a autorização
python -m baselines.cli run --profile smoke --allow-paid-api \
  --campaign-id <id> --budget-micro-usd <teto>
```

## 4. Fase C — piloto científico (requer autorização + estimativa aprovada)

```bash
python -m baselines.cli run --profile pilot --allow-paid-api --campaign-id <id>
python -m baselines.cli report --campaign-id <id> <dir>
```

## 5. Fase D — confirmatória (requer orientador + margens + orçamento)

```bash
python -m baselines.cli run --profile confirmatory --allow-paid-api --campaign-id <id>
python -m baselines.cli report --campaign-id <id> <dir>
```

## 6. Salvaguardas

- O harness **recusa** `--allow-paid-api` no `run-offline` e recusa perfis não
  autorizados.
- O ledger é fail-closed: sem autorização, sem preço ou sem reserva, a chamada
  não acontece.
- Custo desconhecido nunca vira zero; a reserva permanece em `unknown`.
- Relatórios de campanha registram `paid_calls`.

## 7. Verificação offline (2026-12-09)

Os quatro comandos da seção 2 foram executados **offline** (nenhuma chamada
paga, `live_requests_enabled = false`):

| Comando | Resultado |
|---|---|
| `plan --profile development` | grava `plan.json` com hash canônico `49896f83…` |
| `validate --profile development` | `validate: OK` |
| `dry-run --profile development` | `18 chamadas estimadas; nenhuma execucao realizada` |
| `estimate --profile confirmatory --lockfile …` | cenários otimista/esperado/conservador com as premissas explícitas |

**Correção de invocação.** Os comandos resolvem o catálogo por caminho
relativo ao **diretório de execução**: a partir de `src/rust/baselines/py`
(como estava escrito na seção 2) `validate` e `dry-run` falham com
`catalogo ausente: config/models.openrouter.toml`. Execute a partir da raiz
do repositório Rust com o pacote no `PYTHONPATH`, ou passe `--catalog`:

```bash
cd src/rust
PYTHONPATH=baselines/py python -m baselines.cli plan     --profile development --out <dir>
PYTHONPATH=baselines/py python -m baselines.cli validate --profile development
PYTHONPATH=baselines/py python -m baselines.cli dry-run  --profile development
PYTHONPATH=baselines/py python -m baselines.cli estimate --profile confirmatory \
    --lockfile specs/experimental-readiness/evidence/experimental_lock.json --out <dir>

# ou, de qualquer diretório:
python -m baselines.cli validate --profile development \
    --catalog src/rust/config/models.openrouter.toml
```

Evidência gerada em `specs/experimental-readiness/evidence/harness_offline/`.

**`run-offline` não roda neste ambiente.** Ele importa os braços MAF e
LangGraph e falha com `ModuleNotFoundError: langgraph` (nem `langgraph` nem
`agent_framework` estão instalados; `openai` está). Instalar dependências não
está autorizado nesta etapa — o ambiente está congelado em
`src/rust/baselines/py/requirements-frozen.txt`, o que preserva a
reprodutibilidade. Consequência: o `report` (que consome o diretório de
campanha do `run-offline`) também não foi exercitado.

## 7. O que fazer se algo falhar

1. Parar a execução (o ledger bloqueia novas chamadas ao atingir o teto).
2. Registrar o erro tipado e o estado das reservas.
3. Não liberar reservas sem evidência.
4. Reportar ao autor antes de qualquer nova execução.
