# Rascunho de seção da dissertação — arquitetura cloud-only (M10)

**O `.tex` NÃO foi alterado.** Este é um rascunho pronto para o autor aplicar
(`docs/thesis/dissertacao_v4_adequada (5).tex` / capítulos em `docs/chapters/`).
Nenhum resultado de campanha é afirmado aqui.

Atualizado em 2026-12-09 com duas subseções novas (paridade entre braços e
salvaguardas de engenharia), ambas verificadas por evidência local/offline —
nenhuma delas afirma medição de campanha. Estado dos gates na data:
20 PASS / 1 FAIL / 3 BLOCKED (`CLOUD_MIGRATION_GATES.json`); o FAIL é higiene
do workspace fora do caminho ativo.

## Mapa de inserção sugerido

| Capítulo | Onde | O que entra |
|---|---|---|
| 4 — Arquitetura proposta | seção de inferência/agente | o agente Rust chama o provedor por HTTPS e publica `TaskOutput`; o salto `LLM.InferenceRequest/Result/Error` e `ServerStatus` deixa de ser exercitado no caminho ativo |
| 5 — Implementação | gateway e planner | gateway cloud com catálogo versionado, budget com reserva atômica, erros tipados, SSE com `usage`/`generation id`; tier por nó resolvido pelo catálogo; `plan_only` sem Tasks; recuperação pelo plano persistido |
| 6 — Experimentos | metodologia | modos A/B/C; mapa EXP0–EXP4; emenda versionada; dry-run de orçamento |
| 7 — Conclusões | limitações | dependência externa, custo, jitter, variabilidade do provedor; distinção entre contribuição de coordenação e capacidade de modelo |

## Texto proposto (LaTeX, para colar)

```latex
\subsection{Inferência cloud e fronteira de medição}
\label{sec:cloud-only}

A partir desta versão do protótipo, o caminho ativo de inferência é
cloud-only: o agente Rust e o planejador consultam um provedor externo por
HTTPS, com catálogo de modelos versionado, orçamento com reserva atômica e
erros tipados. A inferência local (llama.cpp/GGUF) permanece no repositório
como artefato histórico, desativada na configuração ativa.

Três consequências merecem destaque. Primeira: os tópicos
\texttt{LLM.InferenceRequest}, \texttt{LLM.InferenceResult},
\texttt{LLM.InferenceError} e \texttt{ServerStatus} deixam de ser exercitados
no caminho ativo, de modo que a comparação entre o orquestrador DDS e os
baselines mede coordenação de \emph{workflow}, e não o transporte do pedido
de inferência. Segunda: o modelo de cada nó é resolvido por um catálogo
confiável a partir de um nível de dificuldade proposto pelo planejador; o
texto do modelo nunca escolhe modelo, e não há \emph{fallback} entre níveis.
Terceira: o custo passa a ser medido por chamada, com a distinção explícita
entre custo reportado, estimado e desconhecido.

\subsection{Ameaças à validade introduzidas pela inferência externa}

A dependência de um provedor externo introduz variabilidade não controlada
pela implementação: disponibilidade, troca de provedor \emph{upstream},
\emph{jitter} de rede e variação de preço. A mitigação adotada é
metodológica: (i) separação em três modos --- \emph{infrastructure-only},
com resposta fixa e sem inferência, para medir sobrecarga de coordenação;
\emph{cloud-fixed}, com um único modelo remoto congelado por condição; e
\emph{cloud-tiered}, com o plano congelado antes da janela cronometrada ---;
(ii) congelamento de modelos, catálogo, \emph{prompts} e configuração, com
hashes registrados; (iii) repetições independentes e ordem intercalada;
(iv) teto de gasto imposto por reserva, com \emph{dry-run} anterior à coleta.

As margens de equivalência pré-registradas para o modo
\emph{infrastructure-only} permanecem as da Tabela~\ref{tab:mei}; para os
modos com inferência real, qualquer afirmação de equivalência exige margens
pré-registradas específicas, ainda não definidas. Nenhuma conclusão de
desempenho é apresentada antes da campanha confirmatória.

\subsection{Contribuição de coordenação versus capacidade de modelo}

Os resultados desta arquitetura isolam duas dimensões que são facilmente
confundidas: a
contribuição do middleware (estado, \emph{claiming}, recuperação,
orçamento) e a capacidade do modelo de linguagem. A primeira é medida no
modo \emph{infrastructure-only}; a segunda, nos modos com inferência real.
Atribuir ao middleware vantagens originadas de plano ou modelo diferentes
seria inválido, razão pela qual o plano e o mapeamento
\texttt{node\_id \rightarrow model\_id} são congelados e compartilhados pelos
três braços experimentais.
```

\subsection{Paridade entre braços e o que ela significa}
\label{sec:paridade-bracos}

Os três braços experimentais (orquestrador DDS, Microsoft Agent Framework e
LangGraph) executam o mesmo DAG congelado, com o mesmo mapeamento
\texttt{node\_id \rightarrow model\_id} por condição e os mesmos arquivos de
\emph{prompt}. A montagem da mensagem, porém, não é idêntica: no braço DDS o
motor concatena o \emph{template} do nó com seções de artefato resolvido
(\texttt{=== input <produtor>.<saída> (sha256 \ldots) ===}), enquanto os
baselines montam mensagens separadas (papel \emph{system} mais uma mensagem
por saída anterior rotulada). A equivalência byte a byte vale entre os dois
baselines; entre o braço DDS e eles, o que se compara é o comportamento de
coordenação sobre o mesmo DAG e os mesmos modelos, e não a identidade textual
do pedido. A diferença é estrutural, está registrada em evidência própria e
não é tratada como defeito.

\subsection{Salvaguardas de engenharia do caminho ativo}

O caminho ativo é verificado por um conjunto de portas que não depende de
inferência real: (i) equivalência funcional dos três braços contra um provedor
determinístico em \emph{loopback}, sem rede e sem gasto; (ii) montagem de
artefato a partir de todos os \emph{chunks} de \texttt{TaskOutput}, com
verificação de contiguidade de \texttt{seq\_num} e falha tipada quando o
fluxo está incompleto, em vez de truncar silenciosamente; (iii) telemetria por
chamada com \emph{generation id}, modelo resolvido, \emph{tokens}, custo
(reportado ou desconhecido), TTFT, RTT e ITL; (iv) testes do \emph{workspace}
inteiro por \emph{crate}, nas configurações padrão, DDS e de pesquisa.

Uma limitação conhecida desse caminho é a profundidade de histórico do tópico
\texttt{TaskOutput} (\texttt{KeepLast(64)} com \texttt{TransientLocal}):
fluxos com mais de 64 \emph{chunks} podem falhar de forma tipada caso o
leitor atrase, e nunca são truncados em silêncio.

## Notas para o autor

1. Substituir a referência `\ref{tab:mei}` pela label real da tabela de MEIs
   (Tab. 7) e ajustar a numeração das seções.
2. Declarar explicitamente que a emenda experimental foi submetida e que os
   resultados anteriores não foram sobrescritos.
3. Conferir a compilação (`pdflatex`/`bibtex`) após inserir o texto.
4. As duas subseções novas (paridade entre braços; salvaguardas de engenharia)
   descrevem propriedades verificadas offline. Se a campanha confirmatória
   alterar o protocolo, revisar principalmente a subseção de paridade: ela
   afirma que a comparação é de coordenação sobre o mesmo DAG e os mesmos
   modelos, não de identidade textual do pedido.