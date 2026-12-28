# Relatório Consolidado — Campanha 919 Fase A5 (Auditoria de Eventos e Executor Nativo Persistente em Rust)

## Parecer de Página 1

**VEREDITO: PRONTO COM RESTRIÇÕES**

A Fase **A5** realizou a conferência forense independente dos registros brutos da campanha 919 (`A1–A4`), resolveu **100% das inconsistências matemáticas, de transcrição e de escopo apontadas em `Parecer_919_A4.md`**, e implementou e mediu em área isolada o **executor persistente nativo de DAG em Rust (`wf-daemon`)**, validando-o em paridade byte a byte (`15/15` casos nos 3 grafos canônicos com 1 único `DomainParticipant` reutilizado) e em **ensaio controlado de 4 braços em `c = 8` (`30` blocos balanceados, custo adicional US\$ 0,00)**.

O veredito permanece **pronto com restrições** exclusivamente pelas **3 pendências não automatizáveis** (detalhadas em `PENDENCIAS_HUMANAS.md`):
1. **Dupla avaliação humana cega de adequação semântica do `EXP6-B`** (meta $\kappa \ge 0{,}75$ antes do consenso; os indicadores automáticos foram conferidos em `500/500` JSON Schema, `500/500` `matches.qos_profile` e `499/500` `dag_acyclic`).
2. **Medição visual em monitor físico do `EXP12`** (intervalo evento → primeiro quadro correto < 2 s; os registros atuais cobrem 206 testes *headless* e latência de API de `15,48 ms`, além das Figuras 23–25).
3. **Aplicação manual das atualizações no `dissertacao.tex` do Overleaf** pelo autor (seguindo `dissertacao/GUIA_MODIFICACOES_DISSERTACAO_919_A5.md`, preservando *tracking* manual e corrigindo as ocorrências legadas de "classificador de QoS" pela ADR-01).

---

## 1. Respostas Diretas às Quatro Perguntas Centrais da A5

### Pergunta 1 — Os registros originais sustentam os tempos de recuperação pós-falha lógica (`EXT4` / H3)? O que causou as divergências A3 vs. A4?
**SIM — SUSTENTAM INTEGRALMENTE (`30/30` pares válidos + `2/2` controles negativos rejeitados).**
A reconstrução direta de `fontes/ext4_eventos_30pares.jsonl` (extraído de `919-a3/ext4_real/ext4.jsonl` + `ag0/1_timing.jsonl` + `ag0/1.log`, subtraindo inteiros em nanossegundos antes de converter para ms) e a conferência independente por `revisao/Verificar_919_A4.py --h3 pares/h3_pos_falha.csv` comprovaram a causa exata da contradição matemática detectada pelo parecer:
- **Causa raiz:** o arquivo `pares/h3_pos_falha.csv` e o cálculo TOST da A4 (`−147,583 ms`, IC90% `[−147,744; −147,422] ms`, `p_tost = 3,341 × 10⁻⁸⁴`) estavam **corretos e 100% coerentes com a A3**. O erro ocorreu **apenas na prosa digitada manualmente em `RELATORIO_FECHAMENTO_919_A4.md`**, que transcreveu faixas e dispersões erradas (`[9,290; 11,484] ms` para DDS e `±0,213 ms` / `[156,777; 157,841] ms` para MAF).
- **Estatísticas exatas dos eventos reais (`n = 30` pares, mesma exceção lógica em C, zero reexecuções de A/B, zero saídas duplicadas):**
  - **DDS (`c49c109`, `completed_at_ns − created_at_ns` no mesmo host `CLOCK_REALTIME`, corroborado a `≤ 0,143 ms` por `ag*.log`):** mediana **`9,948 ms`**, média **`9,788 ms`**, desvio amostral **`0,375 ms`** (populacional `0,369 ms`), faixa **`[8,910; 10,169] ms`**, `p95` linear **`10,138 ms`**.
  - **MAF 1.18.0 (checkpoint em disco, `CLOCK_MONOTONIC`):** mediana **`157,331 ms`**, média **`157,370 ms`**, desvio amostral **`0,480 ms`** (populacional `0,472 ms`), faixa **`[156,431; 158,701] ms`**, `p95` linear **`158,023 ms`** (coincide exatamente com `157,37 ± 0,48 ms` e `p95 = 158,02 ms` publicados na A3!).
  - **TOST pareado (margem `±500 ms` fixada pelo piloto MAF `n=10`, `α = 0,05`):** **`−147,583 ms`**, IC90% **`[−147,744; −147,422] ms`** (Welch `[−147,769; −147,397] ms`), **`p_tost = 3,341 × 10⁻⁸⁴`** (`rel_err = 0,00e+00` vs. `ttest_1samp`) → **equivalência estatística dentro de `±500 ms`, com tempo substancialmente menor no DDS**.
