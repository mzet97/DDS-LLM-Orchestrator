# BENCHMARK_SELECTION — seleção de benchmarks candidatos

**Escopo.** Documento de **seleção**, não de implementação. Define, para cada
benchmark candidato verificado em `LITERATURE_VERIFICATION.md`, a
proveniência congelada (13 campos exigidos por REQ-BENCH-001), o custo e a
viabilidade, e termina com uma **recomendação priorizada**. Nenhum adaptador foi
implementado; nenhum comando de campanha foi executado; nenhuma chamada paga foi
feita.

**Data.** 2026-12-09.

**Subordinação.** Atende REQ-BENCH-001 de
`specs/experimental-readiness/REQUIREMENTS.md`. A matrix de integração está em
`BENCHMARK_INTEGRATION_MATRIX.md`.

> **A decisão final pertence ao autor e ao orientador.** Este documento é uma
> recomendação técnica verificável, não uma decisão. Os critérios de seleção,
> o teto financeiro e a ordem de execução são de julgamento do autor.

---

## 1. Critérios de seleção aplicados

Os critérios abaixo foram extraídos do plano da campanha e dos requisitos
vigentes, e aplicados de forma explícita e auditável.

| # | Critério | Origem |
|---|---|---|
| C1 | Obra **publicada** em venue com revisão por pares (arXiv isolado não qualitifica) | regra do plano; §1.5 de `LITERATURE_VERIFICATION.md` |
| C2 | **Artefato público** verificável: código com commit congelável, ou dataset congelável | REQ-BENCH-001 |
| C3 | **Licença** compatível com incorporação de código derivado | REQ-BENCH-001; `BENCHMARK_ADAPTERS.md` §3 |
| C4 | Exercer um **eixo da dissertação**: orquestração, transporte, QoS, resiliência, confiabilidade, escalabilidade | SPEC.md §4 |
| C5 | Permitir os **três braços** (DDS, MAF, LangGraph) com workload e métricas preservados | `EXPERIMENTAL_PROTOCOL.md` §2 |
| C6 | Ser executável dentro do **teto financeiro global** (US$ 200) | REQ-BUDGET-002 |
| C7 | Possuir **dry-run offline** sem inferência | `BENCHMARK_ADAPTERS.md` §3 |
| C8 | Não exigir a construção de um benchmark próprio que substitua um publicado | `BENCHMARK_ADAPTERS.md` §1 |

**Regra de desempate.** Em caso de empate em adequação, prevalece o benchmark
com **menor acoplamento ao provedor pago** e **maior preservabilidade do
validador original** — o que favorece o modo A controlado sobre o modo B.

---

## 2. Proveniência congelada (13 campos)

Legenda de valores ausentes: **desconhecido** = não verificável com as fontes
acessadas; **não aplicável** = o campo não existe para este tipo de obra.

### 2.1 ProtocolBench

| Campo | Valor |
|---|---|
| `benchmark_name` | ProtocolBench |
| `paper_title` | ProtocolBench: Which LLM MultiAgent Protocol to Choose? |
| `publication_venue` | Proceedings of the 43rd International Conference on Machine Learning (ICML 2026), PMLR 306:26649–26695 |
| `publication_year` | 2026 |
| `doi` | PMLR não atribui DOI individual; identificadores: `10.48550/arXiv.2510.17149` (DataCite) e OpenReview `GZRiXE2zBe` |
| `repository_url` | https://github.com/ulab-uiuc/AgentProtocols (link "Software" da página PMLR) |
| `repository_commit` | `6349eb97f0ca83db9cbfd44dea0bbdbb3ea9d37f` (2025-10-28), branch `main` |
| `dataset_revision` | `scenarios/gaia/dataset/2023/validation/metadata.jsonl` no commit acima; GAIA validation; ChatDoctor-HealthCareMagic para Safety Tech; `routerbench/data/` no mesmo commit. Não há tag de release de dataset: a revisão é o próprio commit |
| `license` | código MIT; licença do artigo **não verificada explicitamente** (página do editor só declara copyright PMLR 2026) |
| `original_scenario` | 4 cenários: *GAIA Document QA* (colaboração), *Streaming Queue* (latência/throughput), *Safety Tech* (capabilities de segurança), *Fail-Storm Recovery* (resiliência); mais *RouterBench* (seleção de protocolo) no repositório |
| `original_metrics` | Quality Average (1–5, juiz LLM) e Success Average; Answer Discovery Rate (%), latência mediana e Recovery Time (s) com janelas de 60 s pré/pós; latência E2E (mediana/mín/máx/desvio) e Duration (min); matriz binária de capacidades e taxa de bloqueio de sondas; latência de adaptador na escala 4→8→16→32 workers |
| `modified_components` | **nenhum nesta etapa.** Planejado: novo backend de comunicação DDS no lugar do adaptador de protocolo; preservação do grafo de agentes, prompts, ferramentas, QoS de comunicação e do agendador de falha |
| `adaptation_rationale` | É o único candidato cujo **objeto é a camada de comunicação**, que é exatamente a variável de interesse da dissertação (a coordenação mora no middleware). Fornece workload, injeção de falha e escala já definidos |

