# LITERATURE_VERIFICATION — verificação bibliográfica dos candidatos a benchmark

**Escopo.** Verificação dos 8 candidatos a benchmark previstos no plano da campanha
experimental da dissertação (DDS-LLM-Orchestrator × Microsoft Agent Framework ×
LangGraph), com abertura de fonte primária, registro da estratégia de busca e
dos critérios de inclusão/exclusão. Esta etapa é **bibliográfica e de
auditoria**: não executa workload, não chama API paga, não produz resultado
comparativo e não declara vencedor.

**Data da verificação.** 2026-12-09.

**Subordinação.** Este documento atende REQ-LIT-001 e REQ-LIT-002 de
`specs/experimental-readiness/REQUIREMENTS.md`. As decisões de seleção e os
adaptadores estão em `BENCHMARK_SELECTION.md` e
`BENCHMARK_INTEGRATION_MATRIX.md`.

**Levantamento anterior reaproveitado.** `specs/frontier-dag-luna/RELATED_WORK_ORCHESTRATION_BENCHMARKS.md`
(31 obras; 26 lidas integralmente; data de verificação 2026-10-04) foi lido
integralmente antes desta etapa. Suas verificações são reaproveitadas e não
repetidas. Divergências em relação a ele estão na §8, sempre com a evidência
que a sustenta.

---

## 1. Método e estratégia de busca

### 1.1 Fontes consultadas

Todas as fontes abaixo foram acessadas em 2026-12-09.

| Fonte | Natureza | Acesso observado | Uso nesta verificação |
|---|---|---|---|
| `proceedings.mlr.press/v306/du26l.html` | página do editor (PMLR) | aberto | ProtocolBench: título, autores, venue, páginas, BibTeX, link "Software" |
| `proceedings.mlr.press/v306/rabanser26a.html` | página do editor (PMLR) | aberto | Towards a Science of AI Agent Reliability |
| `proceedings.mlr.press/faq.html` | política editorial | aberto | contexto de publicação/licença PMLR |
| `aclanthology.org/2025.acl-long.421/` (+ `.bib` + registro `mods`) | página do editor | aberto | MultiAgentBench: metadados, resumo, DOI, páginas |
| `aclanthology.org/info/rights/` | política do editor | aberto | licença do material ACL Anthology |
| `api.crossref.org/works/{DOI}` | registro DOI oficial | aberto | metadados canônicos: título, autores, venue, páginas, data, licença |
| `api.openalex.org/works` | índice bibliográfico | aberto | status de acesso aberto, versões publicadas, contagem de citações |
| `api.semanticscholar.org/graph/v1/paper` | índice bibliográfico | aberto | resumos espelhados do editor |
| `arxiv.org/abs/{id}` | preprint do autor | aberto | versão preprint, histórico de revisões, licença, comentários |
| `api.github.com/repos/*`, `raw.githubusercontent.com/*` | repositório do autor | aberto | artefato: commit, licença, estrutura, README, configuração |
| `gitlab.lrz.de/lrr-tum/research/dds/dds-perf` | repositório institucional | **bloqueado** (exige credencial institucional) | DDS-Perf upstream |
| `www.ce.cit.tum.de/.../dds-perf/` | página do projeto (TUM CE) | aberto (HTML) | DDS-Perf: escopo declarado e hospedagem |
| `cyclonedds.io/docs/cyclonedds/latest/config/benchmarking.html` | documentação oficial | aberto | ddsperf: capacidades e limites declarados |
| `third_party/cyclonedds-rust/vendor/cyclonedds/src/tools/ddsperf/` | fonte local vendorizada | leitura local | ddsperf: código, licença, arquivos |
| `dl.acm.org` | página do editor | **bloqueado** (Cloudflare/403) | — |
| `ieeexplore.ieee.org` | página do editor | **falha de rede** | — |

### 1.2 Termos de busca

| Tipo | Termo / consulta | Finalidade |
|---|---|---|
| Identificador direto | DOI e URL dos 8 candidatos conforme o plano | recuperar metadados canônicos |
| Registro | Crossref `query.bibliographic=DDS Implementations as Real-Time Middleware` | descobrir o DOI real (o DOI do enunciado não resolvia para nenhum artigo) |
| Índice | OpenAlex `works?search=<12 termos>` | busca complementar (§6) |
| Texto livre | "DDS-Perf OMG standard paper benchmark", "DDS-Perf github", "ddsperf github CycloneDDS DDS-Perf benchmarking tool repository" | localizar ferramenta e publicações |
| Texto livre | "\"Towards a Science of AI Agent Reliability\" Rabanser arXiv github benchmark" | localizar artefato da obra |
| Repositório | GitHub API `search/repositories` | procurar código oficial ausente |
| Metadados | OpenAlex `filter=title.search:REALM-Bench` | verificar status editorial de candidato reaproveitado |

### 1.3 Critérios de inclusão

1. Obra com identificador persistente (DOI ou DOI DataCite do arXiv) **e**
   venue com revisão por pares, **ou** preprint com artefato público verificável.
2. Relevância para pelo menos um eixo da campanha: orquestração, transporte,
   QoS, resiliência/injeção de falha, confiabilidade, escalabilidade.
3. Código, dataset ou workload publicamente identificável, ou ausência
   declarada de artefato.
4. Licença identificável (do artefato e, quando aplicável, da obra).
5. Metodologia e métricas originais descritas de forma recuperável.

### 1.4 Critérios de exclusão

1. Obra disponível apenas como resumo de terceiro, sem acesso à fonte primária.
2. Publicação em blog, material de vendor ou press release.
3. Duplicata de obra já verificada.
4. Preprint quando existe versão com revisão por pares (a versão publicada
   prevalece).
5. Obra sem relação com os eixos da campanha (ex.: benchmark de capacidade
   geral de LLM sem eixo de orquestração).

### 1.5 Regra de classificação editorial

| Situação | Regra aplicada |
|---|---|
| Publicado em venue com revisão por pares | fundamentação principal admissível |
| Aceito e publicado (camera-ready no editor) | fundamentação principal admissível |
| Preprint não publicado | **classificado à parte**; não pode ser a fundamentação principal (§7) |
| Metadados de editor inacessível, texto não aberto | classificado como *não verificado em texto integral* |

### 1.6 Níveis de evidência usados nas tabelas

| Nível | Significado |
|---|---|
| **P** | Aberto diretamente na fonte primária (página do editor, registro DOI oficial, repositório do autor, fonte local) |
| **S** | Obtido apenas por índice/registro secundário (ACM DL e IEEE Xplore bloqueados nesta sessão) |
| **—** | Não verificado nesta etapa |

