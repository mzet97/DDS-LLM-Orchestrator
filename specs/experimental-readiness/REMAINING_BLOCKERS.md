# REMAINING_BLOCKERS — 2026-12-09

## 1. Decisões do autor

| # | Bloqueio | Efeito | Opções |
|---|---|---|---|
| 1 | **Endpoint por modelo no lockfile** — 48 provedores medidos para `z-ai/glm-5.3`, com preços e limites distintos | Reprodutibilidade e custo da campanha | fixar um endpoint por modelo; ou aceitar variação e limitar a conclusão |
| 2 | **Tetos de tokens no wire** — hoje só na política (sem IDL) | Paridade entre braços na malha | manter na política; ou instalar `idlc` e levar ao contrato |
| 3 | **Ledger multi-host** — SQLite é single-host por design | Campanha em hosts distintos | reservas hierárquicas pré-concedidas; ou serviço de admissão central |
| 4 | **Seleção final de benchmarks** | Escopo de M6 | decisão do autor e do orientador (ver `BENCHMARK_SELECTION.md`) |
| 5 | **Licenças** — repositório do REALM-Bench não declara licença; licença do artigo do ProtocolBench não confirmada | Incorporar código derivado | pedir autorização aos autores; ou usar apenas workload próprio |
| 6 | **Coalescência de deltas no agente** | Streams >8 192 chunks por task falham (hoje) | coalescer (recomendado); ou elevar o cap com contabilização de memória |
| 7 | **`security.yml` × gates por crate** — a política de workflow exige `--workspace --all-features`, que a unificação de features sabota | CI vermelho | investigar a raiz; ou propor emenda da política **com aprovação** |
| 8 | **Windows: NASM** (`aws-lc-sys`) | `orchestrator-studio` e `studio-ssh` não compilam | instalar NASM; ou trocar o backend |
| 9 | **Margens TOST e aprovação do orientador** | G20 BLOCKED | decisão metodológica |

## 2. Bloqueios técnicos (implementação pendente)

| # | Item | Marco |
|---|---|---|
| 1 | Ligar o ledger ao CLI do agente e do `luna-run` (a ponte existe) | M3 |
| 2 | Estimador por modelo e por benchmark | M3 |
| 3 | Limites de memória por workflow e globais; persistência incremental de artefato | M4 |
| 4 | Observador instrumentado do O-4b + teste de regressão com causa raiz | M4 |
| 5 | Harness de injeção de falhas offline (infraestrutura e serviço LLM) | M4 |
| 6 | Comparar as **requisições enviadas** ao provedor (hoje compara a forma canônica) | M5 |
| 7 | Adaptadores de benchmark com dry-run offline | M6 |
| 8 | Schema de telemetria padronizado (campos do SDD §29) | M7 |

## 3. Itens manuais do autor

- Remover `crates/frontier-runtime/tests/frontier_path.rs.append` (fora do
  versionamento desde `2e35c7f`; o arquivo permanece no disco).
- Rotacionar a chave OpenRouter que apareceu no chat.
- Aplicar `TESE_SECAO_CLOUD_ONLY.md` e `TESE_SECAO_TRABALHOS_RELACIONADOS.md`
  ao `.tex` (não alterado nesta etapa).

## 4. Gates

Ver `gates.json` (ER01–ER28). Estado nesta etapa: **21 PASS, 0 FAIL,
3 BLOCKED (ER14, ER16, ER18), 4 NOT_RUN** (ER19, ER22, ER23, ER24). G19 e G20
permanecem BLOCKED.
