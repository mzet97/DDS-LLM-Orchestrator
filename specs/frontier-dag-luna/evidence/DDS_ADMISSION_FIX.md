# Admissão do workflow no braço DDS — correção e verificação (2026-12-09)

## Problema medido

No piloto cloud 3 (domínio 101, 8 runs + 2 warmup) o braço DDS completou **4 de 8**
execuções. As 4 falhas tinham **journal vazio**: o workflow nunca era admitido,
o `luna-run` expirava (195 s) e nenhuma inferência era disparada. O agente, no
mesmo período, atendeu 18/18 inferências com custo — ou seja, a falha não era do
agente nem do provedor.

## Causa raiz

Os tópicos da fase 900 (`Workflow.Intent`, `Routing.Decision`) são
`KeepLast(1)` **sem** `DurabilityService`: uma amostra publicada antes de o
reader parear é perdida. A correção anterior republicava a semente em um laço
**antes** do laço principal do runtime — e isso não podia funcionar:

- `EngineRuntime::on_intent` só é chamado dentro do laço principal;
- fora dele, `workflows_summary()` nunca registra a intenção;
- `on_decision` exige intent pendente (`pending_intent_for`, runtime.rs:280) e
  devolve `false` sem ela;
- logo a decisão nunca era publicada e `planner_call` nunca existia no journal.

Medido: **6/6 falhas** no domínio 102 com aquela versão.

## Correção

`crates/frontier-runtime/src/lib.rs`: a republicação passou para **dentro** do
laço principal, no topo de cada iteração, limitada a uma publicação a cada
200 ms, até o journal registrar a chamada ao planner (admissão) ou até 30 s:

1. `Workflow.Request` v2 + `Workflow.TierDirective` v3;
2. `Workflow.Intent` v1;
3. `Routing.Decision` v1 **somente depois** de o runtime já ter registrado a
   intenção daquele workflow.

Idempotência verificada no código: `on_intent` retorna cedo em duplicata
(runtime.rs:253), `on_decision` sai em `AdmitOutcome::Replay` (runtime.rs:366)
e os caches v1 aceitam replay idêntico reemitindo a amostra
(`workflow_space.rs`: `admit_intent` / `admit_decision`).

## Teste automatizado

`crates/frontier-runtime/tests/seed_republish.rs`: um `WorkflowSpaceApi` que
**descarta as primeiras escritas** de intenção e decisão (o equivalente
in-memory de um reader ainda não pareado) e verifica que o journal registra a
chamada ao planner mesmo assim.

- Com a correção: **passa** (5,08 s).
- Controle negativo (revertendo o runtime para o bloco pré-laço): **falha** —
  `workflow nao admitido: a semente nao foi republicada ate a admissao` (20,20 s).
- Suíte do `frontier-runtime`: 26 testes verdes (13 v1 + 10 v2 + 2 de montagem
  + 1 novo); `cargo fmt --all -- --check` e `clippy -D warnings` limpos.

## Verificação em execução (VM .62, domínio 103, agente `verify-agent-103`)

| run | warmup | status | t_total (s) |
|---|---|---|---|
| r000 | sim | completed | 15,84 |
| r001 | não | completed | 16,92 |
| r002 | não | completed | 15,35 |
| r003 | não | completed | 24,61 |
| r004 | não | completed | 18,12 |

**5 de 5 completas** (antes: 4 de 8). Telemetria do agente: 15 inferências
(3 nós x 5 runs), **0 falhas**, `z-ai/glm-5.3`, 2 313 tokens de prompt,
7 690 de completion, 1 687 chunks, **10 928 µUSD** no total (US$ 0,011),
TTFT médio 381 ms.

Journal da execução r000 (`DDS_VERIFY_ADMISSION_journal_r000.db`):
`workflows` com 1 workflow, `attempts` = (a,1,done) (b,1,done) (c,1,done),
3 artefatos com conteúdo e outbox com `publish_task`/`publish_state` — o
oposto do journal vazio das falhas anteriores.

## Ressalva

Esta é uma verificação de **admissão e execução**, não uma campanha
confirmatória: 5 execuções de um caso (`caso-04`, cenário `seq`), planner
`mock`, sem repetição por braço nem análise estatística. Nenhuma conclusão de
latência, custo ou equivalência entre braços decorre deste arquivo.

## Arquivos

- `DDS_VERIFY_ADMISSION_dds-seq.jsonl` — uma linha por execução;
- `DDS_VERIFY_ADMISSION_manifest.json` — parâmetros do comando;
- `DDS_VERIFY_ADMISSION_agent_telemetry.jsonl` — uma linha por inferência;
- `DDS_VERIFY_ADMISSION_journal_r000.db` — journal da primeira execução.
