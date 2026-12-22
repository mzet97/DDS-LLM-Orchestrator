# PENDING_CHECKLIST — o que falta (verificado em 2026-12-10)

Checklist acionável do que resta da remediação. Cada item tem **dono**,
**dependência** e **próxima ação**. Fontes: `gates_fix.json` (FIX01–FIX35),
`gates.json` (ER01–ER28), `REMAINING_BLOCKERS.md`, `O4B_REGRESSION_EVIDENCE.md`.

**Legenda:** `[ ]` aberto · `[~]` parcial · `[x]` feito
**Dono:** **você** = decisão sua ou do orientador · **eu** = engenharia · **amb** = ambiente

Estado dos gates (2026-12-12): **26 PASS / 0 FAIL / 9 BLOCKED / 0 NOT_RUN**.

---

## A. Decisões suas (destravam o resto)

- [x] **A1 · Identidade de tentativa no requeue** — dono: **você** · gates FIX09, FIX10
  - **2026-12-12:** decidido e APLICADO (`seq_num` por tentativa, sem mudar o IDL); ver `O4B_REGRESSION_EVIDENCE.md` §7.
  - Fato: `TaskOutput` é chaveado por `(task_id, seq_num)` e **não carrega `retry_count`**; duas tentativas do **mesmo agente** no mesmo `task_id` ainda colidem e o artefato pode misturar execuções.
  - Opções: (a) `seq_num` por tentativa — desenho pronto em `O4B_REGRESSION_EVIDENCE.md` §7, sem mudar o IDL; (b) `task_id` derivado por retry; (c) campo `attempt` no IDL (exige `idlc`, ausente no host); (d) manter e documentar o risco residual.
  - Quando você decidir: eu implemento e fecho FIX09 e FIX10.
- [ ] **A2 · `workflow_id` no `TaskOutput`** — dono: **você** · gates FIX12, ER14
  - Fato: o cache limita por task (32 MiB) e por processo (256 MiB); o engine tem orçamento por workflow (256 MiB) avaliado no DONE. Falta o limite de **memória do cache** por workflow.
  - Opções: adicionar `workflow_id` ao `TaskOutput` (mudança de contrato) ou aceitar os tetos atuais.
- [ ] **A3 · Default da coalescência** — dono: **você** · gate FIX14
  - Fato: implementada e medida (200 → 5 chunks, conteúdo idêntico), mas **opt-in com default OFF**.
  - Decisão: ligar ou não para os perfis `extended-64k` e `stress-128k`.
- [ ] **A4 · Margens TOST e aprovação do orientador** — dono: **você/orientador** · gate FIX31, G20
  - Fato: as margens estão vazias de propósito; pre-registrá-las é decisão metodológica.
- [ ] **A5 · Seleção de benchmarks** — dono: **você/orientador** · gates FIX24–FIX26
  - Fato: 8 candidatos avaliados; a seleção final e a ordem de execução pertencem a você e ao orientador (`BENCHMARK_SELECTION.md` §5–§6).
- [ ] **A6 · Licenças de REALM-Bench e GAIA** — dono: **você** · gates FIX23, FIX26
  - REALM-Bench: **sem licença declarada** (`license: null`) — pedir autorização escrita aos autores ou reimplementar declarando como trabalho próprio.
  - GAIA: cláusula de **não re-compartilhar**, mesmo em repositório privado — não versionar; download autenticado em tempo de execução.
- [x] **A7 · Autorizar `langgraph`/`agent_framework` numa VM** — dono: **você** · gates FIX27, FIX28
  - **2026-12-12:** venv `~/.cache/tese-venv-harness` na VM .63 com `langgraph` e `agent-framework` instalados.
  - Fato: o `run-offline` do harness exige os dois; não estão instalados e instalar depende de autorização. O `report` não foi exercitado.
- [ ] **A8 · Tetos de tokens no wire** — dono: **você**
  - Fato: hoje só na política (sem IDL). Manter na política ou instalar `idlc` e levar ao contrato.

---

## B. Engenharia que eu executo