- **Separação rigorosa de escopos:** `completed_at_ns` marca `DONE` no agente (~`0,3–0,5 ms` antes da recepção no cliente), limitado superiormente pela duração monotônica do estágio C completo no cliente (`19,92 ms` DDS vs. `209,11 ms` MAF, diferença `−189,38 ms`). A morte abrupta de processo (`SIGKILL`, A2, `n=5`/condição) é mantida separada em segundos (`11,78 s` com `lease 10 s` → `4,78 s` com `lease 2 s`).

### Pergunta 2 — Qual é a vantagem medida em `c = 8` (`EXT3` / H2) contra MAF e LangGraph, e qual componente coordena o DAG?
Nos registros primários de `919-a3/ext3_full/` (`360` lotes + `1.350` *workflows* individuais), confirmou-se que cada lote em `c = 8` executou **`8` *workflows* (`24` tarefas de 3 estágios)** — corrigindo a prosa de A4 que havia escrito "24 workflows". Nesse ensaio histórico de A3 (`c49c109`), o componente que coordenou o DAG foi o **caminho híbrido** (`execute_dag_concurrent` em Python sobre o participante Rust persistente `submit-daemon`), alcançando em `n = 30` lotes pareados (todos os pares de MAF e LangGraph exportados em `pares/`):
- **DDS híbrido vs. MAF 1.18.0:** vazão **`8,0836×`** (IC90% `[7,901; 8,270]`, **`+708,36%`** `[+690,11%; +727,04%]`); `p95`/lote **`0,1192×`** (IC90% `[0,1164; 0,1220]`, **`−88,08%`** `[−88,36%; −87,80%]`).
- **DDS híbrido vs. LangGraph 1.2.11:** vazão **`3,2695×`** (IC90% `[3,142; 3,402]`, **`+226,95%`** `[+214,23%; +240,18%]`); `p95`/lote **`0,3006×`** (IC90% `[0,2884; 0,3132]`, **`−69,94%`** `[−71,16%; −68,68%]`).

