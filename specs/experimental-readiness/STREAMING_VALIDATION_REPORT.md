# STREAMING_VALIDATION_REPORT — M4 (2026-12-09)

## 1. Auditoria de limites (REQ-STREAM-001)

Dois limites independentes protegem o pipeline de `TaskOutput`:

| Camada | Limite | Onde | Mutabilidade |
|---|---|---|---|
| DDS (reader) | `KeepLast(64)` por instância, `Reliable(10s)`, `TransientLocal`, `Exclusive` | `crates/dds-dataspace/src/qos.rs:70` | **estrutural** — só muda recriando a entidade |
| Aplicação (cache) | `MAX_CHUNKS_PER_KEY = 8192` por `task_id`; `MAX_TASKS_IN_CACHE = 2048` | `crates/dds-dataspace/src/cache.rs:44` | constante de código |

Outros tópicos relevantes: `Tasks` = `KeepLast(50)`; `AgentRegistry` = `KeepLast(1)` `Shared`.

**Consequência para os novos perfis de geração:** com até 131 072 tokens por
chamada e ~8 tokens por chunk, um stream pode chegar a ~16 384 chunks — acima do
teto do cache (8 192) e muito acima do histórico DDS (64) se o reader atrasar.

## 2. O que foi validado offline (REQ-STREAM-004)

Suíte `crates/workflow-engine/tests/streaming_resilience.rs` (10 testes, feature
`dds`) e `crates/dds-dataspace/tests/cache.rs` (10 testes). Fixtures
**sintéticas**: 1 token ≠ 1 chunk (32 bytes ≈ 8 tokens por chunk).

| Cenário | Resultado |
|---|---|
| 1K / 4K / 16K / 32K / 64K tokens (128–8 192 chunks) | monta o artefato completo |
| 128K tokens (16 384 chunks) a partir do vetor bruto | monta (a montagem não tem teto) |
| janela truncada após despejo do cache | **falha tipada** `SeqGap` — nunca trunca em silêncio |
| chunks duplicados | deduplicados por `seq_num` (último vence) |
| chunks fora de ordem | reordenados |
| buraco na sequência | `SeqGap { expected, got }` |
| chunk final ausente / stream vazio | `NoFinalChunk` |
| stream cortado por reinicialização | `NoFinalChunk` — nenhum artefato parcial |
| streams concorrentes (2 tasks) | montados independentemente |
| >8 192 chunks no cache | despeja os **mais antigos**; o que sobra começa em `seq > 0` |

## 2.1 Envelope de capacidade demonstrado (2026-12-09, com coalescência)

| Volume | Sem coalescência | Com coalescência (target 4 096 B) |
|---|---|---|
| 128K tokens | 16 384 chunks (acima do cache de 8 192) | ~130 chunks |
| 1M tokens (~4 MB) | ~131 072 chunks (inviável) | **< 2 000 chunks** (medido) |

A montagem do artefato também foi validada com um stream de ~1M tokens
(`assembles_a_one_million_token_stream`): conteúdo íntegro, sem truncamento.

**Conclusão:** com a coalescência ligada, o limite deixa de ser o número de
chunks e passa a ser a **vazão do reader** (o `KeepLast(64)` do RHC continua
valendo para readers lentos) e a memória do processo.

## 3. Achado e recomendação

**Achado:** o pipeline **não** suporta hoje streams com mais de 8 192 chunks por
task — o cache despeja os mais antigos e a montagem falha de forma tipada. O
comportamento é seguro (não trunca nem descarta em silêncio), mas é um limite
duro para os perfis `extended-64k` e `stress-128k`.

**Recomendação (decisão do autor):** coalescer deltas no agente — acumular
conteúdo até um limiar de bytes/tempo e publicar chunks maiores, mantendo
`seq_num` contíguo. Isso preserva o contrato (chunks são deltas), reduz a
pressão sobre `KeepLast(64)` e mantém o artefato idêntico. Alternativas:
elevar `MAX_CHUNKS_PER_KEY` com contabilização de memória, ou persistir o
artefato incrementalmente no engine em vez de ler o cache no `DONE`.

**Estado em 2026-12-09:** a coalescência foi implementada no agente
(`crates/agent/src/coalesce.rs`, 9 testes) e é **opt-in**
(`--coalesce-outputs`, **default OFF**) — o default preserva o
comportamento histórico, então o limite de 8 192 chunks por task continua
valendo para quem não liga a coalescência. As duas alternativas
(elevar `MAX_CHUNKS_PER_KEY` com memória contabilizada; persistência
incremental no engine) **não** foram implementadas. Falta a comparação
ligada × desligada com `AgentDds` real (FIX11) e a decisão do autor sobre
o default (FIX14).

## 4. Backpressure e memória (REQ-STREAM-002/003)

- **Já existe:** fila bounded no claim loop do agente (`4×slots`, mínimo 16) com
  backpressure explícita e sem perda silenciosa; falha tipada de stream
  incompleto; dedup/ordem/contiguidade na montagem; `CacheBudgetExceeded` na
  admissão do cache.
