# REMAINING_BLOCKERS — atualizado em 2026-12-09 (pós-remediação M1–M8)

Esta lista é o ponto de entrada para "o que falta". Os itens marcados como
**resolvido** saíram da pendência nesta sessão; o texto original do M0 foi
substituído pelo estado verificado.

## 1. Decisões do autor

| # | Bloqueio | Estado | Efeito / opções |
|---|---|---|---|
| 1 | **Endpoint por modelo no lockfile** | **resolvido** — 5 endpoints fixados por papel, hash `27cee268…` (`ENDPOINT_LOCK_REPORT.md`) | — |
| 2 | **Tetos de tokens no wire** — hoje só na política (sem IDL) | **aberto** | paridade entre braços na malha; manter na política ou instalar `idlc` e levar ao contrato |
| 3 | **Ledger multi-host** — SQLite é single-host por design | **aberto** | reservas hierárquicas pré-concedidas ou serviço de admissão central |
| 4 | **Seleção final de benchmarks** | **aberto** | decisão do autor e do orientador (`BENCHMARK_SELECTION.md`) |
| 5 | **Licenças** | **parcial** — 71 artefatos individualizados com fonte primária (`BENCHMARK_LICENSES.md`); REALM-Bench **sem licença declarada** e GAIA com cláusula de **não re-compartilhar** | pedir autorização aos autores, reimplementar declarando, ou não versionar o dataset |
| 6 | **Coalescência de deltas no agente** | **parcial** — implementada (opt-in, **default OFF**) e medida com `AgentDds` real (200 → 5 chunks, conteúdo idêntico) | o default para os perfis `extended-64k`/`stress-128k` é decisão do autor |
| 7 | **`security.yml` × gates por crate** | **resolvido** — o job `quality` roda `tools/ws_clippy.sh` / `tools/ws_test.sh` e a política de workflow exige esses comandos | falta um **run real do CI** para confirmar |
| 8 | **Windows: NASM** (`aws-lc-sys`) | **aberto** (ambiente) | `orchestrator-studio` e `studio-ssh` não compilam; instalar NASM ou trocar o backend |
| 9 | **Margens TOST e aprovação do orientador** | **aberto** | decisão metodológica (G20 BLOCKED) |
| 10 | **Identidade de tentativa no requeue (FIX09)** — `TaskOutput` não carrega `retry_count`; duas tentativas do MESMO agente ainda colidem | **aberto** | `seq_num` por tentativa (desenho documentado), `task_id` derivado por retry, campo `attempt` no IDL (exige `idlc`) ou manter e documentar |
| 11 | **`workflow_id` no `TaskOutput`** | **aberto** | permitiria limitar a memória do cache por workflow (hoje o cache limita por task e por processo) |

## 2. Bloqueios técnicos

| # | Item | Estado |
|---|---|---|
| 1 | Ligar o ledger ao CLI do agente e do `luna-run` | **resolvido** (M1): `--ledger`, `--campaign-id`, `--ledger-profile`, fail-closed, `TESE_REQUIRE_LEDGER=1` |
| 2 | Estimador por modelo e por benchmark | **resolvido**: `estimate` roda offline com o lockfile fixado (otimista/esperado/conservador + premissas) |
| 3 | Limites de memória e persistência incremental | **resolvido no engine**: tetos de bytes no cache (32 MiB/task, 256 MiB/processo), orçamento por workflow (256 MiB) e chunks persistidos no journal. Residual: limite de **memória do cache** por workflow (item 11 acima) |
| 4 | Observador instrumentado do O-4b + teste de regressão | **parcial**: observador com `publication_handle`, causa raiz demonstrada (duas causas) e regressão do republisher **isolada com vermelho → verde**. Aberto: requeue sem ownership (strength 10) e regressão da task travada (duas tentativas frustradas, hipótese registrada) |
| 5 | Harness de injeção de falhas offline (infraestrutura e serviço LLM) | **aberto** |
| 6 | Comparar as **requisições enviadas** ao provedor | **parcial**: fixture compartilhada verificada pelos dois lados + comparador com controles negativos; falta a captura ponta a ponta dos três braços |
| 7 | Adaptadores de benchmark com dry-run offline | **aberto** — depende da seleção (item 4) e das licenças (item 5) |
| 8 | Schema de telemetria padronizado (campos do SDD §29) | **aberto** — hoje a telemetria do agente é JSONL com allowlist |
| 9 | `run-offline` do harness | **bloqueado por ambiente**: exige `langgraph` e `agent_framework`, não instalados; instalar depende de autorização. O `report` não foi exercitado |

## 3. Itens manuais do autor

- Remover `crates/frontier-runtime/tests/frontier_path.rs.append` (fora do
  versionamento desde `2e35c7f`; o arquivo permanece no disco — a exclusão é
  bloqueada pelo runtime).
- Rotacionar a chave OpenRouter que apareceu no chat.
- Aplicar `TESE_SECAO_CLOUD_ONLY.md` e `TESE_SECAO_TRABALHOS_RELACIONADOS.md`
  ao `.tex` (não alterado nesta etapa).

## 4. Gates

- `gates_fix.json` (FIX01–FIX35, remediação): **20 PASS, 0 FAIL,
  15 BLOCKED, 0 NOT_RUN** — todos classificados.
- `gates.json` (ER01–ER28, prontidão experimental): ver o arquivo; ER14 e
  ER16 tiveram a evidência atualizada nesta sessão.
- G19 e G20 permanecem BLOCKED (inferência real e campanha não autorizadas;
  margens TOST pendentes).