### Pergunta 3 — Existe um caminho persistente que inicia, coordena e encerra o DAG 100% em Rust?
**Não existia em `c49c109` (`wf-run` abria um `DomainParticipant` frio por invocação, medindo `16,77 wf/s`) — por isso implementamos, testamos e medimos o protótipo isolado `wf-daemon` na Fase A5!**
- **Implementação isolada (`ws-a5-native`, patch `correcoes/wf_daemon_native_a5.patch` sobre `c49c1097b131...`, binário estático `needed_ddsc = 0`, SHA-256 `67c88158ab6df251a9b716d6003406edd107e16a28c6da3f6f17b0455366e3a1`):** `crates/client/src/dag_runner.rs` (validação Kahn de ciclos, escalonador dirigido por dependências em `tokio::task::JoinSet`, montagem canônica de prompts, timeout, cancelamento limpo, descarte imediato de estado) + `crates/client/src/bin/wf_daemon.rs` (um único `Arc<DdsClientDds>` persistente, zero idas ao Python durante o grafo ou o lote).
- **Verificação funcional:** `8/8` testes unitários passando (`cargo test -p client --features dds dag_runner`), `0` avisos no `cargo clippy -- -D warnings`, e **`15/15` casos E2E sobre CycloneDDS real** (`seq_3`, `fork_join_4`, `dag_6_two_joins` com atraso assimétrico `B=5, C=35, E=10 ms`) **byte a byte idênticos** entre `Rust nativo`, `DDS híbrido`, `MAF` e `LangGraph`, comprovando reúso de **1 único `DomainParticipant`**.
- **Ensaio Controlado de 4 Braços (`EXT3-A5-NATIVE`, `c = 8`, `30` blocos balanceados, `8` *workflows*/lote = `24` tarefas, `5 ms`/estágio, `0` erros):**
  - **`dds_rust_native` (`wf-daemon`, protótipo A5):** mediana **`302,37 wf/s`** (média `304,13 wf/s`), `p95` mediano **`26,29 ms`**.
  - **`dds_hybrid` (Python + `submit-daemon`):** mediana **`260,00 wf/s`** (reproduz A3 `264,18 wf/s` a 1,5%), `p95` mediano **`28,47 ms`**.
  - **`langgraph` 1.2.11:** mediana **`82,23 wf/s`**, `p95` mediano **`91,84 ms`**.
  - **`maf` 1.18.0:** mediana **`32,82 wf/s`**, `p95` mediano **`233,06 ms`**.
  - **Contrastes pareados do protótipo Rust nativo (escala log, IC90%):**
    - vs. **MAF:** vazão **`9,3250×`** (`[9,125; 9,530]`, **`+832,50%`**) e `p95` **`0,1110×`** (`[0,1087; 0,1133]`, **`−88,90%`**) — ambos fora das margens a favor do Rust nativo.
    - vs. **LangGraph:** vazão **`3,7394×`** (`[3,612; 3,872]`, **`+273,94%`**) e `p95` **`0,2804×`** (`[0,2704; 0,2909]`, **`−71,96%`**) — ambos fora das margens a favor do Rust nativo.
    - vs. **DDS híbrido:** vazão **`1,1659×`** (`[1,141; 1,192]`, **`+16,59%`**) e `p95` **`0,9196×`** (`[0,8991; 0,9405]`, **`−8,04%`**) — eliminar as idas ao Python acelerou ainda mais o caminho DDS!
  - **Regra de atribuição:** esses números pertencem estritamente ao **protótipo A5 (`wf-daemon`)** e nunca são transferidos retroativamente para `c49c109`. Para estender a comparação nativa além de `c=8`, restam apenas ensaios opcionais de longa duração (15 min) e EXT4 com `wf-daemon`.

### Pergunta 4 — O que pode ir para os Capítulos 5 e 6, e o que depende de outra ação?
Toda a matriz linha a linha está validada em `MATRIZ_RQ_919_A5.csv` (`30` linhas × `14` colunas estritas, `0` linhas irregulares) e no guia pronto para Overleaf `dissertacao/GUIA_MODIFICACOES_DISSERTACAO_919_A5.md`.

---

## 2. Quadro Comparativo A4 vs. A5 (Todas as Divergências Corrigidas)