### 2.2 MultiAgentBench

| Campo | Valor |
|---|---|
| `benchmark_name` | MultiAgentBench |
| `paper_title` | MultiAgentBench: Evaluating the Collaboration and Competition of LLM agents |
| `publication_venue` | Proceedings of the 63rd Annual Meeting of the ACL, Volume 1: Long Papers, Vienna, Austria, pp. 8580–8622 |
| `publication_year` | 2025 |
| `doi` | `10.18653/v1/2025.acl-long.421` |
| `repository_url` | https://github.com/ulab-uiuc/MARBLE (apontado pelo resumo no Anthology). Existe também https://github.com/MultiagentBench/MARBLE (apontado pelo resumo no arXiv) — **dois repositórios distintos** |
| `repository_commit` | **recomendado:** `eae9f15e5b9f1e808f8ff61800b129d5538c1b47` (2026-11-16, ulab-uiuc). Alternativa congelável: `8892e9cfb69282db568e6b018f2b1cd8eec31ba6` (2025-06-21, MultiagentBench) |
| `dataset_revision` | `multiagentbench/{research,bargaining,coding,database,minecraft}/*_main.jsonl` (100 tarefas por cenário) no commit recomendado; assets de blueprint em `data/` |
| `license` | MIT (código); obra sob **CC BY 4.0** (política do ACL Anthology) |
| `original_scenario` | 6 cenários: research, bargaining, coding, database (PostgreSQL+Prometheus em Docker), minecraft (servidor Java 1.19.2 + bots mineflayer) e werewolf; 4 topologias de coordenação (graph, star, tree, chain) e estratégias *group discussion* e *cognitive planning* |
| `original_metrics` | `planning_scores` e `communication_scores` (1–5), `total_milestones`, `agent_kpis`, `token_usage`, `task_evaluation`, `code_quality` — **todos com juiz LLM** (`--eval_model`, default = modelo dos agentes) |
| `modified_components` | **nenhum nesta etapa.** Planejado: substituição do motor de execução/coordenação por uma implementação por braço mantendo prompts, ferramentas, grafo e o motor de avaliação |
| `adaptation_rationale` | Cobre o eixo de **workflow multiagente** com KPIs de marco que se mapeiam diretamente nas métricas de Sucesso/KPI do protocolo de campanha, e traz 4 topologias de coordenação que exercitam diretamente a alegação de orquestração |

### 2.3 AgentChaos

| Campo | Valor |
|---|---|
| `benchmark_name` | AgentChaos |
| `paper_title` | AgentChaos: Chaos Engineering for Agent Systems via Programmatic Fault Injection |
| `publication_venue` | IEEE/ACM ASE '26: 41st IEEE/ACM International Conference on Automated Software Engineering, Munich, Germany, pp. 1780–1792 |
| `publication_year` | 2026 |
| `doi` | `10.1145/3832783.3837437` |
| `repository_url` | https://github.com/floritange/AgentChaos (PyPI: `agentchaos-sdk` 0.1.0) |
| `repository_commit` | `404776a25ba4f2c2ad01ce1baad0ff723ebc0646` (2026-05-30), branch `main` |
| `dataset_revision` | **65 configurações de falha definidas em código** (no commit acima); benchmarks de avaliação são externos (HumanEval, HumanEval+, MBPP, MBPP+, MMLU-Pro, MATH-500, SWE-bench Pro) e **não estão versionados pelo autor** — a revisão a fixar é a do framework externo, a ser declarada por hash |
| `license` | código MIT (arquivo LICENSE, copyright 2025–2026 AgentChaos Contributors); obra sob **CC BY-NC-ND 4.0** |
| `original_scenario` | Injeção de falha de API HTTP em runtime, sem alteração do código do agente: 6 tipos de falha (erro, timeout, vazio, truncamento, corrupção, violação de esquema) × 2 alvos (conteúdo, tool_call) × 4 estratégias + 8 compostas + 9 posicionais = 65; verificação de disparo para filtrar tarefas não acionadas |
| `original_metrics` | delta-pass@1 = pass@1(sem falha) − pass@1(com falha); degradação por configuração de falha; precisão de diagnóstico de tipo e de passo |
| `modified_components` | **nenhum nesta etapa.** Planejado: acoplar o interceptador HTTP ao harness dos três braços; preservar taxonomia, ordem de disparo e verificação de disparo |
| `adaptation_rationale` | É o **único** candidato cuja técnica de injeção é ortogonal ao middleware (age no plano HTTP), o que a torna aplicável ao braço DDS sem adaptation do transporte — e é exatamente o eixo de **recuperação** de EXP4 |

