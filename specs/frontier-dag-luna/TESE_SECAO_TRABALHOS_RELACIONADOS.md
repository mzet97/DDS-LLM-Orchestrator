# Rascunho de seção da dissertação — trabalhos relacionados e implicações metodológicas

**O `.tex` NÃO foi alterado.** Este é um rascunho pronto para o autor aplicar
(`docs/thesis/dissertacao_v4_adequada (5).tex` / `docs/chapters/`). Nenhum
resultado de campanha é afirmado aqui: o texto é de levantamento de literatura
e de implicação metodológica, não de medição.

Levantamento completo, com tabelas de verificação de acesso aberto, nível de
leitura por obra e ressalvas de verificação:
`src/rust/specs/frontier-dag-luna/RELATED_WORK_ORCHESTRATION_BENCHMARKS.md`.
Entradas BibTeX: `src/rust/specs/frontier-dag-luna/RELATED_WORK_ORCHESTRATION_BENCHMARKS.bib`
(26 entradas, apenas obras efetivamente lidas).

## Mapa de inserção sugerido

| Capítulo | Onde | O que entra |
|---|---|---|
| 3 — Estado da arte | `3.6 *Trabalhos Relacionados*, antes de `3.6.1 (substitui a tabela comparativa genérica) | subseção "Avaliação de orquestradores e frameworks de agentes LLM" com a taxonomia fixado/variado e as métricas |
| 3 — Estado da arte | `3.6.2 *Gap Identificado* | subseção "Lacunas metodológicas" (tríade de validade, variância, atribuição de harness) |
| 6 — Experimentos | `6.2.3 *Protocolo Experimental* / `6.5 *Análise Estatística* | subseção "Implicações para o protocolo da campanha" (piso de repetições, pareamento, paridade de recurso, custo por run) |

## Chaves de citação

As chaves abaixo correspondem exatamente às entradas do arquivo `.bib`
accompany. Não há entradas novas para obras lidas apenas em resumo; se o autor
optar por citá-las, os dados completos estão na Tabela 1 do levantamento.

`orogat2026mafb`, `ren2026orchbench`, `ma2026maestro`,
`jiang2026workflowarena`, `mustahsan2025stochasticity`,
`bjarnason2026randomness`, `milletari2026hierarchical`,
`sediqin2026trustlayer`, `potamitis2025reasonbench`,
`bellibatlu2026sameinput`, `xiong2026clawarena`, `kulkarni2026financial`,
`sun2026perspectivegap`, `geng2025realmb`, `gao2026swarmbench`,
`amini2025agentspec`, `ruan2025swarmintelligence`,
`mohammadabadi2026pace`, `zhang2026harness`, `zhu2026uniace`,
`zhu2026singletarget`, `bertalanic2026consensus`,
`nageshwaran2026survey`, `mohammadi2025survey`, `yehudai2025survey`,
`zeeshan2025cep`.

---

## Texto proposto (LaTeX, para colar)

```latex
\subsection{Avaliação de orquestradores e frameworks de agentes de LLM}
\label{sec:trabalhos-relacionados-avaliacao-orquestradores}

A avaliação de agentes baseados em LLM consolidou-se em torno de uma
heurística metodológica única: fixar tudo, exceto o objeto de interesse.
O que varia explicita-se, portanto, como um fator controlado, e o que
permanece constante --- modelo, prompts, corpus, métricas e, mais
recentemente, o próprio \emph{harness} --- constitui a condição de
comparação. A seguir sintetizamos o que a literatura fixa, o que faz variar,
quais métricas adota e com que tratamento estatístico, antes de discutir as
lacunas que este trabalho procura suprir.

\paragraph{O que é fixado e o que varia.}
O eixo de variação mais comum é a camada de orquestração. MAFBench
\cite{orogat2026mafb} varia um único eixo arquitetural por estudo, sobre
nove frameworks, mantendo modelos, prompts, dados e semântica de execução
constantes; OrchBench \cite{ren2026orchbench} isola o objeto um degrau
adiante, substituindo a execução do trabalhador por um simulador
determinístico, de modo que a qualidade do plano de orquestração seja medida
sem o ruído de raciocínio, ferramenta e ambiente do trabalhador --- ao custo
de introduzir um juiz por modelo na avaliação da qualidade do plano.
ClawArena-Team \cite{xiong2026clawarena} executa o movimento espelhado:
fixa o pool de subagentes e varia apenas o modelo que o administra, adotando
verificação por execução, sem juiz por modelo, para evitar deriva do
avaliador.