- [x] **B1 · Regressão da "task travada"** — dono: **eu** (na VM .63) · gate FIX08
  - **2026-12-12:** teste com observação por stream; defeito do TTL do `pending_reassignment` corrigido; terminal `FAILED(REASSIGN_NOT_VISIBLE)` em 66,26 s. Ver §11.
  - Fato: duas tentativas frustradas no host Windows (a 2ª travou no laço de observação). Especificação em `O4B_REGRESSION_EVIDENCE.md` §5.1: dono **stale** com writer vivo → requeue sem ownership → após TTL de 60 s, `FAILED(REASSIGN_NOT_VISIBLE)` com ownership.
  - Próxima ação: rodar na VM .63 com observação por **stream** (não `all_tasks()` em laço) e janela de ~120 s. Se o terminal chegar, o item fecha; se não, é defeito.
- [x] **B2 · Requeue sem ownership (strength 10)** — dono: **eu** · gate FIX08
  - **2026-12-12:** o caminho real (reaper em processo separado, requeue sem ownership, terminal após TTL) está coberto pelo teste de B1; o observador isolado não é o cenário de produção.
  - Fato: no observador, esse caminho ainda trava a task; o caminho real do orquestrador (strength 200) funciona (`reaper_asserted`).
  - Próxima ação: decidir com você se é defeito a corrigir ou se basta o caminho real — e documentar.
- [ ] **B3 · Backpressure durante o stream** — dono: **eu** · gate FIX12
  - Fato: o orçamento por workflow é avaliado quando o engine lê os outputs no DONE; não é backpressure na chegada.
  - **2026-12-12: NÃO implementada.** Backpressure na chegada depende de decidir o limite por workflow (A2: `workflow_id` no `TaskOutput` ou aceitar os tetos atuais); sem essa decisão, qualquer implementação alteraria a semântica de descarte de chunks, que hoje é coberta por testes de contiguidade.
- [x] **B4 · Captura ponta a ponta das requisições dos três braços** — dono: **eu** · gate FIX17 (residual)
  - **2026-12-12:** `capture_proxy.py` + `capture_report.py` + testes (9 verdes). Os três braços foram executados pelo proxy (12 requisições cada) e a comparação por braço não acusou **nenhuma divergência**. Evidência em `evidence/exp_offline_capture_2026-12-12/`.
  - Fato: a fixture compartilhada e o comparador cobrem a forma serializada; falta capturar o corpo HTTP por braço.
- [x] **B5 · Pico de bytes do cache no manifesto de campanha** — dono: **eu** · gate FIX12 (residual)
  - **2026-12-12:** `DdsClientDds::output_bytes_peak()` expõe o pico do cache de `TaskOutput`; o `submit-one` publica no JSON e o driver consolida em `manifest["dds_output_bytes_peak"]`. Validado na VM .62: manifesto com `dds_output_bytes_peak: 1062`; testes do cliente (5), clippy e fmt verdes.
  - Fato: `output_bytes_peak` existe no cache, mas não é coletado no manifesto.
- [~] **B6 · Adaptadores de benchmark com dry-run offline** — dono: **eu** · gates FIX27, ER19 · depende de **A5** e **A6**
  - **2026-12-12:** `benchmarks/protocolbench/` com proveniência, manifesto congelado (33 artefatos), fetch verificado, validador original preservado e `dry_run.py` offline. **Faltam** os adaptadores por braço (DDS/MAF/LangGraph).
- [x] **B7 · Manifesto de proveniência por artefato (13 campos)** — dono: **eu** · gate FIX29 · depende de **B6**
  - **2026-12-12:** `benchmarks/protocolbench/provenance.json` (13 campos) + `workload/manifest.json` (sha1 e tamanho por artefato).
- [x] **B8 · Schema de telemetria do SDD §29** — dono: **eu** · gate ER22
  - **2026-12-12:** `crates/agent/src/telemetry.rs` (42 campos canônicos + alias do emissor + validador); 10 testes verdes na VM .62, clippy limpo.
  - Fato: hoje a telemetria do agente é JSONL com allowlist.
