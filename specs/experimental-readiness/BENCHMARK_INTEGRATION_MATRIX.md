# BENCHMARK_INTEGRATION_MATRIX — matriz de integração de benchmarks

**Escopo.** Mapeia, para cada benchmark selecionado em
`BENCHMARK_SELECTION.md`, os **três braços** (DDS, MAF, LangGraph), o **modo
experimental aplicável** (Modo A controlado / Modo B sistema completo) e a
**classificação de integração**. Nenhum adaptador foi implementado: esta é a
matriz de decisão e de escopo que precede a implementação.

**Data.** 2026-12-09.

**Subordinação.** Atende REQ-BENCH-002 de
`specs/experimental-readiness/REQUIREMENTS.md` e segue
`BENCHMARK_ADAPTERS.md` §1–§3.

---

## 1. Taxonomia de classificação de integração

As seis classes são as de `BENCHMARK_ADAPTERS.md` §1, aplicadas sem
extensões.

| Classe | Nome | Critério de aplicação nesta dissertação |
|---|---|---|
| 1 | **Reprodução direta** | o benchmark é executado como publicado, sem alteração de código, cenário, workload ou métrica |
| 2 | **Adaptação por interface** | a interface do benchmark (contrato de entrada/saída, ferramentas, formato de resultado) é preservada; a implementação interna é substituída |
| 3 | **Extensão metodológica** | workload e métricas originais são preservados e o desenho metodológico é estendido (novas condições, novas variáveis, novo protocolo) |
| 4 | **Reutilização apenas do workload** | reaproveita-se o conjunto de tarefas/cenários; métricas, validadores e execução são redefinidos |
| 5 | **Reutilização apenas da instrumentação** | reaproveita-se a instrumentação (métricas, taxonomia, formato de trace, protocolo estatístico); workload e sistemas são próprios |
| 6 | **Experimento específico da arquitetura proposta** | o experimento só existe por causa da arquitetura estudada e não tem equivalente publicado |

**Regra de rotulação.** Um único par (benchmark, cenário) pode receber mais de
uma classe quando parte do que se reaproveita é workload e parte é
instrumentação. Nesse caso, **as duas classes são registradas**, e a
classificação principal é a do componente que carrega a evidência científica.