Fixar o modelo, contudo, não é suficiente. Zhang e colaboradores
\cite{zhang2026harness} argumentam que a camada de execução --- a construção
de contexto, a mediação de ferramentas, a validação de saídas e a decisão de
repetir, escalar ou parar --- é, para tarefas de horizonte longo, um
determinante mais forte do desempenho do que o próprio modelo: mantidos o
modelo e demais condições, a troca de \emph{harness} move o \texttt{pass@1}
do Terminal-Bench 2 de \num{69,7}\% para \num{77,0}\%, e o monitoramento
independente de \emph{benchmarks} reporta até \num{15} pontos percentuais de
variação atribuível apenas ao \emph{scaffold}. A consequência é que um número
de \emph{benchmark} é produzido conjuntamente por modelo e \emph{harness},
de modo que a interpretação de diferenças exige que o \emph{harness} seja
declarado ou congelado. UniACE \cite{zhu2026uniace} fornece evidência
empírica do problema de atribuição: a migração de sete \emph{benchmarks}
nativos para um \emph{harness} comum produz mudanças de escore bidirecionais
e, em alguns casos, inversões de ranking entre modelos.

Há ainda um eixo recorrente de igualação de recursos, próprio das avaliações
de sistema. PACE \cite{mohammadabadi2026pace} formaliza um vetor de recurso
com seis dimensões --- \emph{thinking tokens}, tokens totais, custo,
latência, número de amostras e \emph{scaffolding} de ferramentas --- e uma
escada de \emph{baselines} em quatro categorias, sustentando que a comparação
honesta é aquela contra um \emph{baseline} de amostras pareadas ou de
orçamento pareado. Em uma síntese de 516 configurações oriundas de nove
estudos, sistemas multi-agente não apresentam vantagem consistente assim que o
\emph{baseline} de agente único recebe amostras repetidas ou um teto de
orçamento compartilhado, com diferença média de \num{-0,042} em acurácia e
estimador exploratório, por modelo multilevel, também negativo. Esse é o
resultado de maior consequência para o delineamento de campanhas de
orquestração: uma suposta vantagem de coordenação que desaparece sob
paridade de recurso é, na melhor das hipóteses, uma afirmação sobre a
distribuição de orçamento.

\paragraph{Métricas.}
As métricas recorrentes distribuem-se em três famílias. A primeira é a de
\emph{eficiência de execução}: latência por percentis (p50 e p95 são
comuns), vazão, tamanho de saída e custo monetário por execução. A segunda é
a de \emph{qualidade do resultado}, com métricas específicas da tarefa ---
F1 por campo, precisão estrita por documento, \emph{pass@k} e
$\mathrm{pass}^{k}$ ---, e métricas de processo próprio da orquestração,
como \emph{parallelism gain} e \emph{parallelism rate}
\cite{gao2026swarmbench}, tempo de consulta \cite{amini2025agentspec} e o
\emph{Subagent-Management Score}, que multiplica a correção por um fator de
privilégio mínimo e um fator de roteamento por modalidade
\cite{xiong2026clawarena}. A terceira família é a de \emph{reprodutibilidade}:
MAESTRO \cite{ma2026maestro} mede a similaridade do grafo de chamadas
(Jaccard e LCS) como proxy da consistência entre execuções, e o
\emph{WorkflowArena} \cite{jiang2026workflowarena} registra, além do
entregável, o próprio \emph{workflow} que o produziu. A técnica recorrente
é decompor a latência total em tempo de chamada de modelo e \emph{residual}
--- o tempo do \emph{framework} fora da chamada ---, reportando o
\emph{residual} como fração da latência \cite{orogat2026mafb}; nesse
estudo, uma implementação mínima do mesmo paradigma mede a mediação por
ambiente em milissegundos, o que isola o \emph{overhead} de ordem de
grandeza de \emph{frameworks} de produção como custo de implementação, e não
de paradigma.