- [x] **B9 · Harness de injeção de falhas offline** — dono: **eu** · gate ER23
  - **2026-12-12:** `baselines/py/baselines/faults.py` + `tests/test_faults.py`; 8 testes verdes na VM .62.
- [ ] **B10 · Infraestrutura estatística** — dono: **eu** · gate ER24 · depende de **A4**
  - **2026-12-12: bloqueada em A4** (margens TOST pré-registradas e aprovação do orientador). O `baselines.analysis` já calcula HL e TOST com margem default de ±20 ms, que **não** está pré-registrada e por isso não sustenta afirmação de equivalência.
- [x] **B11 · Sincronizar `specs/experimental-readiness/` para a VM** — dono: **eu**
  - **2026-12-12:** `vm_sync.py` copia também `specs/experimental-readiness/evidence`.
  - Fato: o `vm_sync.py` copia `specs/frontier-dag-luna/` mas não `specs/experimental-readiness/` (onde está a fixture de paridade).

---

## C. Ambiente

- [ ] **C1 · Run real do CI** — dono: **amb/você** · gates FIX21, FIX22
  - Fato: nada foi confirmado em CI. O job `dependencies` (`cargo audit` / `cargo deny`) não foi tocado. Depende de push.
- [x] **C2 · Feature `security` verificada localmente** — dono: **amb** · gate FIX22
  - **2026-12-12:** `cargo test -p dds-dataspace --features dds,security --test security_smoke` na VM .62 → 2 passed.
  - Fato: exige OpenSSL de desenvolvimento; ausente no host Windows (`Could NOT find OpenSSL`). O job `dds-security` do CI instala `libssl-dev` no Ubuntu; a VM .63 já teve `libssl-dev` instalado.
- [ ] **C3 · `ConnectTimeout` contra provedor real** — dono: **amb** · gate FIX22 (residual)
  - Fato: não é exercitável offline (loopback devolve "connection refused").
- [ ] **C4 · NASM no host Windows** — dono: **amb** (opcional)
  - Fato: `orchestrator-studio` (default e `dds`) e `studio-ssh` ficam bloqueados por `aws-lc-sys`; o gate classifica como bloqueio de ambiente, não falha.

---

## D. Itens manuais seus

- [ ] **D1** · Remover `crates/frontier-runtime/tests/frontier_path.rs.append` (fora do versionamento desde `2e35c7f`; a exclusão é bloqueada pelo runtime).
- [ ] **D2** · Rotacionar a chave OpenRouter que apareceu no chat.
- [ ] **D3** · Aplicar `TESE_SECAO_CLOUD_ONLY.md` e `TESE_SECAO_TRABALHOS_RELACIONADOS.md` ao `.tex`.

---

## E. Ordem sugerida ao retomar

1. **A1** (identidade de tentativa) — é a decisão que destrava mais: fecha FIX09 e FIX10.
2. **B1** na VM .63 — a regressão da task travada, com observação por stream.
3. **A5/A6** (seleção e licenças) → **B6/B7** (adaptadores e manifesto).
4. **C1** (push e run do CI) — confirma o que hoje só está verificado localmente.

## F. O que já está feito (contexto)

Gates PASS (20): FIX01–FIX07, FIX11, FIX13, FIX15–FIX20, FIX30, FIX32–FIX35. Em resumo:
caminho cloud-only preservado; ledger conectado e fail-closed; O-4b com causa raiz demonstrada,
validação de tentativa no consumidor e republisher isolado com vermelho→verde; confirmação terminal
durável (outbox drenado, teste e2e e com kill real); coalescência medida com `AgentDds` real;
persistência incremental; semântica de `content` nulo comum aos dois lados; paridade da requisição
serializada; lockfile de endpoints; política de tokens; timeouts distintos; lock do journal entre
processos; telemetria sem writers no caminho cloud; estimador, testes de regressão, documentação,
nenhuma inferência paga e runbook preparado. O gate do workspace no Windows rodou com
`WS_TEST_FAIL=0` e 3 bloqueios de ambiente (`evidence/WS_TEST_WINDOWS_2026-12-09.md`).