- **Implementado em 2026-12-09 (FIX12):** tetos EXPLÍCITOS de bytes no
  cache de `TaskOutput` — `MAX_OUTPUT_BYTES_PER_KEY` (32 MiB por task) e
  `MAX_OUTPUT_BYTES_TOTAL` (256 MiB por processo) — com rejeição de
  admissão **tipada** (a amostra não fica legível e a montagem vira
  `SeqGap`; nunca descarte silencioso), contabilidade por task e global, e
  métrica de **pico** (`output_bytes_peak`). A troca do mesmo `seq_num`
  (dedup) conta líquido, para o dedup não ser barrado pelo próprio chunk.
  O mock `InMemoryDataSpace` espelha os tetos (T-820-07). Evidência:
  `cargo test -p dds-dataspace --features dds --test cache` → 12 passed
  (2 novos: teto por task e teto global + pico); lib 15 passed; clippy
  limpo.
- **Implementado em 2026-12-09 (FIX12, engine):** orçamento de bytes de
  output **por workflow** (`WorkflowOutputBudget`, teto padrão de 256 MiB):
  o cache é chaveado por `task_id`, mas o engine conhece task → workflow;
  cada task é contada **uma vez** (o watcher relê os outputs enquanto o
  stream não está completo) e estourar o teto é **falha tipada do nó** —
  nunca truncar em silêncio. Teste:
  `workflow_output_budget_counts_once_and_is_typed`.
- **Não existe ainda:** limite de **memória do cache** por workflow — o
  `TaskOutput` não carrega `workflow_id`, então o cache só consegue limitar
  por task e por processo (mudança de contrato, mesma classe do FIX09).
- **Implementado em 2026-12-09 (FIX13):** persistência incremental de chunks —
  a tabela `artifact_chunks` do journal guarda cada chunk de `TaskOutput`
  (idempotente por `(workflow, nó, tentativa, seq)`); `tick_collect_outputs`
  roda a cada tick do watcher e a montagem do artefato no `DONE` passa a usar
  o que está **persistido**, não o que o cache ainda retém. Com isso o limite
  de 8 192 chunks por task deixa de ser o limite do artefato: o que o cache
  despejou já está no journal. Teste:
  `artifact_chunks_are_idempotent_ordered_and_per_attempt`.

## 5. Relação com O-4b (REQ-O4B-001)

O-4b permanece **não resolvido** nesta etapa: o republisher de estados terminais
era no-op e a perda está adiante (condição dupla `DONE` + chunk final no cliente;
suspeita de requeue com `ownership strength 200`). A investigação exige observador
instrumentado em processo dedicado — o plano está em
`specs/905-otimizacao/o4b/README.md`. **Não** houve execução nesta etapa.

**Atualização 2026-12-09:** o republisher deixou de ser no-op (republicação
incondicional do terminal por lease + margem, `AGENT_ENSURE_TERMINAL=0`
desliga) e a causa raiz foi demonstrada em
`O4B_ROOT_CAUSE_REPORT.md`; a regressão está em `O4B_REGRESSION_EVIDENCE.md`.
O engine passou a ter confirmação terminal durável (journal + outbox, §6
daquele documento).

## 5.1 Comparação da coalescência ligada × desligada com `AgentDds` real (2026-12-09)

Teste `crates/agent/tests/coalesce_dds.rs` (DDS real, domínios 95 e 96,
inferência simulada, zero gasto): o mesmo workload de **200 deltas de 64
bytes** roda duas vezes — sem coalescência e com `target_chunk_bytes = 4096`.

| Configuração | Chunks publicados | Bytes de conteúdo |
|---|---|---|
| Sem coalescência | **200** (um por delta) | 12 800 |
| Com coalescência | **5** | 12 800 |

Redução de **40×** no número de chunks, com **conteúdo montado idêntico**
e as mesmas garantias verificadas nos dois casos: sequência contígua a
partir de 0, exatamente um `is_final` e o final como último chunk. Era a
limitação registrada do FIX11 ("comparação com `AgentDds` real ainda não
implementada").

O que continua sem medição: `coalescing_delay` (atraso introduzido pela
acumulação) e o pico de memória por workflow — o cache passou a expor
`output_bytes_peak` (FIX12), mas ele não é coletado no manifesto de
campanha.

## 6. Revalidação 2026-12-09 (neste host, offline)

| Suíte | Resultado |
|---|---|
| `cargo test -p workflow-engine --features dds --test streaming_resilience -- --test-threads=1` | 10 passed, 0 failed |
| `cargo test -p dds-dataspace --features dds --test cache -- --test-threads=1` | 10 passed, 0 failed |

Cobertura confirmada: 1K–64K tokens montados; 128K a partir do vetor bruto;
1M tokens montado; janela truncada após despejo do cache → `SeqGap` tipado;
duplicados deduplicados; fora de ordem reordenado; buraco → `SeqGap`;
chunk final ausente e stream cortado por restart → `NoFinalChunk` (nenhum
artefato parcial); streams concorrentes independentes; despejo dos mais
antigos acima de 8 192 chunks; `CacheBudgetExceeded` na admissão.

## 7. Ressalva

Estes testes validam **infraestrutura**. Nenhum deles é resultado científico de
inferência real; nenhum consumiu crédito.