\paragraph{Isolar o custo de orquestração do custo do modelo.}
A separação entre o custo próprio da coordenação e o custo da inferência é
tratada na literatura por quatro mecanismos distintos, combináveis entre si.
O primeiro é a \emph{decomposição temporal na fronteira da API}: o tempo total
da chamada é dividido entre o tempo da chamada de modelo e um
\emph{residual} que corresponde ao \emph{framework} fora da chamada, e é
esse \emph{residual} que quantifica o overhead de orquestração
\cite{orogat2026mafb}. O segundo é a \emph{substituição do trabalhador por
simulador determinístico}, que permite medir a qualidade do plano de
orquestração sem o ruído de raciocínio, ferramenta e ambiente
\cite{ren2026orchbench}. O terceiro são os \emph{desenhos pareados por
recurso}, em que a comparação é feita contra um \emph{baseline} que recebe o
mesmo número de amostras ou o mesmo teto de orçamento
\cite{mohammadabadi2026pace}; nesse sentido, o benchmark de padrões de
orquestração para documentos financeiros \cite{kulkarni2026financial} mede
custo por documento amortizado sobre todas as chamadas de agente e traça a
fronteira custo-precisão entre quatro arquiteturas, com intervalos de
confiança obtidos por \emph{bootstrap}. O quarto são os \emph{controles de
compensação}: para isolar a influência semântica dos pares, o estudo sobre
debate homogêneo inclui auto-correção isolada e injeção estocástica de ruído
como controles, este último para neutralizar o efeito de diluição por
comprimento de contexto, que de outro modo confundiria a comparação
\cite{bertalanic2026consensus}. A decomposição por \emph{residual} é a que
mais diretamente corresponde ao modo \emph{infrastructure-only} adotado nesta
tese.

\paragraph{Tratamento estatístico.}
O panorama revela um descompasso sistemático entre o custo de uma medição e a
precisão necessária para interpretá-la. Bjarnason e colaboradores
\cite{bjarnason2026randomness} coletaram \num{60000} trajetórias no
SWE-Bench-Verified e observaram que estimativas de \texttt{pass@1} obtidas
de execução única variam de \num{2,2} a \num{6,0} pontos percentuais
conforme a execução observada, com desvio-padrão superior a \num{1,5} ponto
percentual mesmo a temperatura zero --- e a variância não diminui, ou aumenta,
ao zerar a temperatura. A consequência é direta: diferenças de \num{2} a
\num{3} pontos percentuais relatadas na literatura podem situar-se dentro do
ruído da própria avaliação.

Mustahsan e colaboradores \cite{mustahsan2025stochasticity} propõem medir a
confiabilidade com o coeficiente de correlação intraclasse, decompondo a
variância observada em componente entre consultas e componente dentro da
consulta, e relatam valores de \num{0,4955} a \num{0,7118} em tarefas de
raciocínio e recuperação e de \num{0,304} a \num{0,774} em tarefas
agênticas, com convergência do estimador entre \num{8} e \num{16} repetições
para tarefas estruturadas e a partir de \num{32} para raciocínio complexo.
Potamitis e colaboradores \cite{potamitis2025reasonbench}, com
\num{30} execuções independentes por configuração e análise de poder em dois
estágios, mostram o limite prático de uma única medição: a estratégia de
melhor desempenho vence apenas \num{77}\% dos confrontos diretos contra a
mais próxima, de modo que um escore observado pode reordenar sistemas
silenciosamente; o mesmo trabalho decompõe três quartos da variância de
escore em estrutura de \emph{benchmark}, sistema e item. O mesmo alerta
aparece no domínio clínico: Bellibatlu e colaboradores
\cite{bellibatlu2026sameinput} mostram que um agente clínico pode produzir
a mesma avaliação e, simultaneamente, uma ordem materialmente diferente a
cada execução, e caracterizam a divergência em nível de ação com
\num{1000} execuções sobre \num{50} tarefas.