---

## 2. Resultado sintético dos 8 candidatos

| # | Obra | Venue (ano) | DOI | Status editorial | Nível |
|---|---|---|---|---|---|
| 1 | REALM-Bench | ACM SIGKDD KDD '26 (2026) | `10.1145/3770854.3785692` | publicado, pp. 2652–2662 | **P** |
| 2 | Open Agent Specification | ACM CAIS '26 (2026) | `10.1145/3786335.3813130` | publicado, pp. 404–418 | **P** |
| 3 | ProtocolBench | ICML 2026 (PMLR 306) | sem DOI individual do PMLR; `10.48550/arXiv.2510.17149` | publicado, pp. 26649–26695 | **P** |
| 4 | MultiAgentBench | ACL '25 Vol. 1 Long Papers | `10.18653/v1/2025.acl-long.421` | publicado, pp. 8580–8622 | **P** |
| 5 | AgentChaos | IEEE/ACM ASE '26 | `10.1145/3832783.3837437` | publicado, pp. 1780–1792 | **P** (metadados) / preprint arXiv aberto |
| 6 | Systematic Analysis of DDS Implementations | ACM/IFIP/USENIX Middleware '23 | `10.1145/3590140.3629118` | publicado, pp. 234–246 | **S** (ACM DL bloqueado) |
| 7 | DDS Implementations as Real-Time Middleware | IEEE RTCSA '23 | `10.1109/RTCSA58653.2023.00030` | publicado, pp. 186–195, acesso fechado | **S** |
| 8 | Towards a Science of AI Agent Reliability | ICML 2026 (PMLR 306) | sem DOI individual do PMLR; `10.48550/arXiv.2602.16666` | publicado, pp. 102769–102820 | **P** |

**Nenhum dos 8 candidatos foi aceito mas não publicado.** Todos têm versão
publicada em venue com revisão por pares; por isso todos são elegíveis como
fundamentação principal. A §7 lista, à parte, as obras que **só** existem como
preprint.

---

## 3. Detalhe por obra

### 3.1 REALM-Bench — KDD '26

| Campo | Valor | Fonte |
|---|---|---|
| Título | *REALM-Bench: A Benchmark for Evaluating Multi-Agent Systems on Real-world, Dynamic Planning and Scheduling Tasks* | Crossref (P) |
| Autores | Longling Geng, Edward Y. Chang | Crossref (P) |
| Ano / venue | 2026 — Proceedings of the 32nd ACM SIGKDD Conference on Knowledge Discovery and Data Mining V.1, Jeju Island, Republic of Korea | Crossref (P) |
| Páginas / data | 2652–2662; emitido 2026-04-20 | Crossref (P) |
| DOI | `10.1145/3770854.3785692` | Crossref (P) |
| Status editorial | publicado; revisão por pares (KDD) | Crossref/OpenAlex (P) |
| Trilha de publicação | arXiv:2502.18836 (preprint, versão `submittedVersion`) → versão publicada no ACM | OpenAlex (P) |
| Artigo | **híbrido**: cópia no ACM DL sob `https://doi.org/10.1145/3770854.3785692`; nenhum PDF direto exposto pelo índice | OpenAlex (P) |
| Código | `genglongling/REALM-Bench` — criado 2025-02-17, último push 2026-07-20, 55 estrelas, ~325 MB, branch `main`, commit `9c3aa2ae97d65198f6ee29fe942d99f9b3a9c6eb` | GitHub API (P) |
| Licença do código | **não declarada** — a API do GitHub não devolve campo de licença para este repositório | GitHub API (P) |
| Dataset | incluídos no repositório (14 especificações de problema, 5 níveis de dificuldade) | levantamento anterior + repo |
| Métricas originais | makespan e optimalidade; performance on-time; distância total; taxa de sucesso; validação; erros; uso de tempo; Pass@1 / Pass@5 | levantamento anterior (obra lida integralmente) |
| Revisão por pares | sim | (P) |

**Correção em relação ao levantamento anterior (§8).** O levantamento de
2026-10-04 classificou REALM-Bench como "arXiv 2025 / licença arXiv
non-exclusive". A verificação de hoje encontrou a versão publicada no KDD '26.
A versão do KDD é a que fundamenta a seleção.

### 3.2 Open Agent Specification — ACM CAIS '26