| Frente | O que A4 informou / errou | Correção verificada na A5 (a partir dos eventos) | Origem |
|---|---|---|---|
| **H3 (`EXT4`) resumo DDS/MAF** | Prosa escreveu DDS `[9,290; 11,484] ms` (incompatível com `±0,375`) e MAF `±0,213` / máx. `157,841` (< `p95 158,02` de A3) | DDS **`[8,910; 10,169] ms`**, `dp = 0,375 ms`, `p95 = 10,138 ms`; MAF **`[156,431; 158,701] ms`**, `dp = 0,480 ms`, **`p95 = 158,023 ms`** (100% igual à A3; TOST `−147,583 ms` confirmado) | Análise de eventos |
| **H2 (`EXT3`) tamanho do lote + LG** | Prosa escreveu "24 workflows/lote" e omitiu pares de LangGraph em `pares/` | **`8` *workflows* (`24` tarefas)/lote**; pares de LangGraph exportados (`3,2695×` vazão, `0,3006×` `p95`) | Código + eventos |
| **Caminho nativo Rust DAG** | Apenas `wf-run` frio (`16,77 wf/s`) + recomendação futura | **Implementado `wf-daemon` (A5)**, `8/8` unit, `15/15` E2E byte-idênticos, **`302,37 wf/s`** em `c=8` (**`9,325×` MAF**, **`+16,6%` sobre híbrido**) | Código + ensaio A5 |
| **`EXP5` *bootstrap* 10k** | Associou o IC agregado `[49,08; 60,91]` à média por execução `+60,76 p.p.` | Agregado **`+54,30 p.p. [49,08; 60,91]`**; por execução **`+60,76 p.p. [53,43; 68,64]`**; `LowCost`/`StreamLike` `+1,75 [0,00; 4,76]` e `+6,67 [0,00; 16,67]` | Análise de eventos |
| **`P3` A1 + Escala + `c16_15min`** | Gráfico A4 plotou `81,90` (era `79,53`), guia citou `242,4→144,6` e misturou 15 min com 3 min | A1 §3.2 **`136,10→79,53→65,03`** (`−52,2%`); A2 base W2 `1.810,4` / dreno `1.832,4 MiB`; escala 3 min separada (`c=16` = `80,3%` de `c=32`); `c16_15min` `499.296` = `499.138` (15 jan.) + `158` borda/dreno | Análise de eventos |
| **`EXP8`** | Citou `184,62 rps` sem distinguir do conjunto principal 915 | Série 915 (`n=30`): **`178,07 req/s`**; piloto 916 bloco 2 (`n=3`): **`184,62 req/s`** (unidade `req/s` ≠ `wf/s`) | Análise de eventos |
| **`EXP6-B`** | Informou `500/500` estrutural omitindo `dag_acyclic` | `500/500` esquema, `500/500` `matches.qos_profile`, **`499/500` `dag_acyclic`** (`exp6-090` rep 0: acentuação em ID de nó, não ciclo) | Análise de eventos |
| **`RHC` CycloneDDS** | Afirmou `977 MiB` em `100k` chaves e `0 B` nos controles | Ensaio real em `n = 10.000` chaves: C1 `8.867.856 B` vs. C2 `3.496.288 B` → excesso **`5.371.568 B` (`5,12 MiB`; `537,16 B/chave`)** + trace `n=1` `inst 1` vs `inst 0` | Análise de eventos |
| **`RxO`** | Redação sugeria `5/5` amostras por célula | Exatamente **4 combinações + 1 controle**, **`1` tarefa verificada por configuração** (`A2→A1` executa no agente mas leitor dá timeout em `4.002 ms`) | Análise de eventos |
| **`pytest` + MAF `c=4`** | Citou "3 workflows" no MAF `c=4` e patches com path absoluto | **`4` *workflows* × `3` estágios** (`25 ms/estágio`): frio `0,742 s`, aquecido `0,641 s > 0,600 s`; patches normalizados (`patch -p1`), `230 passed` pós-patch (`23` bloqueados por `mcp 1.30.0` em `/home/agent/.cache/tese-venv-harness/.../mcp/__init__.py`) | Código + testes |
| **Manifesto A3 `21 vs 18`** | Não explicou diferença de contagem | `SHA256SUMS_A3.txt` contém exatamente **18** itens (7 `manifest.json` + 9 `summary.json` + 2 `perf_*.txt`); registrados em `fontes/auditoria_ambiente_e_21vs18.json` | Auditoria |
| **CSV e Figuras** | `MATRIZ_RQ_919_A4.csv` tinha 12 linhas irregulares; PDFs tinham fontes < 7 pt em 14 cm | `MATRIZ_RQ_919_A5.csv`: **`30` linhas × `14` colunas estritas**; 4 figuras PDF em **`14 cm` nativos com fonte mínima `14,5 pt`** | Engenharia |