A assimetria estrutural fica explícita no tratamento estatístico mais
recente de nível de sistema: Milletar{`i} e Kundu
\cite{milletari2026hierarchical} organizam a avaliação em hierarquia de
cenários, instâncias e amostras, derivando as variâncias de amostragem exatas
de amostra finita para os estimadores não enviesados de $\mathrm{pass}^{k}$ e
$\mathrm{pass@k}$ e propagando a incerteza entre níveis pela lei da variância
total. Em contraste, o tratamento oferecido pela literatura de orquestração
é notavelmente mais frouxo: WorkflowArena \cite{jiang2026workflowarena}
declara explicitamente que avalia cada configuração uma única vez por tarefa e
reporta diferenças entre configurações próximas sem estimativas de variância;
o benchmark de planejamento e escala \cite{geng2025realmb} declara testes de
significância, mas seus experimentos de apêndice operam sobre amostras de
tamanho \num{1/10} e \num{2/10}. O mesmo descompasso é registrado nas
surveys \cite{mohammadi2025survey,yehudai2025survey}, que apontam a ausência
de avaliação de custo-eficiência e de robustez como lacuna do campo.

O critério estatístico mais aplicável a uma campanha de orquestração é,
portanto, o pareado. A literatura de confiabilidade de medição fornece os
procedimentos: teste de McNemar pareado exato sobre desfechos por tarefa,
\emph{cluster bootstrap} quando as tarefas se agrupam em famílias, correção
de Holm para múltiplas hipóteses \cite{bellibatlu2026sameinput}, e
\emph{bootstrap} pareado sobre itens para intervalos de diferença
\cite{mohammadabadi2026pace}. O relatório sistemático de Nageshwaran e
colaboradores \cite{nageshwaran2026survey}, com revisão de mapeamento sob
PRISMA-ScR sobre \num{259} estudos primários, propaga um piso protocolar
que pode ser adotado diretamente: ao menos \num{5} sementes independentes
para qualquer taxa reportada e ao menos \num{10} para uma afirmação de
manchete de superioridade; intervalo de confiança de \num{95}\% em toda
taxa, por \emph{Wilson} ou \emph{bootstrap}, adequados a taxas pequenas e
próximas do teto que são a norma em \emph{benchmarks} de agentes; e teste
pareado de significância antes de qualquer afirmação de ranking. Esse piso
é compatível com o uso de teste de equivalência por \texttt{TOST} com margens
pré-registradas, e é estritamente mais forte do que inferir equivalência a
partir de um valor-p não significativo.

\paragraph{Juiz e variância do avaliador.}
A escolha do juiz é uma decisão metodológica, e a literatura é divergente de
forma instrutiva. OrchBench \cite{ren2026orchbench} e o \emph{SwarmBench}
de orquestração \cite{gao2026swarmbench} recorrem a juiz por modelo, o
segundo para a qualidade do processo de orquestração; o \emph{SwarmBench} de
inteligência de \emph{swarm} \cite{ruan2025swarmintelligence}, o
\emph{PerspectiveGap} \cite{sun2026perspectivegap}, o \emph{REALM-Bench}
\cite{geng2025realmb} e o \emph{ClawArena-Team} \cite{xiong2026clawarena}
adotam avaliação determinística --- o \emph{PerspectiveGap} valida seu
detector de regras contra uma auditoria manual de \num{716} linhas com
\num{99,44}\% de acordo, e o \emph{ClawArena-Team} dispensa o juiz por
modelo por decisão explícita, para não introduzir deriva do avaliador nem
rejeitar soluções alternativas legítimas. Onde o juiz por modelo é
inevitável, a literatura passa a exigir auditoria: o \emph{trust layer}
\cite{sediqin2026trustlayer} combina dimensões determinísticas com juiz por
maioria de três votos, isola a variância do juiz para que ela não contamine
o escore, e reporta concordância com anotadores humanos de \num{48} em
\num{50} mensagens terminais. O relatório de WorkflowArena registra a
limitação correspondente: a concordância entre juiz e avaliadores humanos
não foi medida.

\subsection{Lacunas metodológicas e o posicionamento deste trabalho}
\label{sec:lacunas-metodologicas}

A lacuna mais estrutural é a tríade de validade levantada por Nageshwaran e
colaboradores \cite{nageshwaran2026survey}: contaminação de dados,
não-determinismo de execução e custo de execução formam um problema
acoplado, e entre \num{17} \emph{benchmarks} prominentes verificados nenhum
relata evidência de controle conjunto das três ameaças, ao passo que
\num{0/17} relatam um registro completo e padronizado de custo de execução.
O acoplamento trabalha contra o agente: repetir para reduzir a variância
multiplica o número de execuções, o que eleva o custo, e o custo é
precisamente o que impede repetir. Um protocolo estatisticamente adequado é,
por isso, economicamente dispendioso, e essa tensão precisa ser declarada
em vez de ocultada.

A segunda lacuna é de atribuição. Sem divulgação do \emph{harness},
rankings de \emph{leaderboard} medem uma mistura de modelo e \emph{harness},
e as conclusões são sistematicamente atribuídas ao componente errado
\cite{zhang2026harness}. Zhu e colaboradores \cite{zhu2026singletarget}
complementam o diagnóstico ao enumerar as fontes de variância que excedem o
LLM --- configuração de inferência, variabilidade do motor de inferência,
\emph{scaffolding} de \emph{prompt}, estratégias de planejamento, formatação
e gestão de memória, \emph{schema} de ferramenta, tipos de parâmetro,
robustez do \emph{parser} e ambiente externo --- e propõem governança por
versionamento de especificação. A consequência prática é que um protocolo de
avaliação maduro deve declarar o que é comum, o que varia e como a
reprodutibilidade é assegurada quando o provedor externo é mutável.

Uma terceira lacuna é de escopo: os \emph{benchmarks} de orquestração
existentes medem, em geral, a qualidade da decisão de orquestração --- o
plano, o prompt de delegação, o grafo de chamadas --- e não o custo
transacional da coordenação em rede. A medição do \emph{overhead} de
comunicação como grandeza autônoma aparece de forma explícita apenas em
trabalhos de natureza próxima à desta tese: o pipeline de processamento de
eventos complexos com LLM \cite{zeeshan2025cep} separa o \emph{overhead} de
conversa entre agentes da latência total e observa que acima de cerca de
quatro agentes a comunicação torna-se redundante e a latência cresce sem
ganho funcional; AgentFlow \cite{ruan2025swarmintelligence} descreve
coordenação \emph{pub/sub} descentralizada com eleições \emph{many-to-many},
da mesma família de mecanismo de transporte aqui estudado, embora sem o
tratamento estatístico que a área de \emph{benchmarks} exige. Não há, no
corpus levantado, avaliação que una a coordenação de workflows em rede
distribuída à separação explícita entre o custo de coordenação e o custo de
inferência do modelo.

\subsection{Implicações para o protocolo da campanha}
\label{sec:implicacoes-metodologicas}

O delineamento adotado nesta tese responde a essas lacunas em cinco pontos
concretos.

\emph{(i) Fixar e declarar o \emph{harness}, não apenas o modelo.} O
protocolo congela modelos, catálogo, \emph{prompts} e configuração, com
\emph{hashes} registrados, e congela o plano de execução por hash comum aos
três braços --- o que corresponde ao regime de \emph{locked harness}. A
contribuição específica é a separação explícita entre três modos de
medição: \emph{infrastructure-only}, sem inferência, para a caracterização
do \emph{overhead} e da coordenação; \emph{cloud-fixed}, com modelo remoto
único congelado por condição; e \emph{cloud-tiered}, com o plano congelado
antes da janela cronometrada. O modo \emph{infrastructure-only} corresponde
ao controle do tipo MAFBench \cite{orogat2026mafb}, e é ele que permite
separar o custo de coordenação do custo de inferência sem contaminação pelo
\emph{jitter} do provedor.

\emph{(ii) Adotar um piso de repetições e de pareamento.} A campanha opera
com número de execuções por condição fixado antes da coleta, com ordem
intercalada entre os braços para amortecer variação temporal e com
\emph{warmup} registrado e descartado. O piso de \num{5} sementes para
taxas e \num{10} para afirmações de superioridade
\cite{nageshwaran2026survey}, e de \num{8} a \num{32} repetições para
decisões de desempenho próximas \cite{mustahsan2025stochasticity}, sustentam
a escolha. Como a mesma carga e a mesma configuração são usadas nos três
braços, o teste de significância é pareado por tarefa, com McNemar ou
\emph{paired bootstrap}, e a variância é reportada por braço e por condição,
em vez de ser absorvida por um escore único.

\emph{(iii) Reportar custo e paridade de recurso como resultado.} Registrar
custo por execução em campo próprio, distinguindo custo reportado, estimado
e desconhecido, responde ao \num{0/17} do relatório sistemático
\cite{nageshwaran2026survey}. Mais do que isso, o relatório deve declarar,
para cada comparação, qual categoria de \emph{baseline} está em jogo ---
agente único, amostras pareadas ou orçamento pareado ---, porque é contra o
\emph{baseline} pareado que a literatura recente formula as objecões mais
fortes à alegação de vantagem de coordenação \cite{mohammadabadi2026pace}.

\emph{(iv) Preferir o avaliador determinístico.} As verificações de
equivalência lógica e as checagens por execução permanecem determinísticas,
sem juiz por modelo, o que preserva a reprodutibilidade e evita a deriva do
avaliador relatada em \cite{xiong2026clawarena} e \cite{zhu2026uniace}.
Quando a qualidade semântica exigir avaliador por modelo, sua variância será
medida e auditada contra avaliação humana, e seu escore não será combinado com
o escore determinístico sem decomposição \cite{sediqin2026trustlayer}.

\emph{(v) Declarar as ameaças de validade e os limites de escopo.} A
exposição à contaminação do \emph{corpus} e a mutabilidade do ambiente
externo, quando houver, são registradas com data e \emph{hash} dos
artefatos; o custo de execução é registrado integralmente. A tese declara
explicitamente o que mede: coordenação e transporte, e não capacidade de
modelo --- distinção que a literatura recente exige, uma vez que a
capacidade de um benchmark é produto conjunto de modelo e \emph{harness}
\cite{zhang2026harness,zhu2026uniace}. O congelamento do modelo local e do
provedor remoto por condição, com \emph{hashes} registrados, é a maneira pela
qual esta campanha pretende tornar a atribuição verificável por terceiros.
```

---

## Notas de verificação para o autor

- **Citações ausentes por opção.** Arena (ACM CAIS 2026, demo, pp. 1275--1279,
  doi:10.1145/3786335.3813233) e a versão de conferência do Agent Spec
  (doi:10.1145/3786335.3813130) são as duas obras mais próximas no método de
  fixar o modelo e variar o \emph{framework}, mas só puderam ser lidas em
  resumo; por isso não há entrada `.bib` para elas. Se o autor as citar, os
  dados completos estão na Tabela 1 do levantamento. O DOI indicado no pedido
  original para Arena (10.1145/3786335.3813133) resolve para outro artigo do
  mesmo simpósio.
- **Nomes próprios preservados.** "MAFBench", "OrchBench", "REALM-Bench",
  "ReasonBENCH", "UniACE", "PACE" e "Agent Spec" são grafias de origem;
  "SwarmBench" é ambíguo e foi desambiguado no texto por meio de
  \cite{gao2026swarmbench} (orquestração) e \cite{ruan2025swarmintelligence}
  (inteligência de \emph{swarm}).
- **Marcadores LaTeX a conferir no ambiente do autor.** O rascunho usa
  \texttt{\%} para percentuais e \texttt{\$} para fórmulas inline; os
  \emph{labels} propostos seguem a convenção \texttt{sec:...} já usada no
  capítulo 3. Aspas em \emph{benchmarks} devem ser convertidas para
  \enquote{} ou para a convenção de aspas duplas adotada pelo autor.
- **Placeholders.** O texto acima não contém número de campanha. Onde o
  protocolo já fixa valor (margens de equivalência, \texttt{n} por condição,
  procedimento de freeze), o valor vem do protocolo vigente
  (\texttt{BENCHMARK\_CLOUD\_PROTOCOL.md}) e não foi reproduzido aqui para
  evitar divergência entre o rascunho e o protocolo.