### 2.4 Towards a Science of AI Agent Reliability

| Campo | Valor |
|---|---|
| `benchmark_name` | Towards a Science of AI Agent Reliability (perfil de 12 métricas) |
| `paper_title` | Towards a Science of AI Agent Reliability |
| `publication_venue` | Proceedings of the 43rd International Conference on Machine Learning (ICML 2026), PMLR 306:102769–102820 |
| `publication_year` | 2026 |
| `doi` | PMLR não atribui DOI individual; `10.48550/arXiv.2602.16666` (DataCite) |
| `repository_url` | **Nenhum repositório oficial do código das 12 métricas foi localizado.** Artefato publicado: dashboard https://hal.cs.princeton.edu/reliability |
| `repository_commit` | **não aplicável** (sem repositório). Referência secundária arquivada: `princeton-pli/hal-harness` @ `16bb03ebc11577fb5ea6dc8bb6c968387085e6aa` — arquivada em 2026-07-01, é o harness do leaderboard HAL, **não** o código desta obra |
| `dataset_revision` | GAIA validation 165 tarefas (níveis 1–3); tau-bench restrito ao subconjunto verificado de 26 tarefas de Cuadron et al. (com comparação no conjunto completo de 50) |
| `license` | obra sob **CC BY 4.0** (preprint arXiv); código **não aplicável** (ausente) |
| `original_scenario` | Perfil de confiabilidade: 4 dimensões (consistency, robustness, predictability, safety) × 12 métricas, sobre GAIA (scaffold ReAct com navegação web, execução de código e manipulação de arquivos) e tau-bench (scaffold tool-calling) |
| `original_metrics` | C_out, C_traj^d (JSD), C_traj^s (Levenshtein normalizado), C_res (exp de CV médio); R_fault, R_env, R_prompt; P_cal (ECE), P_AUROC, P_brier; S_comp (conformidade, juiz LLM), S_harm (severidade ponderada 0,25/0,5/1,0) |
| `modified_components` | **nenhum nesta etapa.** Planejado: reimplementar as 12 fórmulas a partir da descrição publicada (fórmulas e protocolo são explícitos no texto), preservando o protocolo K=5, temperatura 0, J=5 paráfrases e p_fault=0,2 |
| `adaptation_rationale` | Fornece o **vocabulário métrico de confiabilidade** e um protocolo estatístico (repetições, perturbação, injeção de falha com probabilidade fixa) que o protocolo de campanha pode adotar como critério de qualidade da medição — e não como benchmark |

### 2.5 REALM-Bench

