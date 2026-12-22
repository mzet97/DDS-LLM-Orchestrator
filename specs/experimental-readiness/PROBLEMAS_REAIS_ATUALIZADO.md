# PROBLEMAS_REAIS_ATUALIZADO — matriz de remediação (M0, 2026-12-09)

Atualização de `PROBLEMAS_REAIS.md` com o estado **verificado** no HEAD e o
vínculo com os gates FIX. Nenhum item é marcado sem evidência.

| # | Problema | Estado atual | Gate | Evidência |
|---|---|---|---|---|
| 1 | Perda de resultados terminais (O-4b) | **aberto** — causa raiz não demonstrada; dois harnesses existem (observador com `publication_handle`, domínio 92; processo real com kill, domínio 93) | FIX06–FIX10 | `specs/905-otimizacao/o4b/`, `crates/agent/tests/o4b_{observer,process}.rs` |
| 2 | Capacidade de streaming | **aberto** — `KeepLast(64)` estrutural + cache 8 192; falha tipada; 9 testes de volume | FIX11–FIX15 | `STREAMING_VALIDATION_REPORT.md`, `workflow-engine/tests/streaming_resilience.rs` |
| 3 | Paridade entre os três braços | **parcial** — teto de tokens resolvido; montagem de prompt do DDS estruturalmente diferente; falta comparar a requisição HTTP real | FIX16, FIX17 | `PARITY_REPORT.md`, `evidence/PARITY_CROSS_ARM.json` |
| 4 | Controle financeiro global | **resolvido nesta etapa** — ledger conectado ao agente e ao `luna-run`; incidente bloqueia admissões; concorrência entre processos e contrato cruzado Rust↔Python verificados | FIX03–FIX05 | `crates/openrouter/src/ledger.rs`, `tests/{ledger_budget,ledger_process,ledger_python_contract}.rs`, `baselines/py/baselines/ledger.py` |
| 5 | Variabilidade de endpoint | **aberto** — 48 provedores para `z-ai/glm-5.3`; lockfile sem endpoint fixado | FIX18, FIX19 | `evidence/model_capabilities.json`, `experimental_lock.json` |
| 6 | Teto de tokens assimétrico | **resolvido** — teto explícito por nó com rejeição | FIX20 | `crates/luna-planner/src/token_policy.rs`, `TOKEN_POLICY_REPORT.md` |
| 7 | CI de segurança × gates por crate | **aberto** — política exige `--workspace --all-features`; SDD autoriza matriz de configurações válidas | FIX21, FIX22 | `.github/workflows/security.yml`, `scripts/ci/check-security-workflows.sh` |
| 8 | Benchmarks: licenças e limites | **aberto** — verificação pronta; licenças individualizadas pendentes; nenhum adaptador | FIX23–FIX27 | `LITERATURE_VERIFICATION.md`, `BENCHMARK_SELECTION.md` |
| 9 | Margens estatísticas e aprovação | **aberto** — margens vazias de propósito; G20 BLOCKED | FIX31 | `STATISTICAL_ANALYSIS_PLAN.md` |
| 10 | Higiene do repositório | **mitigado** — `*.append` no `.gitignore`; staging explícito; sem reescrita de histórico | — | `.gitignore`, `PROBLEMAS_REAIS.md` §10 |

## Itens resolvidos nesta etapa (M1)

1. **Ledger conectado aos caminhos ativos**: `agent` e `luna-run` aceitam
   `--ledger`, `--campaign-id` e `--ledger-profile`; a reserva no ledger é
   autoritativa e **fail-closed** (sem ledger, o processo não sobe).
2. **Obrigatoriedade em campanha**: `TESE_REQUIRE_LEDGER=1` recusa subir com
   engine pago sem ledger.
3. **Incidente financeiro**: custo final acima da reserva abre incidente e
   **bloqueia novas admissões** até reconciliação com evidência.
4. **Concorrência entre processos**: 4 processos × 25 tentativas reservaram
   exatamente o teto de 10 000 µUSD.