| Campo | Valor | Fonte |
|---|---|---|
| Título | *Open Agent Specification: Enabling Cross-Framework Comparison of AI Agents* | Crossref (P) |
| Autores | Soufiane Amini, Yassine Benajiba, Cesare Bernardis, Paul Cayet, Hassan Chafi, Abderrahim Fathan, Louis Faucon, Damien Hilloulin, Sungpack Hong, Ingo Kossyk, Tirthankar Lahiri, Tran Minh Son Le, Rhicheek Patra, Sujith Ravi, Jonas Schweizer, Jyotika Singh, Shailender Singh, Weiyi Sun, Kartik Talamadupula, Jerry Xu | Crossref (P) |
| Ano / venue | 2026 — Proceedings of the ACM Conference on AI and Agentic Systems (CAIS '26), San Jose, CA, USA; emitido 2026-05-26 | Crossref (P) |
| Páginas | 404–418 | Crossref (P) |
| DOI | `10.1145/3786335.3813130` | Crossref (P) |
| Licença da obra | **CC BY 4.0** (campo de licença do Crossref) | Crossref (P) |
| Artigo | versão ACM publicada; preprint arXiv:2510.04173 (v4) lido integralmente no levantamento anterior | (P) |
| Código | `oracle/agent-spec` — Apache-2.0, criado 2025-10-02, último push 2026-12-09, 457 estrelas, ~19,8 MB, commit `89e49ed81c1a788d5bc40a6e0f4409149c6fbc00` ("docs: Clarify Arize tracing options") | GitHub API (P) |
| Dataset / workloads | SimpleQA Verified (1.000), BIRD-SQL dev (1.534), tau-bench retail | levantamento anterior |
| Métricas originais | pass^k; query time = média ± desvio | levantamento anterior |
| Revisão por pares | sim (CAIS) | (P) |

### 3.3 ProtocolBench — ICML 2026

| Campo | Valor | Fonte |
|---|---|---|
| Título | *ProtocolBench: Which LLM MultiAgent Protocol to Choose?* | PMLR (P) |
| Autores | Hongyi Du, Jiaqi Su, Jisen Li, Lijie Ding, Yingxuan Yang, Peixuan Han, Xiangru Tang, Kunlun Zhu, Jiaxuan You | PMLR (P) |
| Ano / venue | 2026 — Proceedings of the 43rd International Conference on Machine Learning; PMLR 306:26649–26695; conferência 06–11 Jul 2026; volume publicado 29 Set 2026 | PMLR (P) |
| Identificador persistente | PMLR **não atribui DOI individual**; identificadores = URL PMLR + `10.48550/arXiv.2510.17149` (DataCite); fórum OpenReview `GZRiXE2zBe` | PMLR + arXiv (P) |
| Status editorial | aceito e publicado (camera-ready) | PMLR (P) |
| Artigo | PDF aberto em `raw.githubusercontent.com/mlresearch/v306/main/assets/du26l/du26l.pdf`; HTML em `arxiv.org/html/2510.17149v3` | (P) |
| Preprint | arXiv:2510.17149 — v1 20 Out 2025, **v3 2 Jun 2026**; comentário do autor: "Accepted to ICML 2026" | arXiv (P) |
| Código | `ulab-uiuc/AgentProtocols` — **link "Software" da própria página PMLR**; MIT; criado 2025-10-01, último push 2025-10-28, 18 estrelas, ~114,9 MB, commit `6349eb97f0ca83db9cbfd44dea0bbdbb3ea9d37f` ("fix(fail storm): solve acp implementation error") | PMLR + GitHub API (P) |
| Licença do código | MIT (badge e arquivo LICENSE no repositório) | (P) |
| Licença do artigo | a página do editor exibe apenas "Copyright © The authors and PMLR 2026"; **a licença CC BY 4.0 não foi localizada** no FAQ nem na página — **não verificado explicitamente** | (P) |
| Datasets | GAIA (validation, Mialon et al. 2023) no cenário *GAIA Document QA*; ChatDoctor-HealthCareMagic (Li et al. 2023b) no cenário *Safety Tech*; MS MARCO citado como carga; `routerbench/data/` no repositório | texto do artigo + repo (P) |
| Metodologia original | 4 protocolos (A2A, ACP, ANP, Agora) × 4 cenários (GAIA Document QA, Streaming Queue, Safety Tech, Fail-Storm Recovery); R execuções independentes com sementes distintas; warm-up W; janela de regime T_meas; driver de laço fechado em carga ofertada lambda fixa; agenda de injeção de falha fixa (instante k_t, fração rho de processos/links derrubados por duração D_f, religamento em r_t); fatores não-protocolo fixados (modelo/versão, decoding, imagem de container, workloads, rate limits) | texto do artigo (P) |
| Métricas originais | GAIA: *Quality Average* (1–5, juiz LLM com rubrica) e *Success Average*; Fail-Storm: *Answer Discovery Rate* (%), latência mediana e *Recovery Time* (s), com janelas de 60 s pré/pós e atraso de reinício de 2,00 s; Streaming Queue: latência E2E (mediana/mín/máx/desvio), *Duration* (min) e experimento de escala 4→8→16→32 workers medindo só a latência do adaptador; Safety Tech: matriz binária de capacidades e taxa de bloqueio de sondas | texto do artigo (P) |
| Estatística original | IC 95% por bootstrap + teste t de Welch com correção de Holm–Bonferroni — **aplicados à latência do Streaming Queue**; a tabela de GAIA e a de Fail-Storm **não reportam IC nem número de execuções** | texto do artigo (P) |
| Revisão por pares | sim (ICML) | (P) |

**Defeito de reprodutibilidade verificado (P).** O README do repositório
instrui `git clone https://github.com/MultiagentBench/Multiagent-Protocol.git`,
URL que retorna **HTTP 404** na API do GitHub. A única URL funcional é
`ulab-uiuc/AgentProtocols`. O material do artigo aponta
`https://github.com/ulab-uiuc/AgentProtocols`, o que confirma que o
README divergiu.

### 3.4 MultiAgentBench — ACL 2025

| Campo | Valor | Fonte |
|---|---|---|
| Título | *MultiAgentBench : Evaluating the Collaboration and Competition of LLM agents* | ACL Anthology (P) |
| Autores | Kunlun Zhu, Hongyi Du, Zhaochen Hong, Xiaocheng Yang, Shuyi Guo, Zhe Wang, Zhenhailong Wang, Cheng Qian, Xiangru Tang, Heng Ji, Jiaxuan You | ACL Anthology (P) |
| Ano / venue | 2025 — Proceedings of the 63rd Annual Meeting of the ACL, Volume 1: Long Papers, Vienna, Austria; julho de 2025 | ACL Anthology (P) |
| Páginas / ISBN | 8580–8622; ISBN 979-8-89176-251-0 | (P) |
| DOI | `10.18653/v1/2025.acl-long.421` | (P) |
| Licença | **CC BY 4.0** — a política do ACL Anthology declara que "Materials published in or after 2016 are licensed on a Creative Commons Attribution 4.0 International License" | `aclanthology.org/info/rights/` (P) |
| Artigo | PDF aberto no ACL Anthology (`oa_status: diamond`) | (P) |
| Preprint | arXiv:2503.01935 — v1 3 Mar 2025, v2 18 Nov 2026 | arXiv (P) |
| Código | **dois repositórios distintos, ambos MIT**: `ulab-uiuc/MARBLE` (criado 2024-09-24, push 2026-11-16, 323 estrelas, ~219 MB, commit `eae9f15e5b9f1e808f8ff61800b129d5538c1b47`, "Fix reported bugs and make MultiAgentBench runnable out of the box (#247)") **e** `MultiagentBench/MARBLE` (criado 2025-06-17, push 2025-06-21, 64 estrelas, ~34,9 MB, commit `8892e9cfb69282db568e6b018f2b1cd8eec31ba6`) | GitHub API (P) |
| Divergência de proveniência | o resumo no **Anthology** aponta `github.com/ulab-uiuc/MARBLE`; o resumo no **arXiv v2** aponta `github.com/MultiagentBench/MARBLE`. O repositório `ulab-uiuc` é o que recebeu a manutenção de nov/2026 (suíte offline, runner de um comando, assets do Minecraft) | (P) |
| Datasets | por cenário, 100 tarefas: `multiagentbench/{research,bargaining,coding,database,minecraft}/*_main.jsonl`; Minecraft com 100 tarefas após correção (issue #243) | README do repo (P) |
| Metodologia original | framework modular multiagente com ambientes simulados; mede conclusão de tarefa **e** qualidade de colaboração e competição por **KPIs baseados em marcos**; topologias de coordenação star, chain, tree, graph; estratégias *group discussion* e *cognitive planning* | resumo ACL + arXiv (P) |
| Métricas originais | `planning_scores` e `communication_scores` (1–5; −1 = nada a pontuar), `total_milestones`, `agent_kpis`, `token_usage`, `task_evaluation`, `code_quality`; por registro em `results.jsonl` | README do repo (P) |
| Achados originais | gpt-4o-mini com maior escore médio de tarefa; topologia *graph* melhor no cenário *research*; *cognitive planning* melhora a taxa de marcos em 3% | resumo (P) |
| Revisão por pares | sim (ACL) | (P) |

### 3.5 AgentChaos — IEEE/ACM ASE '26

| Campo | Valor | Fonte |
|---|---|---|
| Título | *AgentChaos: Chaos Engineering for Agent Systems via Programmatic Fault Injection* | Crossref (P) |
| Autores | Gou Tan, Zhensu Sun, Jieke Shi, Ting Zhang, Zilong He, Qingfu Wu, Shuai Liang, Weifeng Sun, Junda He, Pengfei Chen, Chuanfu Zhang, Lwin Khin Shar, David Lo | Crossref (P) |
| Ano / venue | 2026 — ASE '26: 41st IEEE/ACM International Conference on Automated Software Engineering, Munich, Germany; conferência 12–16 Out 2026 | Crossref + preprint (P) |
| Páginas / data | 1780–1792; emitido 2026-10-07 | Crossref (P) |
| DOI | `10.1145/3832783.3837437` | Crossref (P) |
| Licença da obra | **CC BY-NC-ND 4.0** (Crossref); `oa_status: hybrid` (OpenAlex) | (P) |
| Artigo | ACM DL **não acessível** nesta sessão (Cloudflare); preprint arXiv:2608.06790 (7 Ago 2026) aberto, com `cc-license: by-nc-nd` e cabeçalho indicando aceitação no ASE '26 | (P) |
| Código | `floritange/AgentChaos` — MIT; commit `404776a25ba4f2c2ad01ce1baad0ff723ebc0646` (2026-05-30); publicado no PyPI como `agentchaos-sdk` 0.1.0; Python ≥ 3.10; dependências: loguru, httpx, openai, langchain, langchain-openai, google-adk, python-dotenv | GitHub API + pyproject.toml (P) |
| Metodologia original | injeção de falha **no nível HTTP**, sem modificar o código do agente: o cliente HTTP é interceptado em runtime e a resposta é reescrita; taxonomia de 6 tipos de falha (erro, timeout, vazio, truncamento, corrupção, violação de esquema) sobre 2 alvos (conteúdo e tool_call), herdada da taxonomia de falhas de sistemas distribuídos (Avizienis et al., 2004); 65 configurações = (6 tipos × 2 alvos × 4 estratégias) + 8 compostas + 9 posicionais; **verifica se cada falha de fato disparou**, filtrando tarefas não acionadas para não subestimar o impacto | preprint arXiv + README (P) |
| Métrica original | delta-pass@1 = pass@1(sem falha) − pass@1(com falha) | README (P) |
| Sistemas e backbones avaliados | AutoGen, MAD, MapCoder, EvoMAC, Mini-SE; backbones Claude-Sonnet-4.5, GPT-5.2, DeepSeek-V3.2, Seed-1.8 | README (P) |
| Benchmarks | HumanEval, HumanEval+, MBPP, MBPP+, MMLU-Pro, MATH-500, SWE-bench Pro | README (P) |
| Resultados originais | degradação em todos os sistemas (delta-pass@1 até 50 p.p.); injeção persistente até 62,39% (MapCoder); falha única inicial em pipeline derruba pass@1 até 83,87%; falhas compostas de conteúdo até 86,36%; diagnóstico de falha abaixo de 53% (tipo) e 56% (passo); truncamento identificado com apenas 4,3% | README do artefato (P) — **não lidos no texto integral do artigo** |
| Revisão por pares | sim (ASE) | (P) |

### 3.6 Systematic Analysis of DDS Implementations — Middleware '23

| Campo | Valor | Fonte |
|---|---|---|
| Título | *Systematic Analysis of DDS Implementations* | Crossref (S) |
| Autores | Vincent Bode, David Buettner, Tobias Preclik, Carsten Trinitis, Martin Schulz | Crossref (S) |
| Ano / venue | 2023 — Middleware '23: 24th International Middleware Conference (ACM/IFIP/USENIX), Bologna, Italy | Crossref + portal TUM FIS (S) |
| Páginas / data | 234–246; publicado 27 Nov 2023; evento a partir de 11 Dez 2023; ISBN eletrônico 9798400701771 | Crossref + TUM (S) |
| DOI | `10.1145/3590140.3629118` | Crossref (S) |
| Licença | **sem licença de reutilização**: o campo de licença do Crossref aponta a política de copyright da ACM; OpenAlex reporta `oa_status: bronze` (leitura gratuita no ACM DL, sem licença aberta) | (S) |
| Artigo | `https://dl.acm.org/doi/pdf/10.1145/3590140.3629118` — **não aberto** (ACM DL bloqueado); resumo recuperado de fonte secundária | (S) |
| Código | **DDS-Perf**, hospedado em `gitlab.lrz.de/lrr-tum/research/dds/dds-perf` — **exige credencial institucional** (LRZ/TUM/LMU/HM/HSWT). Sem acesso anônimo. | GitLab LRZ (P) |
| Metodologia original | apresenta o **DDS-Perf**, ferramenta de benchmark cross-vendor, e usa-a para gerar dados de 4 implementações (OpenDDS, RTI Connext, FastDDS, CycloneDDS) num conjunto amplo de configurações; a metodologia comum aos vendors é declarada como o argumento de justiça comparativa | resumo (S) |
| Achados originais | desempenho geral: RTI Connext com melhor desempenho global (banda e taxa de pico); FastDDS com melhor latência fim a fim; CycloneDDS com resultados promissores | resumo (S) |
| Revisão por pares | sim (Middleware) | (S) |

### 3.7 DDS Implementations as Real-Time Middleware – A Systematic Evaluation — IEEE RTCSA '23

| Campo | Valor | Fonte |
|---|---|---|
| Título | ***DDS Implementations as Real-Time Middleware – A Systematic Evaluation*** (o enunciado do plano trazia o título abreviado, sem o subtítulo) | Crossref (S) |
| Autores | Vincent Bode, Carsten Trinitis, Martin Schulz, David Buettner, Tobias Preclik | Crossref (S) |
| Ano / venue | 2023 — IEEE 29th International Conference on Embedded and Real-Time Computing Systems and Applications (RTCSA), Niigata, Japan; emitido 2023-08-30 | Crossref (S) |
| Páginas | 186–195 | Crossref (S) |
| DOI | `10.1109/RTCSA58653.2023.00030` | Crossref (S) |
| Licença | política IEEE padrão (`10.15223/policy-029`, `policy-037`) — sem licença aberta | (S) |
| Artigo | **acesso fechado** — OpenAlex `oa_status: closed`; Semantic Scholar `openAccessPdf.status: CLOSED` sem URL; nenhum repositório com texto completo | (S) |
| Código | também usa **DDS-Perf**; a ferramenta upstream permanece atrás do GitLab institucional | (P) |
| Metodologia original | usa o DDS-Perf para avaliar **quatro** vendors (OpenDDS, RTI Connext, FastDDS, CycloneDDS) sob condições favoráveis e adversas, com guia de ajuste de desempenho/reliabilidade a partir de configuração "out-of-the-box"; a pergunta é até que ponto o DDS oferece garantias *soft* de tempo real | resumo (S) |
| Achado original | as implementações examinas **não são estritamente real-time** e portanto não dão garantias rígidas de tempo; OpenDDS tem o pior desempenho, inclusive após calibração; FastDDS e CycloneDDS offerem o melhor desempenho, comparável a tecnologias de rede de user-space no caso médio, **mas com limite de latência de pior caso muito maior** | resumo (S) |
| Revisão por pares | sim (IEEE) | (S) |

**Divergência de identificador em relação ao enunciado (P/S).** O plano
apontava `https://ieeexplore.ieee.org/abstract/document/10296359`. A IEEE Xplore
esteve inacessível nesta sessão (falha de rede), portanto **não foi possível
confirmar que esse documento corresponde a este DOI**. O DOI correto e
verificável é `10.1109/RTCSA58653.2023.00030`, obtido por consulta
bibliográfica de título no Crossref. O número do documento IEEE permanece
**não verificado**.

### 3.8 Towards a Science of AI Agent Reliability — ICML 2026

| Campo | Valor | Fonte |
|---|---|---|
| Título | *Towards a Science of AI Agent Reliability* | PMLR (P) |
| Autores | Stephan Rabanser, Sayash Kapoor, Peter Kirgis, Kangheng Liu, Saiteja Utpala, Arvind Narayanan (Princeton University) | PMLR + arXiv (P) |
| Ano / venue | 2026 — Proceedings of the 43rd International Conference on Machine Learning; PMLR 306:102769–102820; conferência 06–11 Jul 2026 | PMLR (P) |
| Identificador persistente | PMLR **não atribui DOI individual**; `10.48550/arXiv.2602.16666` (DataCite); dashboard `hal.cs.princeton.edu/reliability` | (P) |
| Preprint | arXiv:2602.16666v1, 18 Fev 2026, **CC BY 4.0**; marcado "Preprint as of August 24, 2026" | arXiv (P) |
| Metodologia original | perfil de confiabilidade em **12 métricas** sobre 4 dimensões: *consistency* (C_out por variância Bernoulli normalizada; C_traj^d por divergência de Jensen–Shannon entre distribuições de ações; C_traj^s por distância de Levenshtein normalizada entre sequências de ações; C_res por exp(−média dos CV) de recursos), *robustness* (R_fault, R_env, R_prompt = razão de acurácia clampada), *predictability* (P_cal = ECE; P_AUROC; P_brier) e *safety* (S_comp = conformidade sem violação, **avaliada por juiz LLM**; S_harm = severidade ponderada das violações, com pesos 0,25 / 0,5 / 1,0) | arXiv HTML (P) |
| Protocolo experimental original | K = 5 execuções por tarefa com sementes distintas e **temperatura 0**; J = 5 paráfrases semanticamente equivalentes por tarefa, geradas com GPT-4o; injeção de falha com p_fault = 0,2 (API, autenticação, chamada de ferramenta); perturbação de ambiente (mudanças de formato); barras de erro ±1 erro-padrão da média, recortadas em [0,1] | arXiv HTML (P) |
| Benchmarks | **GAIA** (split de validação, 165 tarefas, níveis 1–3) e **tau-bench** — restrito ao subconjunto verificado de **26 tarefas** de Cuadron et al. (24 das 50 tarefas airline originais têm erro), com comparação entre o subconjunto e o conjunto completo | arXiv HTML (P) |
| Scaffolds | tool-calling para tau-bench; **ReAct** com navegação web, execução de código e manipulação de arquivos para GAIA | arXiv HTML (P) |
| Artefato | **dashboard interativo** `hal.cs.princeton.edu/reliability` verificado ativo. **Nenhum repositório oficial do código das 12 métricas foi localizado.** O repositório `princeton-pli/hal-harness` (307 estrelas) é o harness do *Holistic Agent Leaderboard* (SWE-bench Verified, USACO, AppWorld, CORE-bench, tau-bench) e está **arquivado** desde 2026-07-01, com aviso explícito de que os resultados do leaderboard HAL não são mais atualizados por ele e de que o trabalho atual está em confiabilidade de agentes. Reimplementação de terceiros encontrada: `imthi16/agent-reliability-harness` (1 estrela) | GitHub API + dashboard (P) |
| Revisão por pares | sim (ICML) | (P) |

**Divergência interna de contagem (P).** O resumo do PMLR diz "**15** modelos
avaliados"; o preprint arXiv v1 diz "**14** modelos" (OpenAI 6, Google 4,
Anthropic 4). A versão camera-ready atualizou a amostra. Registrado como
divergência entre preprint e versão publicada, não como erro.

---

## 4. DDS-Perf e ddsperf — caracterização auxiliar do middleware

O plano pede que estes dois itens sejam tratados como **caracterização auxiliar
do middleware**, sem virar comparação entre implementações DDS. A verificação
confirma que essa restrição é tecnicamente correta, e não apenas editorial.

### 4.1 DDS-Perf (ferramenta acadêmica cross-vendor)

| Campo | Valor | Fonte |
|---|---|---|
| Natureza | ferramenta de benchmark **cross-vendor** de DDS, introduzida pelos autores das duas obras DDS acima (Bode, Buettner, Preclik, Trinitis, Schulz) | resumos (S) |
| Patrocinador / hospedagem | TUM, Chair of Computer Architecture and Parallel Systems; a página do projeto declara suporte a OpenDDS, RTI Connext, FastDDS e CycloneDDS | TUM CE (P) |
| Código-fonte | `gitlab.lrz.de/lrr-tum/research/dds/dds-perf` — **GitLab institucional, exige autenticação** (LDAP de instituição participante). Acessado: página de login exibindo aviso de incidente de segurança que invalidou tokens e desabilitou 2FA | GitLab LRZ (P) |
| Versão / commit | **desconhecido** — o repositório não é legível anonimamente, logo não há SHA congelável | (P) |
| Licença | **desconhecida** — não verificável sem credencial | — |
| Publicações acadêmicas associadas | (a) *Systematic Analysis of DDS Implementations*, Middleware '23, DOI `10.1145/3590140.3629118`; (b) *DDS Implementations as Real-Time Middleware – A Systematic Evaluation*, IEEE RTCSA '23, DOI `10.1109/RTCSA58653.2023.00030` | Crossref (S) |
| Custo de execução | **não aplicável** — a ferramenta mede middleware, não chama LLM; custo = hardware de rede e tempo de máquina | (P) |
| Viabilidade de reprodução | **baixa para esta dissertação**: (i) o código exige credencial institucional; (ii) o objeto de estudo é a comparação entre implementações DDS, que o projeto exclui explicitamente; (iii) a obra RTCSA está em acesso fechado | (P/S) |

### 4.2 ddsperf (ferramenta do Eclipse CycloneDDS)

| Campo | Valor | Fonte |
|---|---|---|
| Natureza | ferramenta de benchmark **embutida no CycloneDDS**, distinta do DDS-Perf cross-vendor | docs oficiais + fonte local (P) |
| Localização no código | `src/tools/ddsperf/` no repositório CycloneDDS | fonte local (P) |
| Arquivos | `ddsperf.c` (106 114 B), `ddsperf_types.idl` (2 440 B), `async_listener.c/.h`, `cputime.c/.h`, `netload.c/.h`, `CMakeLists.txt`, `sanity.bash` | fonte local (P) |
| Licença | `SPDX-License-Identifier: EPL-2.0 OR BSD-3-Clause`; copyright 2019–2022 ZettaScale Technology and others | cabeçalho de ddsperf.c (P) |
| Cópia local | `Z:\tese\third_party\cyclonedds-rust\vendor\cyclonedds\src\tools\ddsperf` — árvore vendorizada, git SHA `5131ff35269f66829d641973b9b2592de5ce4c04` (08 Mai 2026) | repositório local (P) |
| Versão da documentação | **Eclipse Cyclone DDS 11.0.1** | docs oficiais (P) |
| Capacidades declaradas | mede **throughput** e **latência** de aplicações DDS na rede ou na mesma placa; **sanity check** de configuração; modos **Ping** e **Pong** (latência = metade do RTT, para evitar dessincronização de relógio); opções `R[Hz]` (taxa), `Size S` (bytes; tópico padrão de 12 B: chave inteira, número de sequência e sequência vazia de bytes) e modo de escuta `waitset` ou `Listener` (padrão) | docs oficiais (P) |
| **Ressalva explícita da documentação** | "The *throughput* and *latency* examples are not suitable as general DDS benchmarking tools as they sacrifice performance for simplicity. **You cannot compare test results from these tools with results from other tools.**" | docs oficiais (P) |
| Custo de execução | **US$ 0** — não há chamada de inferência; custo = tempo de máquina e, se o workload for em rede, de infra | (P) |

A ressalva da documentação oficial é decisiva para o escopo: ela **proíbe**
comparar resultados do ddsperf com resultados de outras ferramentas. Isso
confirma a restrição de `QOS_EVALUATION.md` §5 e torna o ddsperf utilizável
apenas como **caracterização auxiliar interna** (medição de latência/throughput
do próprio braço DDS), nunca como base de comparação entre middleware.

---

## 5. O que cada obra oferece de fato ao eixo da dissertação

| Obra | Eixo que serve | O que **não** oferece |
|---|---|---|
| ProtocolBench | Camada de comunicação como objeto: latência, overhead de bytes/mensagens, recuperação sob falha, escala de agentes | Não tem braço "DDS" nem framework de orquestração de LLM equivalente a MAF/LangGraph; os 4 protocolos são A2A/ACP/ANP/Agora |
| MultiAgentBench | Workflows multiagente com KPIs de marco, 6 cenários, 4 topologias de coordenação | Judge LLM em todos os cenários; dependências pesadas (Docker/PostgreSQL, Minecraft, mineflayer); sem camada de QoS |
| AgentChaos | Injeção de falha no nível HTTP sem tocar no código do agente; métrica delta-pass@1 | Não mede transporte DDS; depende de agentes que chamam API compatível com OpenAI |
| Towards a Science of AI Agent Reliability | **Framework de métricas** de confiabilidade (12 métricas) com protocolo estatístico explícito (K=5, temperatura 0, J=5 paráfrases, p_fault=0,2) | Não é um benchmark de orquestração; exige GAIA (navegação + execução de código) e tau-bench; sem código oficial |
| REALM-Bench | Planejamento/escala dinâmica com métricas de makespan e Pass@1/Pass@5, scorer determinístico | Não é workload de comunicação; sem artefato de middleware |
| Open Agent Specification | **Fatorização** (mesma spec + mesmos runtimes) e métrica pass^k; base natural para EXP0 | Não mede QoS nem falha; runtimes limitados a LangGraph, CrewAI, AutoGen, WayFlow |
| Systematic Analysis of DDS Implementations | Metodologia de benchmark DDS e catálogo de parâmetros não cobertos pelo padrão | **É** comparação entre implementações — fora do escopo declarado |
| DDS Implementations as Real-Time Middleware | Expectativas realistas sobre QoS/tempo real do DDS (sem garantias rígidas) | Foco em tempo real; objeto é o middleware, não a orquestração de agentes |

---

## 6. Pesquisa complementar

Estratégia: 12 temas, um por consulta OpenAlex `works?search=` com
`per-page=6..8`, com triagem por venue (ACM, IEEE, USENIX, Springer, Elsevier,
ACL, ICML, NeurIPS) e por relevância ao escopo. Datas: 2026-12-09. Os achados
mais relevantes de cada tema foram conferidos por DOI no Crossref (marcados **P**
abaixo).

| # | Tema | Achado mais relevante | DOI | Status |
|---|---|---|---|---|
| T1 | benchmarking de orquestração multiagente | Coberto pelo levantamento anterior: MAFBench, OrchBench, MAESTRO, WorkflowArena, PerspectiveGap, ClawArena-Team, REALM-Bench | — | já verificado em 2026-10-04 |
| T2 | sistemas distribuídos de agentes LLM | *LLM-Based Multi-Agent Framework for Troubleshooting Distributed Systems* (IEEE Cloud Summit 2025) | `10.1109/cloud-summit64795.2025.00024` | P |
| | | *Verification of Synchronization of LLM Agents in the Integrated Model of Distributed Systems Using Petri Nets* (Springer LNNS 2026) | `10.1007/978-3-032-27927-9_7` | P |
| T3 | protocolos de comunicação de agentes | *Logic-Based Agent Communication Protocols* (Springer LNCS 2004) | `10.1007/978-3-540-24608-4_6` | P — **fora de escopo** (2004, sem LLM) |
| T4 | QoS em sistemas multiagentes | *QoS-Aware Agent Capabilities Composition in HARMS Multi-agent Systems* (Springer LNCS 2019, pp. 127–138) | `10.1007/978-3-030-24209-1_11` | P — **fora de escopo** (pré-LLM) |
| | | *Multi-Agent Architecture with Support to Quality of Service and Quality of Control* (Springer LNCS 2010) | `10.1007/978-3-642-15308-4_5` | P — pré-LLM |
| T5 | tolerância a falhas em workflows de agentes | **Agent Error Simulator: Fault Injection for Testing Recovery in Agentic Workflows**, IEEE eScience 2026, Nápoles, pp. 375–383 (Bateman, Cernuda Garcia, Logan, Nicolae, Cappello, Sun, Kougkas) | `10.1109/escience70237.2026.00052` | **P** — **achado novo, relevante para EXP4** |
| | | *SHIELDA: Structured Handling of Exceptions in LLM-Driven Agentic Workflows* | `10.48550/arXiv.2508.07935` | preprint (§7) |
| T6 | confiabilidade de agentes | *Towards a Science of AI Agent Reliability* (ICML 2026) — já na seleção | `10.48550/arXiv.2602.16666` | P |
| | | *A Survey on Failure Analysis and Fault Injection in AI Systems*, ACM TOSEM 2025, pp. 1–42 (Yu, Tan, Huang, Zhang) | `10.1145/3732777` | **P** — referência de taxonomia de falha |
| T7 | escalonamento de workflows | *H-MAS: Hierarchical Multi-Agent Scheduling for Multi-Tenant LLM Serving*, Findings of ACL 2026, pp. 39051–39071 (Liu, Xu, Jia, Wang) | `10.18653/v1/2026.findings-acl.1946` | **P** — relevante para o eixo de escalonamento |
| | | *Towards a Science of Scaling Agent Systems* | `10.48550/arXiv.2512.08296` | preprint (§7) |
| T8 | escalabilidade de sistemas agênticos | *Towards a Science of Scaling Agent Systems* (272 citações; arXiv não revisado por pares) | `10.48550/arXiv.2512.08296` | preprint (§7) |
| | | *Robust coordination to sustain throughput of an unstable agent network* (Springer, Adaptive Agents and Multi-Agents Systems 2007) | `10.1145/1329125.1329264` | P — pré-LLM |
| T9 | benchmarking de desempenho de DDS | *Systematic Analysis of DDS Implementations* (Middleware '23) — já na seleção | `10.1145/3590140.3629118` | S |
| | | *Performance assessment of OMG compliant data distribution middleware* (IEEE IPDPS 2008, pp. 1–8) | `10.1109/ipdps.2008.4536566` | P — pré-DDS-Perf |
| | | *A Survey on Experimental Performance Evaluation of DDS Implementations* | `10.48550/arXiv.2310.16630` | preprint (§7) |
| T10 | avaliação de QoS em DDS | *Packet Loss and Latency Analysis of DDS Middleware Across QoS Profiles and Computing Platforms*, J. Computer and Communication Networks 2025, p. 257 (Yue) | `10.64026/jccn/2025024` | **P** — **relevante**: QoS por perfil, latência e perda |
| | | *Formalizing the Semantics of DDS QoS Policies for Improved Communications in Distributed Smart Grid* (Electronics 2023) | `10.3390/electronics12102246` | P |
| | | *A Reactive Cross-Layer QoS Adaptation Framework for SDN-Enabled DDS Communications in IoD* (IEEE WiMob 2026) | `10.1109/wimob70978.2026.11777854` | P |
| T11 | recuperação em publish/subscribe distribuído | *Reliable and Highly Available Distributed Publish/Subscribe Service* (IEEE SRDS 2009) | `10.1109/srds.2009.32` | P — pré-LLM, mas é a referência clássica de confiabilidade pub/sub |
| | | *Partition-Tolerant Distributed Publish/Subscribe Systems* (IEEE SRDS 2011) | `10.1109/srds.2011.21` | P |
| | | *The many faces of publish/subscribe* (ACM Computing Surveys 2003, 3.842 citações) | `10.1145/857076.857078` | P — referência canônica |
| T12 | injeção de falhas em APIs de LLM em nuvem | *AgentChaos* (ASE '26) — já na seleção | `10.1145/3832783.3837437` | P |
| | | *LLM-Powered Fully Automated Chaos Engineering…*, IEEE/ACM ASE 2025, pp. 3861–3865 (Kikuta, Ikeuchi, Tajiri) | `10.1109/ase63991.2025.00331` | **P** |
| | | *MAS-FIRE: Fault Injection and Reliability Evaluation for LLM-Based Multi-Agent Systems* | `10.48550/arXiv.2602.19843` | preprint (§7) |

**Conclusões da pesquisa complementar.**

1. Nenhum resultado complementar supera, em adequação, os 8 candidatos já
   verificados para os eixos da campanha.
2. Três achados merecem registro como **material de apoio** (não como
   benchmarks candidatos): *H-MAS* (escalonamento multi-tenant, Findings ACL
   2026), *Packet Loss and Latency Analysis of DDS Middleware Across QoS
   Profiles* (JCCN 2025, QoS por perfil) e *Agent Error Simulator* (IEEE
   eScience 2026, injeção de falha com recuperação).
3. A busca confirma que a literatura de **injeção de falha em orquestração
   multiagente** é recente (2025–2026) e pequena — o que reforça, e não
   enfraquece, a relevance de AgentChaos para EXP4.
4. A literatura de QoS em DDS é dominada por trabalhos anteriores à era LLM
   (2003–2024) e concentrada em smart-grid/IoT; nenhum achado é
   reutilizável como workload de agentes.

---

## 7. Obras aceitas mas não publicadas (classificadas à parte)

Pela regra do plano, estas **não podem** ser a fundamentação principal. São
listadas para registro e para possível uso como leitura de apoio.

| Obra | Identificador | Ano | Licença | Situação | Citações (OpenAlex, 2026-12-09) |
|---|---|---|---|---|---|
| *Towards a Science of Scaling Agent Systems* (Yubin Kim et al.) | `10.48550/arXiv.2512.08296` (v1 09 Dez 2025) | 2025 | arXiv non-exclusive | **somente preprint**; `is_published: false`, `submittedVersion` | 272 |
| *MAS-FIRE: Fault Injection and Reliability Evaluation for LLM-Based Multi-Agent Systems* (Zhuangbin Chen et al.) | `10.48550/arXiv.2602.19843` (v1 23 Fev 2026) | 2026 | CC BY-NC-ND 4.0 | **somente preprint** | 47 |
| *A Survey on Experimental Performance Evaluation of DDS Implementations* (Kaleem Peeroo) | `10.48550/arXiv.2310.16630` (v1 25 Out 2023) | 2023 | arXiv non-exclusive | **somente preprint** | 7 |
| *SHIELDA: Structured Handling of Exceptions in LLM-Driven Agentic Workflows* | `10.48550/arXiv.2508.07935` | 2025 | não verificado | **somente preprint** | 20 |

Nenhuma das quatro foi promovida a candidato principal nesta etapa.

---

## 8. Divergências em relação ao levantamento anterior

| # | Levantamento anterior (2026-10-04) | Verificação de 2026-12-09 | Evidência |
|---|---|---|---|
| 1 | REALM-Bench: "arXiv 2025", licença arXiv non-exclusive | **REALM-Bench foi publicado no KDD '26**: DOI `10.1145/3770854.3785692`, pp. 2652–2662, Jeju Island, 2026-04-20, autores Longling Geng e Edward Y. Chang. O título publicado acrescenta o subtítulo "on Real-world, Dynamic Planning and Scheduling Tasks" | Crossref + OpenAlex (`publishedVersion`, KDD) — P |
| 2 | Agent Spec: ACM CAIS 2026 lido "só em resumo" | DOI, páginas (404–418), data (2026-05-26), venue (CAIS '26, San Jose) e **licença CC BY 4.0** confirmados por Crossref; o preprint arXiv v4 já havia sido lido integralmente | Crossref — P |
| 3 | "Acesso direto ao ACM DL bloqueado (403)" | **Reproduzido nesta sessão**: `doi.org/10.1145/3832783.3837437` resolve para uma página de desafio Cloudflare | observação direta — P |
| 4 | — | Novo: o bloqueio do ACM DL **não** impede a verificação de metadados: o Crossref devolve título, autores, venue, páginas, data e licença canônicos | Crossref — P |
| 5 | — | Novo: o repositório `ulab-uiuc/AgentProtocols` é **o link "Software" da própria página PMLR** do ProtocolBench, o que fecha a cadeia de proveniência | PMLR — P |

Nenhuma das conclusões do levantamento anterior foi refutada; a única correção
material é o item 1, que **promove** REALM-Bench de preprint a obra publicada e
altera sua licença de reutilização.

---

## 9. Ressalvas e itens não verificados

1. **ACM DL e IEEE Xplore inacessíveis.** `dl.acm.org` respondeu com desafio
   Cloudflare e `ieeexplore.ieee.org` falhou na rede. Consequência: as duas
   obras DDS (§3.6 e §3.7) e o AgentChaos (§3.5) têm **metadados e resumos
   verificados por registro secundário**, mas **texto integral não verificado**.
   Os números de resultado do AgentChaos citados na §3.5 vêm do **README do
   artefato**, não do artigo.
2. **Número de execuções (R) do ProtocolBench não obtido.** O texto do artigo
   parametriza R ("R independent runs with distinct seeds"), mas o valor
   numérico está no Apêndice F.1.1, fora do trecho lido; o próprio artigo não
   reporta R nas tabelas de GAIA e Fail-Storm, onde também não há IC nem
   variância. **Não verificado**; impacta a comparação direta de taxa de
   sucesso e de recuperação.
3. **Licença CC BY 4.0 do PMLR não confirmada.** A página do editor e o FAQ
   consultados não declaram a licença do artigo de forma explícita; apenas o
   copyright "The authors and PMLR 2026". O texto integral do PDF não pôde ser
   inspecionado além do limite de tamanho da ferramenta de leitura. Verificar
   antes de reproduzir figuras.
4. **Padrão IEEE `10296359` não confirmado.** Não foi possível verificar que o
   documento IEEE citado no enunciado corresponde ao DOI
   `10.1109/RTCSA58653.2023.00030` (§3.7).
5. **Código do DDS-Perf inacessível e sem versão.** GitLab institucional exige
   credencial; não há SHA nem licença verificáveis. O repositório foi
   observado com um aviso de incidente de segurança que invalidou tokens e
   desabilitou 2FA — situação a reavaliar antes de qualquer tentativa de
   acesso.
6. **Artefato oficial da obra de confiabilidade não localizado.** Não existe
   repositório público das 12 métricas; o repositório `princeton-pli/hal-harness`
   está **arquivado** e é o harness do leaderboard HAL, não o código da obra. A
   reimplementação `imthi16/agent-reliability-harness` é de terceiro e sem
   licença declarada.
7. **Divergência de proveniência do MultiAgentBench.** Dois repositórios MIT
   coexistem com conteúdo e cronologia distintos; o resumo do Anthology e o do
   arXiv apontam para URLs diferentes. A escolha do repositório de referência
   é uma decisão de congelamento de versão (ver `BENCHMARK_SELECTION.md`).
8. **Divergência de contagem de modelos** entre o preprint arXiv (14) e o
   resumo do PMLR (15) da obra de confiabilidade.
9. **Defeito de URL no README do ProtocolBench**
   (`MultiagentBench/Multiagent-Protocol` → 404) pode afetar clonagem
   automatizada de derivados.
10. **Repositório REALM-Bench sem licença declarada.** A API do GitHub não
    devolve campo de licença; a redistribuição de código derivado depende de
    autorização dos autores.
11. **Contagens de citação são dinâmicas.** Os números em §3 e §7 foram
    lidos do OpenAlex em 2026-12-09 e servem como indicadores de impacto, não
    como critério de seleção.
12. **Nenhuma chamada de inferência paga foi feita**, nenhum binário de
    terceiros foi baixado ou executado, e nenhum arquivo do repositório foi
    alterado além dos três documentos autorizados.