**Proibição herdada.** Não se afirmar que um teste criado para o projeto
pertence originalmente a um benchmark externo (%BT%BENCHMARK_ADAPTERS.md` §1).

---

## 2. Matriz geral

Legenda: **A** = Modo A (execução controlada); **B** = Modo B (sistema
completo); **—** = não aplicável / não selecionado.

| Benchmark | Elemento reaproveitado | Braço DDS | Braço MAF | Braço LangGraph | Modo | Classe | EXP |
|---|---|---|---|---|---|---|---|
| ProtocolBench — *Streaming Queue* | cenário, driver, métricas, escala | sim | sim | sim | **A** | **3** (extensão metodológica) | EXP1, EXP3, EXP-C |
| ProtocolBench — *Fail-Storm Recovery* | cenário, agenda de falha, métricas | sim | sim | sim | **A** | **3** | EXP4 |
| ProtocolBench — *GAIA Document QA* | workload e judge | sim | sim | sim | **A** | **4** + **5** | EXP1b (secundário) |
| ProtocolBench — *Safety Tech* | — | **não** | **não** | **não** | — | — | — (não selecionado, §5.1) |
| ProtocolBench — *RouterBench* / ProtocolRouter | — | **não** | **não** | **não** | — | — | — (não selecionado, §5.1) |
| AgentChaos | taxonomia de 65 falhas, verificação de disparo, formato de trace | **via proxy local, não via SDK** | via SDK Python | via SDK Python | **A** | **5** | EXP4 |
| MultiAgentBench — *research* | workload, KPIs de marco, motor de avaliação | sim (reimplementação do loop de agente) | sim (backend novo) | sim (backend novo) | **A** (planos congelados) | **2** | EXP2 |
| MultiAgentBench — *minecraft*, *database*, *werewolf* | — | **não** | **não** | **não** | — | — | — (não selecionado, §5.2) |
| Open Agent Specification | spec declarativa, ferramentas, pass^k | **backend novo** | **backend novo** | **já suportado** | **A** + fixtures | **2** | EXP0 |
| Confiabilidade (12 métricas) | fórmulas + protocolo estatístico | sim | sim | sim | **A** | **5** | transversal (qualidade da medição) |
| REALM-Bench | 14 especificações de problema + scorer determinístico | sim | sim | sim | **A** | **4** | EXP1b (complementar) |
| ddsperf (CycloneDDS) | ferramenta, sem alteração | **só o braço DDS** | — | — | — | **1** (com restrição) | auxiliar de EXP3 |

---

## 3. Detalhe por benchmark

### 3.1 ProtocolBench

#### 3.1.1 *Streaming Queue* — classe 3, extensão metodológica

| Aspecto | Especificação |
|---|---|
| **O que do original é preservado** | definição do cenário (coordenador + workers, estilo ping-pong, carga ofertada fixa); a métrica de latência E2E (mediana, mín, máx, desvio) e *Duration (min)*; o experimento de escala de workers; o princípio de justiça do benchmark — "o fluxo de trabalho do agente é implementado uma vez e reutilizado entre protocolos; apenas a implementação do protocolo no limite de comunicação é trocada" |
| **O que é estendido** | a dimensão comparada. No original, a variável é o **protocolo de comunicação entre agentes** (A2A, ACP, ANP, Agora). Na campanha, a variável é o **substrato de orquestração e transporte** (DDS, MAF, LangGraph). Esta é uma **troca da variável em estudo** e precisa ser declarada explicitamente no relatório |
| **O que é trocado no braço** | apenas a implementação no limite de comunicação: o braço DDS publica/consome nos tópicos do contrato canônico; os braços MAF e LangGraph usam o mecanismo de comunicação da sua própria framework |
| **Modo** | **A** — plano congelado, mesmo workload, modelo, prompts, parâmetros e ferramentas (SPEC §3) |
| **Validadores preservados** | o cálculo de latência E2E e a agregação por run do artigo (§5.1) são reimplementados literalmente; as tabelas reportam a média das resumos por run sobre as R execuções |
| **Estatística** | IC 95% por bootstrap + Welch com Holm–Bonferroni, como no original; acrescentar, conforme `EXPERIMENTAL_PROTOCOL.md` §6, TOST **somente** com margens pré-registradas, que ainda não estão definidas |
| **Custo** | **US$ 12,00** por condição (premissa de 2 chamadas por workflow) |
| **Ponto de extensão natural** | o próprio *ddsperf* local entra aqui como caracterização auxiliar do braço DDS, sob a mesma carga — sem comparar com outras ferramentas (restrição da documentação oficial) |

#### 3.1.2 *Fail-Storm Recovery* — classe 3, extensão metodológica

| Aspecto | Especificação |
|---|---|
| **Preservado** | janelas de medição de 60 s pré-falha e pós-falha; *Answer Discovery Rate*, latência mediana e *Recovery Time*; a lógica de crash de uma fração rho de processos/links por duração D_f com religamento em r_t; a semântica at-least-once do DDS, já alinhada ao monitor de requeue do projeto |
| **Estendido** | o mecanismo de falha precisa ser válido nos três braços. O original derruba processos de agente; nos braços MAF e LangGraph o equivalente é derrubar o processo/worker correspondente, o que é semanticamente distinto de derrubar um processo DDS. **Esta assimetria precisa ser declarada e medida** — comparar "recuperar de processo morto" com "recuperar de DDS indisponível" não é a mesma experiência |
| **Modo** | **A** — falha injetada sobre plano congelado |
| **Validadores** | janelas, medição de tempo de recuperação e taxa de descoberta preservados literalmente |
| **Custo** | **US$ 24,00** por condição (premissa de 4 chamadas por workflow) |
| **Observação** | o achado mais próximo do que se mede é o do §4.3 do artigo: o *recovery time* reportado é praticamente idêntico entre protocolos (8,00 s para três deles), o que sugere que **a métrica de recuperação pode ser insensível à arquitetura** — risco a considerar antes de prometer discriminância |

#### 3.1.3 *GAIA Document QA* — classes 4 + 5

| Aspecto | Especificação |
|---|---|
| **Preservado (workload)** | as tarefas do GAIA e o fluxo planner → readers → aggregator → judge, com papéis e ferramentas fixas |
| **Reaproveitado como instrumentação** | *Quality Average* (1–5, juiz LLM com rubrica) e *Success Average* |
| **Ressalva estatística** | no artigo original os valores de sucesso reportados são baixos (5,25 a 9,29) e **sem IC nem número de execuções**; a diferença entre protocolos não é mostrada como significativa. Reaproveitar o workload **não** implica reaproveitar a força da evidência |
| **Custo** | **US$ 36,00** por condição (premissa de 6 chamadas, incluindo o juiz) |
| **Dependência externa** | o dataset GAIA é distribuído via Hugging Face e requer aceitação de termos; **a disponibilidade anônima não foi verificada nesta etapa** — é pré-requisito de dry-run |
| **Riscos** | juiz LLM (variância do juiz e custo pago) e dependência do ambiente de navegação. Uso recomendado: **secundário**, não como experiência principal |

#### 3.1.4 Cenários **não** selecionados

- ***Safety Tech*** — o cenário mede capacidades de **protocolo** (TLS/mTLS, proteção contra sequestro de sessão, criptografia fim a fim, resistência a tunnel sniffing, vazamento de metadados) sob a pilha recomendada de cada protocolo (DID/PKI, MLS). Nenhum dos três braços da campanha varia nessa dimensão: MAF e LangGraph não implementam ANP nem DID, e o DDS usa TLS/PKI, não DID. **Não há variável comparável**. A única exceção é o DDS-Security (não avaliado nesta dissertação), que poderia ser objeto de um experimento separado, fora de escopo. **Descartado para execução.**
- ***RouterBench* / ProtocolRouter** — avalia uma política de **seleção de protocolo**, que não corresponde ao objeto da tese (o orquestrador DDS não é um roteador de protocolos e MAF/LangGraph não têm essa camada). **Descartado para execução.**

### 3.2 AgentChaos — classe 5, reutilização apenas da instrumentação

| Aspecto | Especificação |
|---|---|
| **Preservado** | a taxonomia de 6 tipos de falha × 2 alvos × 4 estratégias (+ 8 compostas + 9 posicionais); a **verificação de disparo** (filtrar tarefas em que a falha não ocorreu, para não subestimar o impacto); o formato de trace (`raw_input`, `raw_output`, `injected_output`, uso de tokens, `http_status`, `llm_latency_ms`, `fault_applied`); a métrica delta-pass@1 |
| **Não reaproveitado** | os cinco sistemas avaliados (AutoGen, MAD, MapCoder, EvoMAC, Mini-SE) e os sete benchmarks de código (HumanEval, HumanEval+, MBPP, MBPP+, MMLU-Pro, MATH-500, SWE-bench Pro) |
| **Modo** | **A** — falha injetada sobre plano congelado; a falha é ortogonal ao plano do workflow |
| **Métrica** | delta-pass@1 pressupõe uma métrica binária de sucesso por tarefa. O protocolo de campanha precisa **mapear explicitamente** "sucesso do workflow" para o validador determinístico já existente no protótipo, sob a mesma definição nos três braços |

#### 3.2.1 Restrição crítica verificada — o SDK não alcança o braço DDS

O artefato é um **SDK Python**: `pyproject.toml` declara dependências
`httpx`, `openai`, `langchain`, `langchain-openai` e
`google-adk`, e o README descreve o mecanismo como "um mecanismo de injeção
no nível HTTP que **intercepta o cliente HTTP em runtime**". O mecanismo opera,
portanto, sobre clientes HTTP em Python.

O braço **DDS é Rust** (`crates/openrouter/src/client.rs`). Um patch de
cliente HTTP em Python **não intercepta** as chamadas do cliente Rust. As
consequências são concretas e precisam ser resolvidas antes de qualquer
planejamento de custo:

| Opção | Descrição | Consequência |
|---|---|---|
| **O1 — proxy local de injeção (recomendada)** | um proxy HTTP local, entre os três braços e o endpoint do provedor, injeta as falhas | tratamento **idêntico** aos três braços, o que é o que a igualdade experimental exige; a taxonomia e a lógica de verificação de disparo do AgentChaos são reaproveitadas; o injector precisa ser escrito localmente |
| **O2 — SDK Python só nos braços Python** | usar o AgentChaos como está em MAF e LangGraph e escrever um equivalente em Rust para o braço DDS | assimetria de tratamento entre braços — **inviável** para a comparação, salvo se a lógica for provadamente idêntica |
| **O3 — falha no nível DDS** | injetar falha no próprio DDS (processo morto, partição, atraso) | abandona a taxonomia do AgentChaos e muda o objeto; passa a ser o *Fail-Storm Recovery* do ProtocolBench |

A classificação 5 (instrumentação) permanece válida nas três opções; o que
difere é o **mecanismo de entrega**. A opção O1 é a única que mantém paridade
de tratamento e, por isso, é a recomendada.

#### 3.2.2 Custo

O AgentChaos é **explosivo** se executado literalmente: 65 configurações de
falha × N tarefas × 3 braços. A viabilidade depende de definir um subconjunto
de falhas e de tarefas **antes** da coleta. Custo estimado: **a definir** após
medição da contagem real de chamadas; sem medição, nenhuma autorização de
gasto é possível. O modo B **não** é indicado aqui: em modo B cada braço planeja
por conta própria, o que aumenta a variância justamente na condição em que se
mede degradação.

### 3.3 MultiAgentBench — classe 2, adaptação por interface

| Aspecto | Especificação |
|---|---|
| **Preservado (interface)** | o contrato de execução: entrada de tarefa, conjunto de ferramentas, prompts por papel, topologia de coordenação (graph/star/tree/chain), e o **motor de avaliação** com KPIs de marco e os scores de planejamento e comunicação (1–5) |
| **Substituído** | o motor de execução (agente/loop) — é exatamente a parte que os três braços implementam de forma diferente |
| **Modo** | **A** com planos congelados (`EXPERIMENTAL_PROTOCOL.md` §2, EXP2) |
| **Custo** | **US$ 72,00** por condição no cenário *research* (premissa de 12 chamadas por workflow) — **o mais caro da seleção** |
| **Dependências que restringem o escopo** | o cenário *database* exige Docker + PostgreSQL + Prometheus; o *minecraft* exige servidor Java 1.19.2 em `localhost:25565` e bots *mineflayer* em Node.js; o *werewolf* tem entry point próprio |
| **Custo oculto relevante** | todos os scores passam por **juiz LLM** (`--eval_model`, com default igual ao modelo dos agentes): uma chamada de juiz **por tarefa**, adicional ao workload. Isso dobra aproximadamente a superfície de chamadas e introduz variância de juiz no resultado |
| **Escolha de repositório de congelamento** | dois endereços MIT distintos (`ulab-uiuc/MARBLE` e `MultiagentBench/MARBLE`); a recomendação é o commit `eae9f15e`, que inclui a suíte de testes offline e o runner de um comando |
| **Esforço de implementação** | o **mais alto** dos três: exige reimplementar o loop de agente e a interface de ferramentas do MARBLE sobre o orquestrador Rust/DDS, preservando a semântica de marco |
| **Uso recomendado** | **complementar**, restrito ao cenário *research* e a um subconjunto de tarefas. Não é o experimento principal |

### 3.4 Open Agent Specification — classe 2, adaptação por interface

| Aspecto | Especificação |
|---|---|
| **Preservado** | a especificação declarativa do agente, as ferramentas, e as métricas **pass^k** e *query time* (média ± desvio) |
| **Substituído / estendido** | o conjunto de *runtimes*. O original executa a mesma spec em LangGraph, CrewAI, AutoGen e WayFlow. A campanha precisa de **três** runtimes: LangGraph (já suportado), **MAF** (backend novo) e **DDS** (backend novo) |
| **Modo** | **A** (equivalência funcional) — e, conforme `EXPERIMENTAL_PROTOCOL.md` §2, EXP0 é executado com **fixtures**, isto é, sem inferência paga |
| **Classificação** | **2 (adaptação por interface)**: o contrato da spec é a interface preservada; os backends de runtime são a parte adaptada |
| **Por que é a base de EXP0** | é a fatoração mais próxima de "mesma spec, mesmo modelo, runtimes distintos" já publicada, e o protocolo de campanha já declara EXP0 como equivalência funcional — os dois se apoiam |
| **Ressalva** | o *runtime* original não inclui o modo DDS nem MAF; a adição de backends é trabalho **próprio**, e o resultado não pode ser apresentado como reprodução da tabela original, mas como **replicação do desenho** com runtimes distintos |

### 3.5 Confiabilidade (12 métricas) — classe 5, reutilização apenas da instrumentação

| Aspecto | Especificação |
|---|---|
| **Preservado** | as 12 fórmulas (C_out, C_traj^d, C_traj^s, C_res; R_fault, R_env, R_prompt; P_cal, P_AUROC, P_brier; S_comp, S_harm) e o protocolo: K=5 execuções com sementes distintas, temperatura 0, J=5 paráfrases geradas com GPT-4o, injeção de falha com p_fault=0,2, perturbação de ambiente, barras ±1 erro-padrão recortadas em [0,1] |
| **Não reaproveitado** | GAIA (165 tarefas) e tau-bench (26 tarefas verificadas) — GAIA exige navegação web e execução de código; tau-bench exige simulador de usuário e banco. Ambos não estão disponíveis na campanha |
| **Modo** | **A** |
| **Função na campanha** | **critério de qualidade da medição**, não benchmark: as métricas C_out e C_res medem se a própria campanha é reprodutível (dispersão entre execuções e coeficiente de variação de recursos), o que responde à lacuna de variância apontada pelo levantamento anterior |
| **Risco** | o código oficial **não existe** (repositório arquivado e de outra finalidade); a implementação local das fórmulas precisa ser conferida contra o texto publicado e auditada por terceiro. **S_comp exige juiz LLM** — mais um custo e mais uma fonte de variância |
| **Observação de paridade** | o protocolo original usa temperatura 0 justamente para atribuir a variância a fontes não-amostragem; o protocolo vigente já determina que T_extra não seja derivado de jitter de provedor, o que é consistente |

### 3.6 REALM-Bench — classe 4, reutilização apenas do workload

| Aspecto | Especificação |
|---|---|
| **Preservado** | as 14 especificações de problema em 5 níveis de dificuldade e o **scorer determinístico** (makespan, optimalidade, performance on-time, distância total, taxa de sucesso, validação, erros, uso de tempo) |
| **Não reaproveitado** | as 15 implementações de referência (métodos e frameworks) — são substituídas pelos três braços |
| **Modo** | **A** — especificações de problema congeladas |
| **Por que é atraente** | é o único candidato com **scoring determinístico e métrica de makespan**, que casa com as métricas de latência do protocolo e não introduz variância de juiz |
| **Obstáculo** | o repositório **não declara licença** → não é possível incorporar nem redistribuir os arquivos de problema sem autorização dos autores; restam (a) solicitar licença, ou (b) reimplementar as especificações a partir da publicação, o que é trabalho novo e precisa ser declarado como tal |
| **Uso recomendado** | **complementar**, condicionado à autorização de licença; se a licença não for concedida, permanece apenas como referência de desenho de workload |

### 3.7 ddsperf — classe 1, com restrição

| Aspecto | Especificação |
|---|---|
| **Uso** | caracterização auxiliar do **braço DDS**, sob a mesma carga da campanha, para medir latência e throughput do middleware |
| **Classificação** | **1 (reprodução direta)** — a ferramenta é executada sem alteração |
| **Restrição obrigatória** | a documentação oficial declara que os resultados **não podem ser comparados** com os de outras ferramentas. Portanto: os números do ddsperf **não entram** em nenhuma tabela comparativa entre braços e **não** substituem as medições T1–T6 do próprio harness |
| **Escopo** | não cobre os outros dois braços; não há equivalente published para MAF/LangGraph, o que é exatamente a razão de não ser benchmark |
| **Custo** | **US$ 0,00** — nenhuma inferência |
| **Licença** | EPL-2.0 OR BSD-3-Clause; cópia local vendorizada (SHA `5131ff35`) — não é necessário baixar nada |

---

## 4. Cobertura por experimento

| Experimento | Benchmark(s) | Modo | Classe | Braços | Observação |
|---|---|---|---|---|---|
| **EXP0** equivalência funcional | Open Agent Specification | A (fixtures) | 2 | 3 | mais barato: **US$ 0,00** |
| **EXP1** desempenho e overhead | ProtocolBench *Streaming Queue* | A | 3 | 3 | **US$ 12,00** |
| **EXP1a** DDS × InMemoryDataSpace | literatura DDS (referência) + `ddsperf` auxiliar | A | 1 (auxiliar) | 1 | US$ 0,00; a referência é documental (RTCSA '23) |
| **EXP1b** ablação de coordenação | ProtocolBench *GAIA Document QA* + REALM-Bench | A | 4+5 / 4 | 3 | GAIA é secundário; REALM-Bench depende de licença |
| **EXP2** workflows multiagentes | MultiAgentBench *research* | A (planos congelados) | 2 | 3 | **US$ 72,00**; complementar |
| **EXP3** escalabilidade e QoS | ProtocolBench *Streaming Queue* (escala 4→8→16→32) + QOS_EVALUATION | A | 3 | 3 | alinha-se aos níveis 1·2·4·8·16·32 de `QOS_EVALUATION.md` §2 |
| **EXP4** resiliência e recuperação | ProtocolBench *Fail-Storm* + AgentChaos (via proxy) | A (falha injetada) | 3 + 5 | 3 | atenção à assimetria do mecanismo de falha (§3.1.2) |
| **EXP-C** contenção de tarefas | extensão do *Streaming Queue* | A | 3 | 3 | extensão própria do cenário |

**Cobertura por eixo da dissertação.** Todos os eixos do §4 do SPEC têm ao
menos um benchmark associado: orquestração (EXP2), transporte (EXP1),
QoS/escala (EXP3), resiliência (EXP4) e confiabilidade (transversal, §3.5).
Nenhum benchmark cobre o eixo de **QoS** por si só — o ProtocolBench mede a
camada de comunicação de agentes, não as políticas de QoS do DDS; o QoS é
medido pelo próprio protocolo de `QOS_EVALUATION.md`, apoiado
documentalmente pelas duas obras DDS.

---

## 5. Itens não mapeáveis (e por quê)

### 5.1 Cenários de benchmark sem equivalente comparável

| Item | Motivo |
|---|---|
| ProtocolBench *Safety Tech* | mede capacidades de protocolo (DID, E2E, anti-sniffing) que nenhum dos três braços varia |
| ProtocolBench *RouterBench* / ProtocolRouter | avalia uma camada de seleção de protocolo inexistente em MAF, LangGraph e no orquestrador DDS |

### 5.2 Cenários de benchmark inviáveis no escopo

| Item | Motivo |
|---|---|
| MultiAgentBench *minecraft* | exige servidor Java 1.19.2 e bots *mineflayer* em Node.js |
| MultiAgentBench *database* | exige Docker + PostgreSQL + Prometheus |
| MultiAgentBench *werewolf* | entry point próprio, sem integração com o runner único |

### 5.3 Terminologia

Dois termos de origem foram **corrigidos** nesta matriz e devem ser mantidos
assim no texto da dissertação: "DDS × InMemoryDataSpace" (EXP1a) é uma
**ablação interna da arquitetura proposta** e não um benchmark publicado — e,
pela regra de `BENCHMARK_ADAPTERS.md` §1, **não pode ser apresentado como
pertencente a um benchmark externo**. E o ProtocolBench **não** é um benchmark
de frameworks de orquestração: seu objeto é a camada de comunicação entre
agentes.

---

## 6. Regras de implementação que decorrem da matriz

1. **Preservação de validadores.** Para cada par (benchmark, cenário), o
   validador original é reimplementado **literalmente** a partir da definição
   publicada e versionado junto do adaptador. Nenhum validador é substituído
   por um judge sem justificativa escrita.
2. **Paridade de tratamento.** Qualquer falha injetada, perturbação ou mudança
   de configuração é aplicada **de forma idêntica** aos três braços. O caso
   AgentChaos (SDK Python × braço Rust) é o exemplo do que não pode ser
   aceito: ver §3.2.1.
3. **Dry-run offline obrigatório.** Cada adaptador tem dry-run sem inferência
   antes de qualquer uso em campanha, conforme `BENCHMARK_ADAPTERS.md` §3.
4. **Congelamento.** Commit do código, revisão do dataset, versão das
   dependências, versão do SDK de protocolo e hash do workload entram no
   manifesto de proveniência (REQ-BENCH-001).
5. **Licença.** Nenhum código de licença incompatível (NC, ND) é incorporado;
   REALM-Bench (sem licença) não é copiado sem autorização.
6. **Nenhum custo oculto.** Nenhum script de terceiro é executado
   automaticamente quando puder realizar chamada paga. Todo runner de
   candidato que exija chave de provedor precisa de um dry-run que **falha de
   forma explícita** sem a chave, e a lista de chamadas pagas ocultas da §3.3
   (juiz LLM) e da §3.2.1 (injeção via cliente HTTP) precisa estar no
   orçamento do dry-run.
7. **Declaração de desvio.** Toda transformação listada nas colunas "o que é
   estendido" e "o que é trocado" aparece no relatório de resultado como
   desvio declarado, com o motivo.

---

## 7. Ressalvas e itens não verificados

1. **Nenhum adaptador foi implementado nem testado.** A matriz é um plano
   derivado de fonte primária; a viabilidade real de cada classe (em especial
   a classe 2 de MultiAgentBench, que exige reimplementar o loop de agente
   sobre o orquestrador DDS) só se confirma em implementação.
2. **O mecanismo de falha do AgentChaos não foi testado contra o cliente Rust
   do braço DDS** — a incompatibilidade foi deduzida do empacotamento do SDK
   (dependências Python) e do código do cliente Rust, não por execução. Deve
   ser confirmado experimentalmente antes de descartar a opção O2.
3. **O número de execuções (R) do ProtocolBench continua desconhecido**
   (Apêndice F.1.1 não lido), e as tabelas de GAIA e Fail-Storm do artigo não
   reportam IC. A força da evidência original desses dois cenários não pôde
   ser avaliada.
4. **O *recovery time* do Fail-Storm é quase idêntico entre protocolos no
   artigo** (8,00 s para três dos quatro), o que indica baixa poder de
   discriminação da métrica. Convém tratar o EXP4 como exploratório até que
   a variância da campanha seja medida.
5. **A disponibilidade do dataset GAIA (aceitação de termos, autenticação) não
   foi verificada** — é pré-requisito de dry-run do EXP1b.
6. **As premissas de chamadas por workflow** que geram os custos citados são
   estimativas, não medidas. Nenhum valor de custo deve ser usado para
   autorizar gasto antes da medição em dry-run.
7. **A divergência sobre o modo A** (se infra-only ou com inferência) está
   registrada em `BENCHMARK_SELECTION.md` §4.4 e afeta todos os custos
   desta matriz. Ela **não** foi resolvida aqui.
8. **O mapeamento das três armas de`MAF` e`LangGraph` para os workloads do MultiAgentBench foi avaliado por leitura de README e código, não por execução** — a API exata do motor do MARBLE para plugar um runtime externo não foi inspecionada linha a linha.
9. **As obras DDS não foram lidas em texto integral**; o uso documental delas
   apoia-se em resumo e metadados verificados.
10. **Nenhuma chamada de inferência paga foi feita**, nenhum binário de
    terceiros foi baixado ou executado, e nenhum arquivo do repositório foi
    alterado além dos três documentos autorizados.