5. **Baselines Python** usam o mesmo esquema e invariante
   (`baselines/ledger.py`, 7 testes) e o banco criado pelo Python é lido pelo
   Rust com o mesmo estado (`evidence/ledger_python_contract.db`).
6. **Retries** passam pelo ledger: cada `attempt` do cliente reserva e
   reconcilia.

## O que continua bloqueado

- O-4b (causa raiz), streaming extenso, paridade HTTP, endpoint fixado, CI de
  segurança, licenças e adaptadores, margens estatísticas.
- Ambiente: NASM ausente (3 bloqueios no gate Windows); exclusões de arquivo
  bloqueadas pelo runtime.

## Atualização 2026-12-09 (pós-remediação M1–M8)

A tabela acima é o estado do M0 e fica preservada. Este é o estado
**verificado** depois da remediação:

| # | Problema | Estado em 2026-12-09 | Evidência |
|---|---|---|---|
| 1 | Perda de resultados terminais (O-4b) | **parcial** — causa raiz demonstrada (duas causas); validação de tentativa no consumidor; desfecho terminal quando o requeue não ganha visibilidade; republisher **isolado com vermelho → verde**; confirmação terminal durável (journal + outbox) validada com **kill real**. Abertos: requeue sem ownership (strength 10) e regressão da task travada (duas tentativas frustradas, hipótese registrada) | `O4B_ROOT_CAUSE_REPORT.md`, `O4B_REGRESSION_EVIDENCE.md` |
| 2 | Capacidade de streaming | **resolvido no engine** — tetos de bytes no cache (32 MiB/task, 256 MiB/processo) com rejeição tipada; orçamento de bytes por workflow; **persistência incremental** de chunks no journal (o limite de 8 192 chunks por task deixou de limitar o artefato); coalescência medida com `AgentDds` real (200 → 5 chunks, conteúdo idêntico). Aberto: limite de **memória do cache** por workflow (exigiria `workflow_id` no `TaskOutput`) | `STREAMING_VALIDATION_REPORT.md` |
| 3 | Paridade entre os três braços | **resolvido no offline** — mensagens do engine no formato dos baselines; fixture compartilhada verificada pelos dois lados; comparador com controles negativos. Falta a captura ponta a ponta dos três braços | `PARITY_REPORT.md`, `parity_request.rs` |
| 4 | Controle financeiro global | **resolvido** (M1) | `crates/openrouter/src/ledger.rs` |
| 5 | Variabilidade de endpoint | **resolvido** — lockfile com 5 endpoints fixados por papel (hash `27cee268…`) | `ENDPOINT_LOCK_REPORT.md` |
| 6 | Teto de tokens assimétrico | **resolvido** (M2) | `TOKEN_POLICY_REPORT.md` |
| 7 | CI de segurança × gates por crate | **parcial** — `security.yml` passou a rodar os gates canônicos por crate e a política de workflow foi atualizada (verificador equivalente com 5 controles negativos). Falta um **run real do CI** | `CI_SECURITY_REPORT.md` |
| 8 | Benchmarks: licenças e limites | **parcial** — 71 artefatos com licença individualizada e fonte primária; dois bloqueios P1 (REALM-Bench sem licença; GAIA com cláusula de não re-compartilhar). Seleção e adaptadores pendentes | `BENCHMARK_LICENSES.md` |
| 9 | Margens estatísticas e aprovação | **aberto** — margens TOST vazias de propósito; decisão do autor e do orientador | `STATISTICAL_ANALYSIS_PLAN.md` |
| 10 | Higiene do repositório | **mitigado** — `*.append` no `.gitignore`; staging explícito; sem reescrita de histórico | `.gitignore` |

**Ambiente em 2026-12-09:** NASM ausente (`aws-lc-sys`, 3 bloqueios no gate
Windows); `tools/ws_test.ps1` exige política de execução escopada ao processo;
`run-offline` exige `langgraph`/`agent_framework`, não instalados (instalar
depende de autorização); exclusões de arquivo bloqueadas pelo runtime.