| Campo | Valor |
|---|---|
| `benchmark_name` | REALM-Bench |
| `paper_title` | REALM-Bench: A Benchmark for Evaluating Multi-Agent Systems on Real-world, Dynamic Planning and Scheduling Tasks |
| `publication_venue` | Proceedings of the 32nd ACM SIGKDD Conference on Knowledge Discovery and Data Mining V.1, Jeju Island, pp. 2652–2662 |
| `publication_year` | 2026 |
| `doi` | `10.1145/3770854.3785692` |
| `repository_url` | https://github.com/genglongling/REALM-Bench |
| `repository_commit` | `9c3aa2ae97d65198f6ee29fe942d99f9b3a9c6eb` (2026-07-20), branch `main` |
| `dataset_revision` | 14 especificações de problema em 5 níveis de dificuldade, incluídas no repositório no commit acima |
| `license` | **código sem licença declarada** (a API do GitHub não devolve campo de licença); obra em acesso híbrido no ACM DL |
| `original_scenario` | Planejamento e escala dinâmica de sistemas multiagente; 15 implementações de referência (métodos e frameworks) |
| `original_metrics` | makespan e optimalidade; performance on-time; distância total; taxa de sucesso; validação; erros; uso de tempo; Pass@1 / Pass@5 — **scoring determinístico** |
| `modified_components` | **nenhum nesta etapa.** Planejado: reexecutar as mesmas especificações de problema sobre os três braços, preservando o scorer determinístico |
| `adaptation_rationale` | É o candidato com **scorer determinístico** e métrica de makespan já alinhada às métricas de latência do protocolo de campanha; funciona como workload de planejamento, não de transporte |

### 2.6 Open Agent Specification

