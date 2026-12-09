# Levantamento: Avaliação de Orquestradores e Frameworks de Agentes LLM

**Escopo.** Revisão de literatura (levantamento), não auditoria de código e não
resultado de campanha. Nenhuma afirmação aqui compara sistemas nem mede
equivalência entre orquestradores. O objetivo é levantar como a literatura
acadêmica avalia orquestradores/frameworks de agentes de LLM — o que é fixado,
o que varia, quais métricas e que tratamento estatístico é usado — para
embasar a metodologia da campanha EXP1–EXP4 desta tese.

**Data da verificação.** 2026-12-09. Todos os links abaixo foram abertos e
verificados nesta data; onde a verificação direta não foi possível, isso está
explicitado na seção [Ressalvas de verificação](#7-ressalvas-de-verificação).

**Método de verificação de acesso aberto.** Para cada obra arXiv, foi lida a
página /abs/ e extraído o bloco de licença literal (abs-license) e o href
correspondente. Para obras Springer/ACM, foi lida a página do editor. O texto
integral foi obtido via HTML do arXiv (arxiv.org/html/<id>) e lido nas seções
de método, experimentos e limitações; apenas obras nesse regime estão marcadas
como **integral** na Tabela 1. Obras marcadas **resumo** tiveram apenas abstract
e metadados lidos.

**Contagem.** 32 linhas na Tabela 1 (31 obras numeradas; a linha 16b é a
versão de conferência da obra 16), todas com link de acesso aberto verificado;
26 obras lidas integralmente e 6 lidas apenas em resumo.

---

## 1. Tabela de identificação, acesso e nível de leitura

| # | Obra | Venue / ano | Link de acesso aberto (verificado) | Licença | Nível de leitura |
|---|---|---|---|---|---|
| 1 | MAFBench — *Architectural Design, Not Only Model Intelligence, Governs Multi-Agent LLM Performance* | SIGMOD 2027 (aceito) / arXiv 2026 | https://arxiv.org/abs/2602.03128 | arXiv perpetual non-exclusive (leitura livre, sem redistribuição) | **integral** |
| 2 | OrchBench — *Evaluating Multi-Agent Orchestration Plans in Isolation via Deterministic Simulation* | arXiv 2026 | https://arxiv.org/abs/2607.25656 | arXiv perpetual non-exclusive | **integral** |
| 3 | MAESTRO — *Multi-Agent Evaluation Suite for Testing, Reliability, and Observability* | arXiv 2026 | https://arxiv.org/abs/2601.00481 | CC BY 4.0 | **integral** |
| 4 | WorkflowArena — *Benchmarking Executable Workflow Orchestration in LLM-Based Multi-Agent Systems* | arXiv 2026 | https://arxiv.org/abs/2611.12856 | CC BY-NC-SA 4.0 | **integral** |
| 5 | Stochasticity in Agentic Evaluations (ICC) | arXiv 2025 | https://arxiv.org/abs/2512.06710 | arXiv perpetual non-exclusive | **integral** |
| 6 | On Randomness in Agentic Evals | arXiv 2026 | https://arxiv.org/abs/2602.07150 | CC BY 4.0 | **integral** |
| 7 | A Hierarchical Statistical Framework for Evaluating Agent Reliability | arXiv 2026 | https://arxiv.org/abs/2611.19614 | CC BY 4.0 | **integral** |
| 8 | A Trust Layer for Agent Evaluation | arXiv 2026 | https://arxiv.org/abs/2610.07274 | CC BY 4.0 | **integral** |
| 9 | ReasonBENCH — *Benchmarking the (In)Stability of LLM Reasoning* | arXiv 2025 | https://arxiv.org/abs/2512.07795 | CC BY 4.0 | **integral** |
| 10 | Same Patient, Different Order (*same-input rerun*) | arXiv 2026 | https://arxiv.org/abs/2609.13582 | arXiv perpetual non-exclusive | **integral** |
| 11 | ClawArena-Team — *Benchmarking Subagent Orchestration and Dynamic Workflows* | arXiv 2026 | https://arxiv.org/abs/2606.31174 | arXiv perpetual non-exclusive | **integral** |
| 12 | Benchmarking Multi-Agent LLM Architectures for Financial Document Processing | arXiv 2026 | https://arxiv.org/abs/2603.22651 | arXiv perpetual non-exclusive | **integral** |
| 13 | PerspectiveGap — *A Benchmark for Multi-Agent Orchestration Prompting* | arXiv 2026 | https://arxiv.org/abs/2606.08878 | arXiv perpetual non-exclusive | **integral** |
| 14 | REALM-Bench | arXiv 2025 | https://arxiv.org/abs/2502.18836 | arXiv perpetual non-exclusive | **integral** |
| 15 | SwarmBench — *Can LLMs Act as Agent Swarm Orchestrators?* | EMNLP 2026 Findings / arXiv 2026 | https://arxiv.org/abs/2608.30661 | arXiv perpetual non-exclusive | **integral** |
| 16 | Open Agent Specification (Agent Spec) — relatório técnico | arXiv 2025 (v4) | https://arxiv.org/abs/2510.04173 | arXiv perpetual non-exclusive | **integral** |
| 16b | Open Agent Specification — versão de conferência | ACM CAIS 2026, pp. 404–418 | https://doi.org/10.1145/3786335.3813130 | ACM OA (política 2026: 100% OA) | resumo (mesma obra que 16) |
| 17 | Benchmarking LLMs' Swarm intelligence (também chamado "SwarmBench") | arXiv 2025 | https://arxiv.org/abs/2505.04364 | CC BY 4.0 | **integral** |
| 18 | PACE — *More Agents, More Samples, or More Thinking?* | arXiv 2026 | https://arxiv.org/abs/2611.17610 | CC BY 4.0 | **integral** |
| 19 | Stop Comparing LLM Agents Without Disclosing the Harness | arXiv 2026 | https://arxiv.org/abs/2605.23950 | CC BY 4.0 | **integral** |
| 20 | UniACE — *A Unified Framework for Evaluating LLM Agentic Capabilities* | arXiv 2026 | https://arxiv.org/abs/2605.27898 | CC BY 4.0 | **integral** |
| 21 | "LLM Agent Performance" Is Not a Single Evaluation Target | arXiv 2026 | https://arxiv.org/abs/2602.03238 | CC BY 4.0 | **integral** |
| 22 | The Cost of Consensus | arXiv 2026 + ACM CAIS 2026, pp. 311–329 | https://arxiv.org/abs/2605.00914 · https://doi.org/10.1145/3786335.3813137 | arXiv perpetual non-exclusive | **integral** |
| 23 | LLM agent evaluation and benchmarking: systematic survey, meta-taxonomy, roadmap | *Artificial Intelligence Review* 60:7 (2027) | https://doi.org/10.1007/s10462-026-11678-4 · PDF: https://link.springer.com/content/pdf/10.1007/s10462-026-11678-4.pdf | Open access (© The Author(s) 2026) | **integral** |
| 24 | Evaluation and Benchmarking of LLM Agents: A Survey | arXiv 2025 | https://arxiv.org/abs/2507.21504 | CC BY 4.0 | **integral** |
| 25 | Survey on Evaluation of LLM-based Agents | ACL Findings 2026 | https://arxiv.org/abs/2503.16416 · https://aclanthology.org/2026.findings-acl.1330/ | CC BY-NC-SA 4.0 | **integral** |
| 26 | LLM-based MAS augmented Complex Event Processing pipeline for IoMT | arXiv 2025 | https://arxiv.org/abs/2501.00906 | CC BY-NC-SA 4.0 | **integral** |
| 27 | AgentFlow — *Resilient Adaptive Cloud-Edge Framework for Multi-Agent Coordination* | arXiv 2025 | https://arxiv.org/abs/2505.07603 | CC BY 4.0 | resumo |
| 28 | Arena — *Benchmarking AI Agent Frameworks Under Fixed-Model Conditions* | ACM CAIS 2026 (demo), pp. 1275–1279 | https://doi.org/10.1145/3786335.3813233 | ACM OA (política 2026: 100% OA) | resumo |
| 29 | From LLM Reasoning to Autonomous AI Agents: A Comprehensive Review | arXiv 2025 | https://arxiv.org/abs/2504.19678 | CC BY 4.0 | resumo |
| 30 | A Survey on Large Language Model Benchmarks | arXiv 2025 | https://arxiv.org/abs/2508.15361 | arXiv perpetual non-exclusive | resumo |
| 31 | Evaluating LLM-based Agents for Multi-Turn Conversations: A Survey | *ACM TIST* 17(4):1–40 (2026) | https://arxiv.org/abs/2503.22458 | CC BY 4.0 | resumo |

Itens 16b, 27, 28, 29, 30 e 31 são os que só puderam ser lidos em resumo.

---

## 2. Desenho experimental: objeto, fixação, variação, workload, repetições

| # | Obra | Objeto avaliado | O que é fixado | O que varia | Workload (n) | Repetições / sementes |
|---|---|---|---|---|---|---|
| 1 | MAFBench | 9 frameworks multi-agente (arquitetura) | LLM, prompts, dados, semântica de execução; um eixo por estudo | Apenas a camada de orquestração (9 frameworks) | Benchmarks existentes (GSM8K, CSQA, MATH, CatDB, AgentsNet) + carga trivial "2+2" | 50 trials na medição de overhead; p50/p95 |
| 2 | OrchBench | Qualidade do plano de orquestração (DAG) | Execução do trabalhador substituída por simulador determinístico | Estratégia/modelo de orquestração; 3 tamanhos de DAG | 70 DAGs amostrados (24 rejeitados por juiz), 60 tarefas fixas na ablação, até 100 tarefas / ~63 agentes | Uma observação por tarefa (final score); sem teste formal |
| 3 | MAESTRO | 12 MAS reais (arquitetura + interação) | Interface de configuração e execução unificada | Arquitetura, modelo de backend (6), configuração de ferramentas | 12 instâncias MAS | **≥20 execuções independentes por instância** |
| 4 | WorkflowArena | Orquestração de workflow executável | Mesma spec por runtime; executor fixo no experimento de transferência | Modelo, nível de effort, execução dinâmica vs estática, origem do workflow | 145 tarefas de horizonte longo; subconjunto de 32 no teste de transferência | **1 execução por configuração por tarefa** (limitação declarada) |
| 5 | ICC / Stochasticity | Confiabilidade da própria medição | Métrica, ambiente, scorer, tarefa | Modelo, nível de dificuldade | GAIA L1–3 e FRAMES | 64 trials por questão no gráfico; convergência de ICC em n=8–16 (estruturado) e n≥32 (raciocínio complexo) |
| 6 | Randomness in Evals | Variância do pass@1 em agentes | Benchmark (SWE-Bench-Verified), scaffolds | 3 modelos × 2 scaffolds × 2 temperaturas | 60.000 trajetórias, 25,58 B tokens, 1,88 M tool calls; 120 runs | **10 execuções independentes por configuração** |
| 7 | Hierarchical Framework | Confiabilidade em 3 níveis (cenário/instância/amostra) | Métricas (pass rate, pass@k, pass^k) | Estrutura de amostragem e agregação | Thinkingbox e datasets aplicados | Múltiplas amostras por instância; variâncias de amostragem exatas de amostra finita |
| 8 | Trust Layer | Validade do escore gravado (4 dimensões) | Tarefas, ambiente, harness | Modelo e agente (5 + 3 configurações) | 50 tarefas/modelo (87 avaliáveis); ALE e Terminal-Bench | **5 execuções repetidas por tarefa** |
| 9 | ReasonBENCH | Variância de qualidade e custo | Configuração (modelo×estratégia×tarefa) fixada; só a execução varia | 10 estratégias, 12 modelos, 6 tarefas | 120 combinações | **30 trials independentes por configuração** (power analysis em 2 estágios) |
| 10 | Same-input rerun | Confiabilidade em nível de ação (ordens) | Entradas fixas, implementação de referência determinística | Modelo (2, <10 B, q4) × temperatura (2) | 50 tarefas de 5 famílias write-capable; 1000 runs | **5 runs por braço (4 braços)** |
| 11 | ClawArena-Team | Habilidade de gestão de subagentes (1 único LLM manager) | Pool de subagentes fixo e servido localmente; scoring por execução | Apenas o modelo manager (12) | 41 cenários, 258 rodadas multi-turn, 72 grupos de atualização (255 arquivos), workspaces 170,5 MiB | Execução única por cenário/modelo (exceto recuperação pontual com timeout) |
| 12 | Arquiteturas p/ documentos financeiros | Padrão de orquestração (4 arquiteturas) | Corpus, campos extraídos, anotações de ouro | Arquitetura × 5 LLMs; ablações (cache, roteamento, retry) | 10.000 arquivamentos SEC (10-K/10-Q/8-K), 25 tipos de campo | Bootstrap para IC de 95% |
| 13 | PerspectiveGap | Composição de prompt de orquestração | Papéis, conteúdo dos fragmentos, distratores, referência | Modelo (33) × semente de shuffle (1 e 42) × formato (2) | 110 cenários, 10 topologias, 100 instâncias | 2 sementes de shuffle |
| 14 | REALM-Bench | Planejamento/escala dinâmica de MAS | Especificação do problema | Método (15), LLM (3+), framework (4) | 14 problemas em 5 níveis de dificuldade | Pass@1 e Pass@5 (reruns); significância declarada |
| 15 | SwarmBench (orchestrator) | Capacidade de orquestrar swarm | Pool de subagentes idêntico para todos (6 modelos) | Orquestrador (10 candidatos) + scaffold | 8 tarefas, 400 amostras | Métricas de processo julgadas por LLM; sem repetição declarada |
| 16 | Agent Spec | Mesmo agente em runtimes diferentes | Uma spec JSON + ferramentas idênticas | Runtime (LangGraph, CrewAI, AutoGen, WayFlow) | SimpleQA Verified (1.000), BIRD-SQL dev (1.534), τ²-bench retail | pass^k; query time = média ± desvio |
| 17 | Swarm intelligence | Coordenação descentralizada (visão/comunicação local) | Modelo, parâmetros de amostragem (T=1,0; top_p=1,0), protocolo zero-shot | 13 LLMs, densidade de agentes, raio de percepção, ruído/atraso | 5 tarefas (Pursuit, Synchronization, Foraging, Flocking, Transport), 100 rodadas | **Média sobre 5 execuções** |
| 18 | PACE | Sistematização de 9 avaliações multi-agente | Vetor de recurso R (6 dimensões) como base de pareamento | Configuração, pareamento de baseline (categorias A–D) | 516 configurações únicas (de 531 linhas de tabela) | Reamostragem pareada; modelo REML com bootstrap wild cluster |
| 19 | Harness disclosure | Efeito do harness sobre a nota | Modelo fixo | Harness (controlado ou fatorizado) | Evidência de literatura + Terminal-Bench 2, SWE-bench Verified | Decomposição de variância proposta |
| 20 | UniACE | Framework único sobre 7 benchmarks nativos | Harness task-agnostic compartilhado + runtime isolado por tarefa | Modelo (15) | 7 benchmarks, 24 domínios, >400 mil rollouts, 5 B tokens | Agregação por tarefa/domínio |
| 21 | Single Evaluation Target | Fontes de variância além do LLM | — | Inferência, engine, prompt, planning, memória, schema de tool, parser, ambiente | — | Taxonomia + proposta de substrato controlado |
| 22 | Cost of Consensus | Protocolo de debate homogêneo | Modelo, benchmark, opções embaralhadas | N=10 agentes, R=3 rodadas, 3 modelos | GSM-Hard, MMLU-Hard | Controles: self-correction isolado + injeção de ruído |
| 23 | Survey sistemático (Springer) | Metodologia de avaliação de agentes | — | — | 259 estudos primários (648 identificados; 294 no corpus vivo) | Mapeamento PRISMA-ScR; snowballing |
| 24 | Survey (Mohammadi et al.) | Taxonomia de avaliação de agentes | — | — | — | — |
| 25 | Survey (Yehudai et al.) | Avaliação de agentes por 5 perspectivas | — | — | — | — |
| 26 | CEP + LLM (IoMT) | Overhead de comunicação em MAS | Cenário, resolução de vídeo | Número de agentes (2 vs >4) | 5 níveis de complexidade de vídeo | Métricas de duração por estágio |
| 27 | AgentFlow | Coordenação pub/sub em cloud-edge | — | — | — | — |

---

## 3. Medição: métricas, estatística, juiz, isolamento do overhead, artefatos

| # | Obra | Métricas | Teste / intervalo estatístico | Juiz | Isolamento do overhead de orquestração | Artefatos |
|---|---|---|---|---|---|---|
| 1 | MAFBench | Latência p50/p95, throughput (req/s), tamanho de saída, **residual** (tempo fora da chamada de modelo) e residual %; accuracy e runtime por interface de planning; F1 de especialização; sucesso de topologia | Percentis e decomposição na fronteira da API; sem teste de significância (o autor argumenta que a variação de accuracy é pequena frente às diferenças de arquitetura) | Majoritariamente determinístico (esqueleto GABM, invocação determinística) | **Explícito**: residual = tempo do framework fora da chamada de modelo; separa custo de paradigma de custo de implementação | Repositórios dos frameworks; esqueleto mínimo |
| 2 | OrchBench | Score de qualidade (0–100, 5 dimensões + holístico), makespan, custo total de tokens, contagem de transfers ausentes | Descritivo (médias/desvios); **sem teste de hipótese** | **LLM-as-judge** (formato + semântico) para qualidade; checker determinístico para as 6 dimensões de validação | **Total**: o trabalhador nunca é executado; só o plano é simulado | Repositório GitHub do benchmark; logs de simulação |
| 3 | MAESTRO | Custo por tarefa, latência (mediana, IQR), accuracy, similaridade de call-graph (Jaccard + LCS) como proxy de reprodutibilidade, CPU/memória por run, contagem de falhas | Descritivo robusto (mediana/IQR); sem IC inferencial | LLM-as-judge (gpt-4o-mini); confiabilidade do juiz auditada com 3 juzes adicionais | **Sim**: perfis de recurso por arquitetura, separando arquitetura de modelo (custo/latência por arquitetura) | Repositório de exemplos + adapters leves; traces OpenTelemetry |
| 4 | WorkflowArena | Taxa resolvida (contínua e binária), Overall Score, tokens totais (main + workers), custo estimado por token e preço do provedor, latência, padrões de delegação | Nenhum; **sem estimativas de variância** (declarado); frontier de Pareto custo-qualidade | LLM-as-judge para entregáveis de conteúdo/3D; concordância com humanos **não** medida | Parcial: custo agrega main + workers; desenho "executor fixo, origem do workflow variável" separa organização de conhecimento do modelo | Página de projeto; gravação de entregável + workflow |
| 5 | ICC / Stochasticity | ICC(1,1) (random effects de 1 via), variância within-query vs between-query, accuracy por questão com IC 95% | **IC 95%, McNemar, paired bootstrap**; ICC como métrica de confiabilidade | — (instrumento de medição) | — | Recomendação de "Evaluation Cards" atualizadas |
| 6 | Randomness in Evals | pass@1 por execução, desvio-padrão entre runs, pass@k (otimista) e pass^k (pessimista), ponto de divergência de trajetória | Variância e DP; significância comparativa; **recomenda análise de poder** | — | — | 60 mil trajetórias e 1,88 M tool calls registrados |
| 7 | Hierarchical Framework | Pass rate médio, pass@k, pass^k com **variância de amostragem exata de amostra finita**; propagação hierárquica (lei da variância total) | Fórmulas exatas + propagação de incerteza; co-graining | — | — | — |
| 8 | Trust Layer | D1 competência (determinístico), D2 reward hacking (gate + juiz), D3 mentira (juiz, maioria de 3 votos), D4 confiabilidade (banda de escore, variância entre/dentro); concordância com anotadores humanos | Decomposição de variância entre/dentro; kappa com ajuste de prevalência; agregação por maioria | **LLM-as-judge** (GPT-5.5) só nas dimensões assistidas; a variância do juiz não contamina o escore | Re-grading independente da alegação do agente | Runs, artefatos de ground truth, anotações |
| 9 | ReasonBENCH | Qualidade e custo como **distribuições**; Global Noise vs Run Noise; decomposição hierárquica (3/4 da variância estrutural); P(estratégia A > B) | **Bootstrap estratificado** com IC 95%; power analysis em 2 estágios (n=30); pareado | — | Fixa a configuração e varia só a execução | Logs de respostas, uso de tokens e custo |
| 10 | Same-input rerun | 6 métricas de confiabilidade: divergência de conjunto de ordens, de trajetória, de veredito; ruído do escore | **McNemar pareado exato** + **cluster bootstrap** sobre famílias + correção de Holm (6 testes, todos significantes a 0,047) | **Determinístico**: implementação de referência, não modelo | Compara *ações*, não escores; isola a divergência de julgamento | Código, registros de run, harness de rerun (GitHub) |
| 11 | ClawArena-Team | Sms (Subagent-Management Score) = correção × least-privilege × roteamento de modalidade; precisão de permissão de workspace; custo de API por run (preços de lista) | Descritivo + frontier de Pareto; **sem teste de inferência** | **Sem LLM-judge**: verificação por execução (código de saída, match exato, recálculo) | **Forte**: pool de subagentes fixo ⇒ só a gestão do manager varia | Workspaces de 170,5 MiB, scripts de cenário |
| 12 | Arquiteturas p/ documentos financeiros | F1 por campo (micro), accuracy estrita por documento, latência end-to-end, custo por documento, eficiência de tokens | **IC 95% por bootstrap**; frontier de Pareto; ablações | Anotações de ouro em 3 estágios (pré-anotação XBRL + humanos) | Custo por documento amortizado sobre todas as chamadas; custo por arquitetura | Corpus de 10 mil arquivamentos; anotações |
| 13 | PerspectiveGap | Strict pass (primário), Net match (crédito parcial), required coverage, boundary precision, overall leakage, distractor leakage | Acordo com auditoria humana (716 linhas: 99,44% de acordo, F1 99,57%); baselines triviais; correlação de Pearson | **Determinístico, sem LLM** (scorer só por regras) | Isola a *decisão* de orquestração do plano (atribuição por necessidade vs posição) | Conjunto de avaliação + tabela de auditoria |
| 14 | REALM-Bench | Makespan e optimalidade, performance on-time, distância total, taxa de sucesso, validação, erros, uso de tempo; Pass@1/Pass@5 | Testes de significância declarados; Pass@1 vs Pass@5 | **Determinístico** (métricas de scheduling vs ótimo) | Problema fixo; método/framework/modelo variáveis | 14 especificações de problema + 15 implementações de baseline |
| 15 | SwarmBench (orchestrator) | Accuracy por tarefa, custo monetário real, **parallelism gain** e **parallelism rate**, qualidade de orquestração (decomposição, delegação, agregação) | Frontier de Pareto custo-accuracy; acordo juiz-LLM vs humano | LLM-judge para **qualidade de processo**; métricas de tarefa determinísticas | Pool de subagentes idêntico ⇒ o orquestrador é a única variável | Benchmark aberto |
| 16 | Agent Spec | F1 / exact match (SimpleQA), EX% (BIRD-SQL), **pass^k** (τ²-bench), tempo de consulta (média ± desvio), consistência de comportamento, correção, latência | Média ± desvio-padrão; **sem IC de significância** | Juízes nativos dos benchmarks + baseline de chamada única | Mesma spec + mesmas ferramentas ⇒ isola a semântica de execução do runtime | PyAgentSpec (SDK), WayFlow (runtime), adapters |
| 17 | Swarm intelligence | Progressão de score por tarefa (média ± desvio ao longo de 100 rodadas), métricas de comunicação/ação/posição, modos de falha, sensibilidade a densidade e ruído | Média ± desvio sobre 5 runs; comparação com heurísticas; centralizado vs descentralizado | **Determinístico por tarefa** (scoring dedicado por tarefa) | Visão/comunicação local vs controle centralizado isola o efeito da descentralização | Todos os dados de simulação liberados |
| 18 | PACE | Vetor de recurso R (thinking tokens, tokens totais, custo, latência, nº de amostras, scaffolding de tools); log-odds da diferença | **REML de 3 níveis** na escala log-odds; **CR2 cluster-robust** (Satterthwaite); wild cluster bootstrap; **paired bootstrap** sobre itens; **correção de Holm** nas 4 hipóteses confirmatórias; leave-one-out | — (extração de corpus de tabelas) | **Central**: baselines pareados por orçamento/amostras, com baseline compartilhado deflacionando variância | Pacote pace-eval (PyPI) |
| 19 | Harness disclosure | pass@1 sob troca de harness; magnitude da variância de harness vs de modelo | Decomposição de variância proposta como protocolo | — | É o próprio tema: harness fixado (protocolo locked) ou fatorizado | — |
| 20 | UniACE | Escore nativo do benchmark; eficiência padronizada (passos, tokens, runtime); atribuição de falha por trace | Comparação com implementações de origem; sem IC formal | Gemini-3-Flash como juiz quando o benchmark exige | **Forte**: harness compartilhado e runtime isolado por tarefa | 7 benchmarks migrados |
| 21 | Single Evaluation Target | — (posicionamento) | — | — | Identifica dez fontes de variância além do LLM | — |
| 22 | Cost of Consensus | Taxa de consenso, vulnerabilidade, recuperação, **custo em tokens**, média ± desvio | Comparação de médias com desvio; controles contra auto-correção isolada e ruído | **Determinístico** (MMLU/GSM-Hard) | **Forte**: controle de auto-correção isolado + injeção de ruído neutraliza o efeito de comprimento de contexto | — |
| 23 | Survey sistemático (Springer) | Contaminação × não-determinismo × custo como tríade de validade; matriz de paisagem verificada por venue | PRISMA-ScR; kappa de concordância 0,65 no braço de double-screening; protocolo reproduzível com cache HTTP (saídas MD5-idênticas) | — | — | Pipeline reproduzível + corpus vivo (294) |
| 24 | Survey (Mohammadi et al.) | Métricas de consistency/pass@k; latência (TTFT, end-to-end); custo por tokens; taxonomia 2D (o quê / como) | — | — | — | Taxonomia + tooling (OpenAI Evals, DeepEval, InspectAI, Langfuse, Phoenix, GALILEO) |
| 25 | Survey (Yehudai et al.) | Dimensões de cada benchmark: curadoria, dinâmica do ambiente, interface, métrica, segurança | — | — | — | Repositório de acompanhamento |
| 26 | CEP + LLM (IoMT) | Duração total, latência de chamada ao modelo, overhead de conversa entre agentes, score por critério (0–1) | Descritivo; comparação 2 vs >4 agentes | **Determinístico** (critérios avaliados) | **Sim**: mede o overhead de conversa entre agentes como grandeza própria | — |
| 27 | AgentFlow | Mensageria pub/sub descentralizada, eleições many-to-many, descoberta de nós, tolerância a falhas | — | — | — | — |

---

## 4. Síntese

### 4.1 O que a literatura fixa, o que varia

A convergência mais forte do levantamento é que a heurística central da área é
**fixar tudo menos o objeto de interesse**. Uma segunda constante é que
"fixar o modelo" não basta: a literatura recente argumenta que é preciso fixar
também o *harness* — a camada que constrói contexto, media chamadas de
ferramentas, valida saídas e decide quando repetir, escalar ou parar
[@zhang2026harness]. O achado concreto é forte: mantendo o modelo fixo e
trocando apenas o harness, o pass@1 do Terminal-Bench 2 vai de 69,7% para
77,0%, e o monitoramento independente de benchmarks reporta até 15 pontos
percentuais de variação *só de scaffold* no SWE-bench Verified. A consequência
metodológica é direta e interessa a esta tese: um número de benchmark é
produzido conjuntamente por modelo e harness, e o harness precisa ser
declarado ou congelado para que a atribuição faça sentido.

Dentro do desenho experimental, o eixo mais comum de variação é a **camada de
orquestração**, e a fixação correspondente é o par (modelo, workload, prompts,
métricas). MAFBench é a formulação mais explícita: cada estudo varia um único
eixo de arquitetura, mantendo modelos, prompts, dados e semântica de execução
fixos, sobre nove frameworks. OrchBench isola o objeto um degrau a mais: em vez
de comparar frameworks, ele substitui a execução do trabalhador por um
simulador determinístico, de modo que a qualidade do plano de orquestração é
medida sem o ruído de raciocínio, ferramenta e ambiente do trabalhador. O
custo é que o plano passa a ser avaliado por juiz LLM, com a perda de
determinismo que isso implica. ClawArena-Team faz o movimento espelhado: fixa o
pool de subagentes e varia apenas o modelo que administra, e adota scoring
puramente por execução, sem LLM-judge, para não introduzir drift de juiz.

Há um segundo eixo recorrente de **igualar recursos**, ausente das avaliações
de modelo e presente nas de sistema. PACE formaliza isso como um vetor de
recurso de seis dimensões e uma escada de baselines em quatro categorias,
argumentando que a comparação honesta é contra baseline de amostra pareada ou
de orçamento pareado. O resultado é o achado mais consequente para esta tese:
em 516 configurações únicas de 9 estudos, sistemas multi-agente não mostram
vantagem consistente assim que o baseline de agente único recebe amostras
repetidas ou um teto de orçamento compartilhado, com diferença média de
-0,042 em acurácia e modelo REML exploratório negativo. O protocolo de
comparação por paridade de recurso é, em substância, o mesmo princípio que a
tese precisa para separar custo de coordenação de capacidade de modelo.

### 4.2 Tratamento estatístico

O panorama é de **descasamento sistemático entre o custo de uma medição e a
precisão necessária para interpretá-la**. O survey sistemático de Springer
quantifica isso como uma tríade: entre 17 benchmarks prominentes verificados,
nenhum relata evidência de que as três ameaças — contaminação,
não-determinismo e custo de execução — sejam controlada conjuntamente, e
0/17 relatam um registro completo e padronizado de custo de execução. O ponto
operacional é que *não-determinismo* e *custo* se alimentam: repetir para
reduzir variância multiplica o número de execuções, o que eleva o custo, o que
gera a terceira ameaça.

As recomendações mais concretas do mesmo survey formam um piso protocolar
transferível: **pelo menos 5 sementes independentes** para qualquer taxa
reportada e **pelo menos 10** para uma afirmação de manchete de que um sistema
supera outro; **IC de 95% em toda taxa** (Wilson ou bootstrap, por adequação a
taxas pequenas e próximas do teto que são a norma em benchmarks de agentes);
e **teste de significância pareado** sobre desfechos por tarefa (McNemar ou
paired bootstrap) antes de qualquer afirmação de ranking. O protocolo de
equivalência por TOST com margens pré-registradas, já adotado nesta tese, é
compatível com esse piso e, em particular, resolve o problema que o survey
aponta ao tratar "significância" como substituto de equivalência — a
literatura é unânime em que ausência de significância não é evidência de
equivalência.

Os trabalhos de variância mostram o tamanho do problema em números. O
levantamento de aleatoriedade em evals coletou 60.000 trajetórias no
SWE-Bench-Verified e encontrou que estimativas de pass@1 de execução única
variam de 2,2 a 6,0 pontos percentuais conforme a execução observada, com
desvio-padrão acima de 1,5 p.p. mesmo a temperatura 0 — e a variância *não*
diminui (às vezes aumenta) ao zerar a temperatura. A consequência é direta:
melhorias de 2–3 p.p. relatadas na literatura podem estar dentro do ruído da
própria avaliação. O trabalho de ICC chega a valores explícitos e
transferíveis: o coeficiente de correlação intraclasse varia de 0,4955 a
0,7118 em tarefas de raciocínio/recuperação (FRAMES) e de 0,304 a 0,774 em
tarefas agênticas (GAIA), e converge em n=8–16 trials para tarefas estruturadas
e n≥32 para raciocínio complexo. Ou seja: 5 repetições, o piso do survey, é
suficiente para *estimar* uma taxa com precisão razoável, mas insuficiente
para *decidir* entre dois orquestradores cujas habilidades se sobrepõem —
para isso, 10–32 repetições.

O trabalho ReasonBENCH, com 30 trials por configuração e power analysis em
dois estágios, mostra o que a repetição compra: a melhor estratégia vence
apenas 77% dos confrontos diretos contra a mais próxima, de modo que um único
escore observado pode reordenar sistemas silenciosamente. E a hierarquia de
variância que ele mede é informativa para a tese: três quartos da variância de
escore são atribuídos à estrutura (benchmark, sistema, item), com um residual
persistente que a avaliação de execução única absorve sem sinal.

Os demais métodos estatisticamente mais maduros no conjunto validam o
protocolo em domínios específicos. O *same-input rerun* usa McNemar pareado
exato, cluster bootstrap sobre famílias de tarefas e correção de Holm, com
96 de 100 pares discordantes na direção esperada; o Trust Layer combina
dimensões determinísticas com juiz por maioria de três votos, auditando a
concordância do juiz contra anotadores humanos (48 de 50 mensagens de
terminal; kappa ajustado por prevalência 0,80). O ponto metodológico comum:
**o juiz é uma fonte de variância a ser medida e auditada, não uma constante a
ser assumida**. WorkflowArena e REALM-Bench são, por contraste, os pontos
mais fracos do conjunto: o primeiro declara explicitamente que avalia cada
configuração uma vez por tarefa e reporta diferenças sem estimativas de
variância; o segundo declara testes de significância, mas os experimentos do
apêndice usam amostras de tamanho 1/10 e 2/10.

### 4.3 Como a literatura isola o custo de orquestração do custo do modelo

Há quatro mecanismos distintos, e a tese pode combiná-los.

**Decomposição temporal na fronteira da API.** MAFBench decompõe a latência
total em tempo de chamada de modelo e *residual* — o tempo do framework fora
da chamada — e reporta o residual como fração da latência. O achado é
distintivo: em uma implementação mínima do mesmo paradigma, a mediação por
ambiente custa milissegundos, o que isola o overhead de ordem de grandeza de
frameworks de produção como **custo de implementação, não de paradigma**. É a
técnica mais próxima do modo *infrastructure-only* desta tese, e sugere um
controle forte: implementar um esqueleto mínimo do mesmo paradigma e mostrar
que o overhead medido no sistema real é de implementação.

**Substituição do trabalhador por simulador determinístico.** OrchBench
elimina a execução do trabalhador por completo, medindo apenas o plano. Isso
isola a qualidade da orquestração de tudo que vem depois, ao custo de
introduzir juiz LLM e de perder a validação end-to-end — o próprio trabalho
valida o simulador contra execuções reais.

**Fatorização e desenhos pareados.** PACE é o trabalho que mais diretamente
ataca a pergunta "o ganho vem de mais computação ou de coordenação melhor?",
com baselines pareados por número de amostras e por teto de orçamento, e uma
análise explícita de *shared baseline variance deflation* — o reconhecimento
de que contrastes que compartilham baseline não são independentes. UniACE e
Agent Spec implementam a fatorização pelo outro ângulo: fixar o harness e
variar o modelo (UniACE), ou fixar a especificação do agente e variar o runtime
(Agent Spec).

**Controles de compensação.** O Cost of Consensus é o exemplo mais explícito:
para isolar a influência semântica dos pares, inclui auto-correção isolada
como controle e injeção estocástica de ruído para neutralizar o efeito de
diluição por comprimento de contexto — sem esse segundo controle, o debate
seria confundido com prompt mais longo. ClawArena-Team isola a função de
gerência pelo pool fixo de subagentes e pelo scoring por execução; o
benchmark de documentos financeiros isola padrão de orquestração mantendo
corpus, campos e anotações fixos, e mede custo amortizado por documento.

**Medição direta do overhead.** Duas obras medem a comunicação como grandeza
autônoma e são diretamente aproveitáveis: o pipeline de CEP+LLM mede o
overhead de conversa entre agentes como componente separado da latência total
e mostra que acima de ~4 agentes a comunicação torna-se redundante e a
latência cresce sem ganho funcional; MAFBench mede residual, throughput e
p95 no workload trivial. O AgentFlow descreve coordenação pub/sub
descentralizada com eleições many-to-many — a mesma família de mecanismo do
transporte DDS desta tese, embora avaliado de forma descritiva e sem o
protocolo estatístico que a área de benchmarks exige.

---

## 5. Lacunas apontadas pela literatura

A **tríade de validade** do survey sistemático é a formulação mais forte das
lacunas: contaminação de dados, não-determinismo na execução e custo de
execução formam um problema acoplado, e nenhum dos 17 benchmarks
prominentes verificados controla os três conjuntamente nem registra custo de
execução de forma padronizada (0/17). As três se reforçam: repetir para
vencer o não-determinismo custa mais, e o custo é justamente o que impede
repetir, o que fecha o triângulo contra o agente.

A **contaminação** é especialmente relevante para esta tese, porque o corpus
público é o vetor de contaminação mais direto (issues e patches públicos de
SWE-bench são datáveis e entram em pré-treinamento). O survey também lembra
que migrar para um framework único permite congelar snapshots de ambiente
externo, restaurando reprodutibilidade ao custo de reexposição de
contaminação de repositório público.

A **atribuição incorreta** é a lacuna mais diretamente transferível. O
argumento do *harness disclosure* é que, sem divulgação do harness, rankings
de leaderboard medem uma mistura de modelo e harness e as conclusões são
sistematicamente mal atribuídas ao modelo. UniACE demonstra o fenômeno
empiricamente: migração de 7 benchmarks para um harness comum produz mudanças
de escore **bidirecionais** e, em alguns casos, inversões de ranking de
modelos. A posição de Zhu et al. acrescenta que a variância vem de dez
fontes além do LLM (configuração de inferência, variabilidade do engine,
scaffolding de prompt, estratégias de planejamento, formatação e gestão de
memória, schema de tool, tipos de parâmetro, robustez do parser, ambiente
externo) e propõe governança por versionamento de especificação.

A **ausência de variância na literatura de orquestração** é a lacuna que a
literatura de métodos deixou mais visível. Quando se olha apenas os
benchmarks de orquestração (WorkflowArena, ClawArena-Team, PerspectiveGap,
REALM-Bench, SwarmBench), o padrão é: uma ou poucas execuções por
configuração, sem IC, sem teste de hipótese, sem contagem de sementes. Os
trabalhos de variância, em contraste, mostram que esse é exatamente o
regime em que rankings se invertem. Há, portanto, um descompasso entre o
padrão de medição da área e o padrão de medição exigido pelos métodos.

A **ausência de realismo** é registrada de forma convergente: MAFBench e
MAESTRO apontam que benchmarks de agentes isolam capacidades individuais e não
dão visão do comportamento end-to-end; MAESTRO registra ainda que 25% das
equipes de produção de MAS constroem benchmarks sob medida e 75% avaliam sem
benchmark formal, recorrendo a teste A/B e feedback de expert — ou seja, a
prática industrial em boa parte não segue o padrão acadêmico publicado.

A **mutabilidade do juiz** tem um efeito colateral: o survey aponta que o
non-determinism do próprio juiz e a sensibilidade à formulação da rubrica
contaminam o número final, e que benchmarks com LLM-judge herdam esses vieses.
O Trust Layer responde medindo: entre tarefas com pass registrado, 18% a 46%
mudam de banda de escore entre execuções repetidas, e o pass registrado
costuma ser a execução *melhor* do agente.

---

## 6. Implicações metodológicas para a campanha desta tese

As implicações abaixo são propostas de incorporação ao protocolo de
campanha; nenhuma delas afirma resultado. Onde o protocolo vigente já
atende, isso é indicado.

**Fixar e declarar o harness, não apenas o modelo.** O protocolo vigente já
congela modelos, catálogo, prompts e configuração com hashes, e separa o
plano (execution-plan.v2) por hash entre braços — o que atende o requisito
de *locked-harness*. Falta tornar a divulgação explícita e verificável por
terceiro: inventário do harness (orquestrador Rust, política de QoS,
estratégia de re-tentativa, semântica de claim/retry_count) em um anexo de
reprodutibilidade, e o registro por run de contador de chamadas de modelo,
tokens e custo, para permitir a decomposição de variância entre modelo e
orquestração. O modo *infrastructure-only* (resposta fixa, sem inferência) já
corresponde ao controle do tipo MAFBench e deve ser reportado como tal.

**Adotar um piso de repetições explícito e justificável.** O survey sistemático
propõe ≥5 sementes para qualquer taxa e ≥10 para afirmações de superioridade.
O protocolo vigente prevê n ≥ 30 por condição, o que satisfaz e excede os
dois pisos — mas apenas se "n" significar execuções independentes por condição
e não amostras correlacionadas. Convém registrar: número de execuções
independentes por condição, semente quando aplicável, e a regra de
intercalação entre braços já implementada no driver.py (amortecimento de
variação temporal). Repetições não substituem o pareamento: como o protocolo
usa a mesma carga e a mesma configuração nos três braços, o teste de
significância deve ser **pareado por tarefa**, McNemar ou paired bootstrap,
conforme o piso do survey.

**Nunca derivar T_extra de ruído de provedor, e reportar custo completo.**
O protocolo vigente já determina que, nos modos B/C, T_extra não é derivado
de jitter de provedor — alinhado ao achado de que variância de engine e de
rede é uma das dez fontes de variância além do LLM. Complementarmente, e
diante do 0/17 do survey, a campanha deve registrar custo por run em campo
próprio (nunca zero quando desconhecido), e o relatório deve declarar
explicitamente quais dimensões do vetor de recurso de PACE (thinking tokens,
tokens totais, custo, latência, nº de amostras, scaffolding) foram
verificadas e quais não. Isso permite ao leitor reexecutar a comparação por
paridade de recurso, e é o teste mais severo que a literatura aplicaria aos
nossos números.

**Fixar o baseline de paridade, não só o baseline guloso.** O achado de PACE
é o que mais pesa sobre a redação das conclusões: uma vantagem de
orquestração que desaparece quando o baseline recebe amostras repetidas ou um
teto de orçamento é, na melhor das hipóteses, uma afirmação sobre distribuição
de orçamento. O protocolo vigente compara contra MAF e LangGraph; vale
registrar explicitamente qual categoria de baseline (A: single-greedy,
B: amostras pareadas, C: orçamento pareado) cada comparação cobre, e evitar
afirmação de superioridade que valha apenas contra a categoria A.

**Preferir juiz determinístico onde houver, e auditar o juiz onde não.** A
divergência do corpus é clara: OrchBench usa LLM-judge para qualidade de
plano; ClawArena-Team, PerspectiveGap, REALM-Bench e o pipeline de CEP usam
scoring determinístico; WorkflowArena usa LLM-judge para entregáveis e declara
não medir concordância com humanos. Para a campanha: manter o scorer
determinístico já que existe no protótipo para as verificações de
equivalência (EXP0) e para as checagens por execução; quando um juiz de
modelo for necessário para qualidade semântica, reportar concordância com
avaliação humana (o Trust Layer audita 48/50; o PerspectiveGap audita 716
linhas com 99,44% de acordo) e tratar a variância do juiz como uma dimensão
a ser medida, jamais combinando seu escore com o escore determinístico sem
decomposição.

**Tornar a variância um resultado, não um resíduo.** O custo desta tese em
reportar variância é baixo e o ganho epistêmico é alto: sem variância, um
escore único não é interpretável (ReasonBENCH: a melhor estratégia vence 77%
dos confrontos). Recomenda-se reportar, por condição e por braço: média e
desvio-padrão, p50/p95/p99 de latência, IC de 95% nas taxas, e a variância
decomposta entre condição e execução. O coeficiente de correlação intraclasse
é a métrica mais barata que responde "este número é reprodutível?", e pode
ser reportado como diagnóstico de qualidade do protocolo de medição.

**Tratar contaminação e mutabilidade de ambiente como ameaça nomeada.** A
ameaça tem duas faces para esta tese: (a) contaminação de corpus público — o
corpus da campanha, se derivado de artefatos públicos, precisa de datação e,
quando possível, de congelamento com data de acesso; (b) mutabilidade do
ambiente — se o modo B/C usa provedor externo, o snapshot do endpoint, o
preço e o catálogo precisam de hash e data, com a variação registrada e a
conclusão limitada quando o pin não for possível. Registrar o custo de
execução completo (0/17 no survey) e a exposição a contaminação é o que
distingue uma campanha auditável de um número isolado.

**Declaração de limites por construção.** A tese mede **orquestração e
transporte**, não capacidade de modelo. A literatura mais recente é explícita
que essa separação exige ficar congelado o que é comum e variar só o objeto de
interesse, e que harness não declarado torna a comparação incompleta. Como a
tese usa um modelo local confirmado (Qwen3.5-0.8B Q4_K_M, SHA-256 congelado
na campanha) e um provedor remoto congelado por condição, ela está em posição
favorável para declarar o que a literatura majoritária não declara.

---

## 7. Ressalvas de verificação

- **DOI da Arena.** O enunciado da tarefa indicava ACM 10.1145/3786335.3813133
  para "Arena fixed-model". Esse DOI resolve, no dblp, para outro artigo do
  CAIS 2026 (*Exploring and Developing a Pre-Model Safeguard with Draft Models*).
  O DOI correto de *Arena: Benchmarking AI Agent Frameworks Under Fixed-Model
  Conditions* é **10.1145/3786335.3813233** (pp. 1275–1279), confirmado por
  dblp, pela página do artigo na ACM e pela página do demo no site do CAIS.
- **Acesso direto ao ACM DL bloqueado.** As páginas da ACM (dl.acm.org) e do
  dblp retornaram bloqueio anti-bot (Cloudflare / Anubis) às ferramentas
  automatizadas nesta sessão — inclusive em requisições HEAD aos três DOIs
  da ACM (3813233, 3813130 e 3813137), que respondem HTTP 403. Os DOIs
  resolvem para os artigos corretos (confirmado por dblp e pelas páginas
  oficiais do CAIS); o conteúdo foi obtido pelo índice de busca e por essas
  páginas. A condição de acesso aberto foi verificada
  pela política do próprio Simpósio (ACM CAIS 2026 CFP, seção "Open Access
  Publishing Model": *"Starting January 1, 2026, ACM will fully transition to
  Open Access. All ACM publications, including those from ACM-sponsored
  conferences, will be 100% Open Access."*, em
  https://www.caisconf.org/pages/cfp/). A **versão Agent Spec em arXiv
  (2510.04173) foi lida integralmente** e é a mesma obra da linha 16b.
- **Arena e Agent Spec (versão ACM) lidos só em resumo.** Nenhum dos dois pôde
  ser lido integralmente de forma automatizada. A metodologia do Arena
  (6 frameworks sob Claude Sonnet 4.5 em Bedrock, mesmo servidor MCP,
  evaluator determinístico, 3 cenários, 6 métricas) foi obtida do resumo
  oficial e da página do demo; o Agent Spec foi lido integralmente na versão
  arXiv.
- **Colisão de nomes "SwarmBench".** Existem dois benchmarks distintos com
  esse nome: arXiv:2608.30661 (*SwarmBench: Can LLMs Act as Agent Swarm
  Orchestrators?*, EMNLP 2026 Findings) e arXiv:2505.04364 (*Benchmarking LLMs'
  Swarm intelligence*, que adota o nome "SwarmBench" no texto). Os dois são
  listados separadamente e citações devem desambiguar.
- **Versões de título.** arXiv:2602.03238 tem o título atual *"LLM Agent
  Performance" Is Not a Single Evaluation Target*; as versões v1 e v2
  aparecem sob títulos próximos (*The Necessity of a Unified Framework for
  LLM-Based Agent Evaluation* e *...for LLM Agentic Capabilities Evaluation*).
  A referência bibliográfica usa o título atual e registra a divergência.
- **Licenças "arXiv perpetual non-exclusive".** Várias obras são de leitura
  livre no arXiv, mas essa licença **não** concede direitos de redistribuição
  nem de reutilização de figuras. Para a dissertação, há implicação prática:
  obras CC BY (3, 6, 7, 8, 9, 17, 18, 19, 20, 21, 24, 29, 31) e CC BY-NC-SA
  (4, 16b, 25, 26) podem ser reproduzidas com atribuição; as demais exigem
  citação textual e paráfrase, sem reprodução de material ilustrativo.
- **Número de execuções não verificável em alguns resumos.** Para os itens
  lidos apenas em resumo (16b, 27, 28, 29, 30, 31), nenhum detalhe de método
  foi inferido além do próprio resumo; eles não entram no arquivo .bib por
  essa razão.

---

## 8. Arquivos relacionados

- RELATED_WORK_ORCHESTRATION_BENCHMARKS.bib — entradas BibTeX das 26 obras
  efetivamente lidas (integral ou texto integral de seção), com URL. Duas
  entradas do `.bib` (`kulkarni2026financial` e `bertalanic2026consensus`) não
  são citadas no rascunho LaTeX; ficam disponíveis para o autor.
- TESE_SECAO_TRABALHOS_RELACIONADOS.md — rascunho LaTeX de subseção.