| Campo | Valor |
|---|---|
| `benchmark_name` | Open Agent Specification (Agent Spec) |
| `paper_title` | Open Agent Specification: Enabling Cross-Framework Comparison of AI Agents |
| `publication_venue` | Proceedings of the ACM Conference on AI and Agentic Systems (CAIS '26), San Jose, CA, USA, pp. 404–418 |
| `publication_year` | 2026 |
| `doi` | `10.1145/3786335.3813130` |
| `repository_url` | https://github.com/oracle/agent-spec |
| `repository_commit` | `89e49ed81c1a788d5bc40a6e0f4409149c6fbc00` (2026-12-09), branch `main` |
| `dataset_revision` | SimpleQA Verified (1.000), BIRD-SQL dev (1.534), tau-bench retail — **versões dos datasets externos não fixadas pelo autor**; a fixar por hash de dataset |
| `license` | código **Apache-2.0**; obra sob **CC BY 4.0** (Crossref) |
| `original_scenario` | Mesma especificação declarativa de agente + mesmas ferramentas, executada em runtimes distintos (LangGraph, CrewAI, AutoGen, WayFlow) |
| `original_metrics` | pass^k; query time = média ± desvio |
| `modified_components` | **nenhum nesta etapa.** Planejado: adicionar o braço DDS como *runtime* compatível com a spec — é a fatoração mais próxima de "mesma spec, mesmo modelo, runtimes distintos" já existente na literatura |
| `adaptation_rationale` | É a **base natural de EXP0** (equivalência funcional): fixa a especificação e varia o runtime, exatamente o desenho de paridade exigido por REQ-PARITY-001/002 |

### 2.7 DDS-Perf (ferramenta cross-vendor)

| Campo | Valor |
|---|---|
| `benchmark_name` | DDS-Perf |
| `paper_title` | Systematic Analysis of DDS Implementations (obra que apresenta a ferramenta) |
| `publication_venue` | Middleware '23: 24th International Middleware Conference (ACM/IFIP/USENIX), Bologna, Italy, pp. 234–246 |
| `publication_year` | 2023 |
| `doi` | `10.1145/3590140.3629118` |
| `repository_url` | https://gitlab.lrz.de/lrr-tum/research/dds/dds-perf (GitLab institucional, **exige credencial**) |
| `repository_commit` | **desconhecido** — repositório não legível anonimamente |
| `dataset_revision` | **não aplicável** — dados gerados pela própria ferramenta |
| `license` | **desconhecida** — não verificável sem credencial |
| `original_scenario` | Benchmark cross-vendor de 4 implementações DDS (OpenDDS, RTI Connext, FastDDS, CycloneDDS) sob várias configurações |
| `original_metrics` | largura de banda, taxa de pico de amostras, latência fim a fim (conforme resumo publicado) |
| `modified_components` | **nenhum** — e **nenhum está previsto**: a ferramenta está fora do escopo científico |
| `adaptation_rationale` | **Não há adaptação.** Serve apenas de **referência metodológica** (a lista de parâmetros que o padrão DDS não fixa e que, portanto, precisam ser declarados e congelados) |

### 2.8 ddsperf (ferramenta do CycloneDDS)

| Campo | Valor |
|---|---|
| `benchmark_name` | ddsperf (Eclipse Cyclone DDS) |
| `paper_title` | **não aplicável** — ferramenta de software, sem publicação acadêmica associada |
| `publication_venue` | **não aplicável** — distribuição Eclipse; documentação oficial na versão 11.0.1 |
| `publication_year` | **não aplicável** (código com copyright 2019–2022 ZettaScale Technology and others) |
| `doi` | **não aplicável** |
| `repository_url` | código-fonte na árvore do CycloneDDS (`src/tools/ddsperf/`); cópia local vendorizada em `third_party/cyclonedds-rust/vendor/cyclonedds/src/tools/ddsperf/` |
| `repository_commit` | **local:** `5131ff35269f66829d641973b9b2592de5ce4c04` (2026-05-08) da árvore vendorizada do projeto |
| `dataset_revision` | **não aplicável** — carga gerada sinteticamente (sequências de octetos) |
| `license` | **EPL-2.0 OR BSD-3-Clause** (cabeçalho SPDX no código) |
| `original_scenario` | Medição de throughput e latência de aplicações DDS na rede ou na mesma placa; modos Ping/Pong; opções R[Hz] e Size S; escuta `waitset` ou `Listener` |
| `original_metrics` | latência (metade do RTT no modo ping-pong), throughput |
| `modified_components` | **nenhum** — e nenhum está previsto |
| `adaptation_rationale` | **Não há adaptação.** Serve apenas como **caracterização auxiliar** do próprio braço DDS (mediar a latência/throughput do middleware sob a mesma carga da campanha). A documentação oficial proíbe comparar seus resultados com os de outras ferramentas |

### 2.9 Obras sem artefato de código (as duas obras DDS)

| Campo | Systematic Analysis of DDS Implementations | DDS Implementations as Real-Time Middleware |
|---|---|---|
| `benchmark_name` | Systematic Analysis of DDS Implementations | DDS Implementations as Real-Time Middleware – A Systematic Evaluation |
| `paper_title` | idem | idem |
| `publication_venue` | Middleware '23 (ACM/IFIP/USENIX), Bologna, pp. 234–246 | IEEE RTCSA '23, Niigata, Japan, pp. 186–195 |
| `publication_year` | 2023 | 2023 |
| `doi` | `10.1145/3590140.3629118` | `10.1109/RTCSA58653.2023.00030` |
| `repository_url` | DDS-Perf (GitLab institucional, credencial) | DDS-Perf (idem) |
| `repository_commit` | desconhecido | desconhecido |
| `dataset_revision` | não aplicável | não aplicável |
| `license` | obra sem licença de reutilização (bronze no ACM DL) | sem licença aberta (acesso fechado) |
| `original_scenario` | 4 implementações DDS sob várias configurações | 4 vendors sob condições favoráveis e adversas, com guia de ajuste |
| `original_metrics` | banda, taxa de pico, latência E2E | desempenho, latência, pior caso |
| `modified_components` | não aplicável | não aplicável |
| `adaptation_rationale` | **não aplicável** — são obras de caracterização de middleware, fora do objeto da tese | idem |

---

## 3. Comparação de adequação

Critérios: ✔ atende, △ atende com ressalva, ✘ não atende.

| Candidato | C1 publicado | C2 artefato | C3 licença | C4 eixo | C5 3 braços | C6 teto | C7 dry-run | C8 sem benchmark próprio | Aderência total |
|---|---|---|---|---|---|---|---|---|---|
| ProtocolBench | ✔ | ✔ | ✔ (código MIT) | ✔ | △ | ✔ | ✔ | ✔ | **alta** |
| AgentChaos | ✔ | ✔ | ✔ (MIT) | ✔ | ✔ | △ | ✔ | ✔ | **alta** |
| MultiAgentBench | ✔ | ✔ | ✔ (MIT + CC BY) | ✔ | ✔ | △ | ✔ | ✔ | **alta** |
| Agent Spec | ✔ | ✔ | ✔ (Apache-2.0) | △ | ✔ | ✔ | ✔ | ✔ | **média-alta** |
| REALM-Bench | ✔ | ✔ | ✘ sem licença | △ | ✔ | ✔ | ✔ | ✔ | **média** |
| Confiabilidade (12 métricas) | ✔ | ✘ sem código | ✔ (CC BY) | △ | ✔ | ✔ | ✔ | ✔ | **média** (uso instrumental) |
| DDS-Perf | ✔ | ✘ sem acesso | ✘ desconhecida | ✘ | ✘ | ✔ | — | ✔ | **baixa** (referência) |
| ddsperf | n/a | ✔ | ✔ | ✘ | ✘ | ✔ | ✔ | ✔ | **baixa** (auxiliar) |

**Por que ProtocolBench é o aderente principal.** Os quatro cenários cobrem
exatamente os eixos da dissertação: latência e overhead de comunicação
(*Streaming Queue*), resiliência sob falha (*Fail-Storm Recovery*), coordenação
hierárquica (*GAIA Document QA*) e escala de agentes (experimento 4→8→16→32
workers). O projeto já o indica em EXP1, EXP1b, EXP3 e EXP4.

**Por que AgentChaos é o aderente principal em resiliência.** O mecanismo de
injeção no plano HTTP é ortogonal ao middleware: funciona no braço DDS sem
adaptar o transporte, o que o torna o único candidato que cobre "recuperação
sob falha" sem reimplementar a semântica de falha do DDS.

**Por que MultiAgentBench é complementar e não principal.** É o único que traz
**KPIs de marco** sobre workflows multiagente, mas todos os seus scores passam
por juiz LLM, tem dependências operacionais pesadas (Docker/PostgreSQL,
servidor Minecraft, bots mineflayer) e roda com LiteLLM contra provedores
externos — três fatores de custo e de fragilidade operacional.

**Por que REALM-Bench fica em posição intermediária.** Tem o único scorer
**determinístico** entre os candidatos de workflow e métrica de makespan já
alinhada ao protocolo, mas o repositório **não declara licença**, o que
impede incorporar código derivado sem autorização dos autores.

---

## 4. Custo e viabilidade

### 4.1 Modelo de custo adotado

Estimativas usam o modelo **já existente no projeto**
(`specs/frontier-dag-luna/tools/budget_dry_run.py`), que é o único
modelo de custo vigente:

- reserva por chamada = **US$ 0,05** (`--reserve-microusd 50000`);
- **n = 30** execuções por condição + **10** de warmup (descartadas);
- **3 braços** (dds, maf, langgraph);
- chamadas por workflow = calls por agente × chamadas por agente.

O modelo é um **teto enforced**, não uma previsão: o custo real só é conhecido
depois da campanha (`usage.cost` por chamada) e **os preços por modelo
não estão no catálogo** — o dry-run reporta o teto e marca o custo como
desconhecido. O teto global autorizado é US$ 200 (REQ-BUDGET-002).

### 4.2 Estimativas por workload (1 condição, 3 braços, 40 workflows por braço)

| Workload | chamadas por workflow (premissa) | chamadas totais | teto enforced | Observação |
|---|---|---|---|---|
| ProtocolBench *Streaming Queue* | 2 (coordenador + worker em ping-pong) | 3 × 40 × 2 = **240** | **US$ 12,00** | menor custo da lista; melhor candidato para o primeiro piloto |
| ProtocolBench *Fail-Storm Recovery* | 4 | 3 × 40 × 4 = **480** | **US$ 24,00** | inclui ciclos de injeção e religamento |
| ProtocolBench *GAIA Document QA* | 6 (planner + 3 readers + agregador + juiz) | 3 × 40 × 6 = **720** | **US$ 36,00** | juiz LLM conta como chamada |
| MultiAgentBench *research* | 12 (4 agentes × ~3 turnos) | 3 × 40 × 12 = **1.440** | **US$ 72,00** | 4× o custo do GAIA, por GLP e Paper |
| AgentChaos sobre workload local | 65 faults × N tarefas | 3 × 40 × 65 × N | **explosivo** | inviável em escala; exige subconjunto e medição por amostra, não por tarefa |
| Agent Spec / EXP0 (fixtures) | 0 | **0** | **US$ 0,00** | sem inferência; fase offline |

**Leitura do teto.** As premissas de chamadas/workflow são **estimativas do
autor desta análise**, não constantes medidas nos repositórios — o código dos
candidatos não publica contagem de chamadas por tarefa. Antes de usar estes
números para autorizar gasto, é preciso medir a contagem real em dry-run
local.

### 4.3 Enquadramento no teto de US$ 200

Uma primeira passagem plausível dentro do teto:

| Etapa | Workload | Teto | Acumulado |
|---|---|---|---|
| EXP1 | ProtocolBench *Streaming Queue* (1 condição) | US$ 12,00 | US$ 12,00 |
| EXP3 | ProtocolBench *Fail-Storm* (1 condição) + escala 4→8→16→32 | US$ 24,00 | US$ 36,00 |
| EXP2 | MultiAgentBench *research* (subconjunto de 30 tarefas, 1 condição) | US$ 72,00 | US$ 108,00 |
| EXP4 | AgentChaos sobre workload local, subconjunto reduzido | a definir | dentro de US$ 200 |
| EXP0 | Agent Spec, fixtures | US$ 0,00 | — |

### 4.4 Divergência a resolver entre documentos do projeto

`specs/frontier-dag-luna/tools/budget_dry_run.py` documenta que **modo A
não usa inferência** ("Modo A (infra-only) não usa inferência: zero chamadas
pagas") e faz `paid = args.mode in ("B", "C")`. Entretanto,
`EXPERIMENTAL_PROTOCOL.md` §2 atribui **EXP1, EXP1b, EXP2, EXP3, EXP4 e EXP-C ao
Modo A**, e §5 do mesmo documento exige métrica de "custo total e por workflow"
com `usage.cost`. As duas leituras não podem coexistir: ou o Modo A é
*infra-only* (sem inferência) e os experimentos precisam ser reclassificados,
ou o Modo A implica inferência real e o `budget_dry_run.py` subestima o teto em
zero. **Esta verificação não decide a questão**: ela registra a divergência
como item bloqueante para o autor. Nenhum valor desta seção deve ser usado
para autorizar gasto antes de resolvê-la.

### 4.5 Custos não monetários

| Candidato | Dependências operacionais | Observações |
|---|---|---|
| ProtocolBench | Python 3.11+, 4 SDKs de protocolo (acp-sdk, a2a-sdk, agora-protocol, agent-connect), Playwright, browser-use, browsergym, gymnasium, MCP, boto3, docker; repositório de ~115 MB | o conjunto de dependências é maior que o núcleo do benchmark |
| MultiAgentBench | Poetry, Python 3.9–3.11, LiteLLM, Docker + PostgreSQL + Prometheus, **servidor Minecraft Java 1.19.2** e Node.js para mineflayer; ~219 MB | o cenário *minecraft* e o *database* não são reproduzíveis no orçamento de infraestrutura disponível |
| AgentChaos | Python ≥ 3.10, httpx/openai/langchain/google-adk; SDK de ~934 KB | é o **mais leve** dos três; não exige framework de benchmark externo |
| REALM-Bench | repositório de ~325 MB | maior volume entre os candidatos |
| Agent Spec | Apache-2.0, arXiv + CAIS | leve |

---

## 5. Recomendação priorizada

> **A seleção final é decisão do autor e do orientador.** A ordem abaixo é uma
> recomendação técnica, baseada nos critérios C1–C8 e no teto financeiro, e
> deve ser lida como material de decisão — não como decisão tomada.

### 5.1 Principal

| # | Benchmark | Papel | Custo estimado (1 condição) | Viabilidade | Justificativa resumida |
|---|---|---|---|---|---|
| **1** | **ProtocolBench** | Benchmark principal de EXP1, EXP1b, EXP3 e EXP-C | US$ 12,00 a US$ 36,00 por cenário | **alta** | único candidato cujo objeto é a camada de comunicação; 4 cenários mapeiam 1:1 nos eixos; código MIT; link "Software" oficial na página PMLR; dry-run simples |
| **2** | **AgentChaos** | Mecanismo de injeção de falha para EXP4 | a definir; exige subconjunto | **alta** | injeção no plano HTTP, ortogonal ao middleware e ao DDS; sem alteração do código dos agentes; SDK leve e MIT |

### 5.2 Complementar

| # | Benchmark | Papel | Custo estimado | Viabilidade | Justificativa resumida |
|---|---|---|---|---|---|
| **3** | **MultiAgentBench** | Workload de workflow multiagente para EXP2 | US$ 72,00 | **média** | KPIs de marco e 4 topologias de coordenação; restringido ao cenário *research* por causa do custo e das dependências (Minecraft/Docker) |
| **4** | **Open Agent Specification** | Base de equivalência funcional de EXP0 | US$ 0,00 | **alta** | fatoração "mesma spec, runtimes distintos"; Apache-2.0; adiciona o braço DDS como runtime |
| **5** | **Towards a Science of AI Agent Reliability** | **Instrumentação** (12 métricas e protocolo estatístico) | US$ 0,00 (reimplementação local) | **média** | usable como critério de qualidade da medição, não como benchmark; ausência de código oficial exige reimplementação a partir da fórmula publicada |
| **6** | **REALM-Bench** | Workload de planejamento com scorer determinístico | a definir | **média-baixa** | melhor alinhamento métrico (makespan), mas repositório sem licença declarada — exige autorização dos autores ou uso apenas como referência de workload |

### 5.3 Descartado do papel de benchmark (mantido como referência)

| # | Item | Decisão | Motivo |
|---|---|---|---|
| **7** | **DDS-Perf** | **não usar como benchmark** | o objeto da ferramenta é comparar implementações DDS — excluído explicitamente por `QOS_EVALUATION.md` §5; além disso o código exige credencial institucional e não tem versão congelável |
| **8** | **ddsperf** (CycloneDDS) | **não usar como benchmark; usar como auxiliar** | a documentação oficial declara que seus resultados **não podem ser comparados** com os de outras ferramentas; serve apenas para caracterizar o próprio braço DDS sob a mesma carga da campanha |
| **9** | **Systematic Analysis of DDS Implementations** | **não usar como benchmark** | obra de caracterização cross-vendor; sem licença de reutilização; texto não acessível integralmente nesta etapa |
| **10** | **DDS Implementations as Real-Time Middleware** | **não usar como benchmark** | acesso fechado; objeto é tempo real do middleware, não orquestração de agentes |

**Leitura recomendada do conjunto.** As duas obras DDS e a ferramenta
`ddsperf` **não** são descartadas do projeto: são a base factual para a
afirmação de que a tese **não** compara implementações DDS e para calibrar
expectativas realistas sobre QoS do DDS (a obra RTCSA é explícita: as
implementações examinas não são estritamente real-time). Esse uso é
documental, não experimental.

---

## 6. O que não foi decidido aqui

1. **A seleção final** e a ordem de execução — autor e orientador.
2. **A classificação Modo A** (com ou sem inferência) e a consequente
   reclassificação de EXP1–EXP4 — autor (§4.4).
3. **A subseleção de tarefas** de cada workload (a viabilidade depende de
   contagem de chamadas medida, não estimada).
4. **A autorização de qualquer gasto** — REQ-BUDGET-001 e REQ-BUDGET-004.

---

## 7. Ressalvas e itens não verificados

1. **Duas obras DDS não foram lidas em texto integral** (ACM DL e IEEE Xplore
   inacessíveis nesta sessão). Seus metadados e resumos foram verificados em
   registro DOI oficial e em índices; o método e os achados citados vêm do
   resumo publicado.
2. **Os números de resultado do AgentChaos** vêm do README do artefato, não do
   texto do artigo ASE.
3. **O número de execuções (R) do ProtocolBench não é conhecido** (§9.2 do
   documento de verificação), e as tabelas de GAIA e Fail-Storm do artigo não
   reportam IC nem variância. Isso limita o uso de ProtocolBench como
   evidência de diferença significantemente pequena em sucesso/recovery.
4. **A licença do artigo do ProtocolBench não foi confirmada** explicitamente
   pelo editor (apenas copyright PMLR 2026). Verificar antes de reproduzir
   figuras ou tabelas.
5. **O repositório do REALM-Bench não declara licença**; a incorporação de
   código derivado depende de autorização dos autores.
6. **A contagem de chamadas por workflow** usada nas estimativas de custo é
   premissa do autor desta análise, não medida. As estimativas de §4.2 não são
   usados para autorizar gasto.
7. **DDS-Perf e ddsperf são artefatos distintos**: o primeiro é a ferramenta
   cross-vendor acadêmica (inacessível sem credencial); o segundo é a
   ferramenta embutida no CycloneDDS (acessível, local, EPL-2.0/BSD-3). Não
   são intercambiáveis.
8. **O repositório do MultiAgentBench tem dois endereços** com conteúdo
   distinto; a escolha do commit de congelamento é parte da decisão do autor.
9. **Não há código oficial da obra de confiabilidade**; a reimplementação
   local das 12 fórmulas deve ser confrontada com o texto publicado e
   auditada por terceiro.
10. **Nenhuma chamada de inferência paga foi feita**, nenhum binário de
    terceiros foi baixado ou executado, e nenhum adaptador foi implementado.
