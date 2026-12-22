# PROBLEMAS REAIS — o que está de fato quebrado ou em aberto

**Data:** 2026-12-09 · **Branch:** `candidate/cloud-only-2026-12` @ `5a3a5aa`
**Objetivo deste documento:** explicar, em linguagem direta, quais são os
problemas **reais** do sistema e da campanha — não a lista de tarefas. Cada
item traz: o que é, por que importa, o que já foi resolvido, o que continua
aberto e qual decisão depende de você.

**Como ler:** a tabela abaixo ordena por gravidade. Os itens 1–3 afetam
**resultados ou validade científica**; 4–6 afetam **custo e reprodutibilidade**;
7–9 são **método e processo**; 10 é higiene do repositório.

| # | Problema | Gravidade | Estado |
|---|---|---|---|
| 1 | Perda de resultados terminais (O-4b) | alta — integridade | **aberto**, causa raiz conhecida |
| 2 | Capacidade de streaming para respostas longas | alta — limite duro | **aberto**, mitigação proposta |
| 3 | Paridade entre os três braços | alta — validade da comparação | **parcial**, subgates offline fechados |
| 4 | Controle financeiro global | média-alta — custo | **resolvido na base**, falta ligar |
| 5 | Variabilidade de endpoint do provedor | média — reprodutibilidade | **aberto**, decisão sua |
| 6 | Teto de tokens assimétrico (526 × 512) | média — validade | **resolvido** |
| 7 | Conflito entre CI de segurança e gates por crate | média — processo | **aberto**, decisão sua |
| 8 | Benchmarks: licenças e limites metodológicos | média — método | **aberto**, decisão sua/orientador |
| 9 | Margens estatísticas e aprovação metodológica | média — método | **aberto** (G20) |
| 10 | Higiene: arquivo do autor no histórico | baixa | **aberto**, decisão sua |

---

## 1. Perda de resultados terminais (O-4b) — o problema mais sério

### O que é

Quando um agente é morto no meio de uma inferência, outro agente assume a task
(por requeue do orquestrador ou por histórico `TransientLocal`) e a conclui.
Em uma fração das execuções, **o cliente não recebe o resultado final** — mesmo
com o workflow chegando a `DONE` do lado do agente.

### Por que é um problema real

É um problema de **integridade**: o sistema pode considerar um trabalho
concluído enquanto o consumidor não o vê. Em uma campanha que mede taxa de
sucesso, isso vira erro de medição — e, pior, erro que depende de quem está
lendo o estado.

### O que se sabe (evidência)

Documentado em `specs/905-otimizacao/o4b/README.md` e
`OBSERVER_2026-12-08.md`:

1. O **republisher** de estados terminais (que reenvia o `DONE` até o readback
   confirmar) é **no-op** no cenário real: o readback do próprio agente já
   aceita o `DONE` dele na primeira checagem. Não há o que republicar do ponto
   de vista do agente.
2. A perda está **adiante**: o leitor do **cliente** não recebe o `DONE` **ou**
   o chunk final — a condição de término do cliente exige **ambos**.
3. Hipótese principal: o requeue do orquestrador com `ownership strength 200`
   sobre uma instância que outro agente já processa muda o **dono arbitrado** nos
   demais readers, e o `DONE` do agente perde a arbitragem.
4. O agente B costuma clamar a task ~2 s **antes** do requeue (por histórico
   `TransientLocal`), o que torna a ordem dos eventos crítica.
5. O fix atual está **default OFF** (`AGENT_ENSURE_TERMINAL=1` liga) porque não
   provou benefício: 2/5 sem fix contra **0/5** com fix, o que sugere
   interferência sistemática, não sorte.

### O que falta

Um **observador instrumentado** em processo dedicado, imprimindo a cada 500 ms o
`(status, assigned_agent, writer inferido)` da instância e **todos** os chunks
de `TaskOutput` com `seq_num`. Isso resolve quem é o dono arbitrado em cada
reader ao longo do tempo — que é a informação que falta.

Sem isso, qualquer "correção" é chute. O plano assume que este item pode terminar
como **bloqueio documentado com causa raiz**, não como correção.

---

## 2. Capacidade de streaming para respostas longas

### O que é

O conteúdo de uma inferência chega em streaming como uma sequência de chunks em
`TaskOutput`. Existem **dois** limites independentes:

| Camada | Limite | Mutabilidade |
|---|---|---|
| DDS (reader) | `KeepLast(64)` por instância, `TransientLocal`, `Exclusive` | **estrutural** — só muda recriando a entidade |
| Aplicação (cache) | `MAX_CHUNKS_PER_KEY = 8192` por `task_id` | constante de código |

### Por que é um problema real

Com os perfis de geração novos (até 131 072 tokens por chamada) e ~8 tokens por
chunk, um stream pode chegar a **~16 384 chunks** — acima do cache (8 192) e
muito acima do histórico DDS (64) se o reader atrasar.

Hoje, acima de 8 192 chunks o cache **descarta os mais antigos** e a montagem do
artefato **falha de forma tipada** (`SeqGap`). Isso é seguro — não trunca nem
entrega artefato incompleto —, mas é um **limite duro**: os perfis
`extended-64k` e `stress-128k` não funcionam no caminho atual.

### O que já foi feito

- Cap elevado de 256 para 8 192 (o de 256 falhava com respostas reais de
  121–474 chunks).
- 9 testes offline cobrindo 1K–128K tokens, duplicados, fora de ordem, buraco,
  chunk final ausente, corte por reinicialização e streams concorrentes.
- Auditoria dos dois limites registrada em `STREAMING_VALIDATION_REPORT.md`.

### O que falta e a decisão

**Coalescer deltas no agente** (acumular conteúdo até um limiar de bytes/tempo e
publicar chunks maiores, mantendo `seq_num` contíguo) resolve sem mudar
contrato. A alternativa é **elevar o cap**, ao custo de memória por task. A
terceira é deixar como está e tratar os perfis longos como fora de alcance.

---

## 3. Paridade entre os três braços — a validade da comparação

### O que é

Comparar DDS, MAF e LangGraph só vale se os três executarem **o mesmo trabalho
lógico** com as mesmas condições. Hoje há duas assimetrias conhecidas.

### Assimetria 1 — teto de tokens (resolvida)

O braço DDS cortava em **526** tokens por nó (derivação implícita
`(agregado − planner)/nós`), enquanto os braços Python cortavam em **512** por
chamada. Medido no piloto 4: 24 de 30 inferências do DDS pararam em 526; 19 de 24
do LangGraph em 512. Ou seja, os dois braços truncavam a maior parte das
respostas — **mas não no mesmo ponto**.

Resolvido em M2: o teto por nó agora é explícito na política e o compilador
**rejeita** a configuração quando ele não cabe no agregado (nunca reduz um braço
em silêncio).

### Assimetria 2 — montagem de prompt (aberta)

O engine monta **uma** mensagem de usuário (template do nó + seções de artefato
resolvido); os baselines usam `build_messages` (system + ENTRADA + rótulos por
saída anterior). A diferença é **estrutural** e está registrada em
`evidence/PARITY_CROSS_ARM.json` (`dds_versus_python_byte_identical = false`).

O que ainda falta: comparar as **requisições efetivamente enviadas ao
provedor** (o corpo HTTP), não apenas os templates. É isso que transforma
"há uma diferença" em "a diferença afeta o resultado de forma mensurável".

### O que já foi feito

- Representação canônica independente de framework, com hash estável.
- Validação estrutural (dependência inexistente, ciclo, modelo ausente, saída
  não declarada).
- Teste diferencial entre braços com **controle negativo**: uma divergência de
  um único braço é detectada e apontada por nó.
- Subgates do G19: **configuração offline** e **funcional com fixtures** fechados.

### O que não pode ser feito agora

Paridade com **inferência real** e paridade **científica confirmatória** exigem
autorização de gasto e repetição independente. Por isso o **G19 permanece
BLOCKED** — e não deve ser marcado como resolvido só porque os três braços
completaram um piloto.

---

## 4. Controle financeiro global

### O que é

Antes desta etapa, o orçamento era um contador **em memória por processo**:
`openrouter::Budget`, com tetos separados para o planner e para o agente. Em
uma campanha com vários processos (planner + agentes + MAF + LangGraph + retries),
não existe teto global — cada processo gasta o seu.

### Por que é um problema real

Dois motivos: (a) **risco de estourar o orçamento** sem perceber; (b) **contabilidade
científica** — sem um registro único, o custo por workflow, por braço e por
condição vira soma de fontes que podem divergir.

### O que já foi feito

Ledger SQLite transacional por campanha, em micro-USD inteiros, com:

- reserva atômica e invariante `confirmado + reservado <= autorizado`;
- custo desconhecido que **não** vira zero (a reserva fica em `unknown`);
- fail-closed (sem autorização, sem preço, sem reserva: a chamada não acontece);
- sobrevivência a reinício;
- teste de concorrência: 8 threads com conexões próprias reservaram exatamente o
  teto.

### O que falta

**Ligar o ledger ao CLI do agente e do `luna-run`** — a ponte
(`Budget::with_ledger`) existe e está testada, mas os binários ainda usam o
`Budget` em processo. Isso é trabalho meu, não decisão sua.

---

## 5. Variabilidade de endpoint do provedor

### O que é

O OpenRouter roteia um mesmo modelo para **vários provedores**. Para
`z-ai/glm-5.3` foram medidos **48 endpoints**, com preços, limites de saída,
quantização e suporte a parâmetros diferentes. A API **não informa a URL** do
endpoint — apenas nome, tag e provedor.

### Por que é um problema real

Sem fixar o endpoint, **preço e latência variam entre execuções da mesma
condição**. Isso ataca diretamente a reprodutibilidade e qualquer afirmação de
custo. O lockfile experimental existe (com hash e verificação), mas ainda não
fixa endpoint.

### Decisão sua

Fixar um endpoint por modelo (mais estável e barato), ou aceitar a variação e
**limitar a conclusão** — registrando explicitamente que o custo e a latência
medidos incluem variabilidade de roteamento.

---

## 6. Teto de tokens assimétrico — já resolvido, mas vale registrar o porquê

O sintoma era simples (526 × 512) e a causa era de **política**: o
`max_tokens` do intent é o teto **agregado** do workflow, e o compilador
distribuía esse agregado entre os nós descontando os tokens do planner. Resultado:
o limite por nó dependia do consumo do planner — uma variável que não deveria
influenciar o limite de saída dos agentes.

A correção separou os conceitos: teto por nó explícito, agregado limitando o
workflow inteiro, reserva do planner separada. E, quando o limite pedido não cabe
no agregado, a compilação **falha** em vez de reduzir um braço.

---

## 7. Conflito entre o CI de segurança e os gates por crate

### O que é

`scripts/ci/check-security-workflows.sh` **obriga** que o `security.yml`
contenha `cargo clippy --workspace --all-targets --all-features` e
`cargo test --workspace --all-features`. Esses comandos **unificam features
entre pacotes** e quebram os testes do space v2 — exatamente o motivo pelo qual
existem os gates por crate (`tools/ws_test.sh` / `ws_clippy.sh`).

### Por que é um problema real

É um conflito entre duas regras que você mesmo definiu: a política de workflow
(imutável, verificada por script) e a estratégia de gates por crate (necessária
por causa da unificação de features). Enquanto não for resolvido, o job de
segurança fica vermelho — e a tentação perigosa seria "resolver" removendo
testes ou ignorando vulnerabilidades.

### Opções

1. **Investigar a raiz**: fazer `--workspace --all-features` passar de verdade.
2. **Emendar a política** (script + workflow), **com sua aprovação**.
3. Deixar vermelho e registrar.

Não vou editar a política unilateralmente.

---

## 8. Benchmarks: licenças e limites metodológicos

### O que foi feito

Verificação em fonte primária dos 8 candidatos, com estratégia de busca e
critérios de inclusão/exclusão (`LITERATURE_VERIFICATION.md`), mais proveniência
e auditoria técnica (`BENCHMARK_SELECTION.md`,
`BENCHMARK_INTEGRATION_MATRIX.md`).

### Os limites reais encontrados

- **REALM-Bench**: o repositório **não declara licença** — incorporar código
  derivado depende de autorização dos autores.
- **ProtocolBench**: a licença do **artigo** não foi confirmada pelo editor; o
  número de execuções (R) **não é conhecido** e as tabelas do artigo **não
  reportam IC nem variância** — o que limita seu uso como evidência de diferença
  pequena em sucesso/recuperação.
- **MultiAgentBench**: existem **dois repositórios** com conteúdo distinto; a
  escolha do commit de congelamento faz parte da decisão.
- **DDS-Perf × ddsperf**: são artefatos **distintos** (o primeiro é acadêmico e
  inacessível sem credencial; o segundo é a ferramenta embutida no CycloneDDS).
- **Obra de confiabilidade de agentes**: não há código oficial; qualquer
  reimplementação local precisa ser confrontada com o texto publicado.
- Duas obras DDS tiveram apenas metadados e resumo verificados (texto integral
  não aberto).

### Por que isso importa

Não é burocracia: se a campanha se apoiar em um benchmark cuja licença não
permite uso do código, ou em tabelas sem variância, a conclusão fica frágil.
Por isso **ER18 (licenças) está BLOCKED** e nenhum adaptador foi implementado.

---

## 9. Margens estatísticas e aprovação metodológica (G20)

### O que é

O protocolo já define que qualquer afirmação de equivalência exige **TOST com
margens pré-registradas antes da coleta**. As margens para os modos com inferência
real **não existem** — e não podem ser inventadas depois de ver os resultados.

### O que já existe

- `baselines/py/baselines/analysis.py` com percentis, TOST e Hodges–Lehmann.
- Scripts TOST em `specs/880-campanha/analise/`.
- `STATISTICAL_ANALYSIS_PLAN.md` com os métodos e as margens **vazias** de
  propósito.

### O que falta

Aprovação do orientador e definição das margens. Enquanto isso, **G20 permanece
BLOCKED** e nenhuma coleta confirmatória pode começar.

---

## 10. Higiene do repositório

O arquivo `crates/frontier-runtime/tests/frontier_path.rs.append` (um rascunho
de testes que já estão no `frontier_path.rs`) entrou por engano no commit
`ff301bf`, quando usei `git add` por diretório. Foi removido do índice em
`2e35c7f` — o arquivo continua no disco, não rastreado —, mas **permanece no
histórico** daquele commit. Sem force-push não há como reescrever.

Opções: manter a branch como está, ou recriar a branch a partir de `a62d9ff`
reaplicando os commits seguintes.

---

## O que **não** é problema (para evitar confusão)

- **O braço DDS não completa**: resolvido nesta etapa — a causa era a semente
  publicada antes do laço do runtime; hoje 8/8 nos três braços no piloto 4.
- **O gate de testes do workspace**: verde no Linux (1 505 testes, 0 falhas, 0
  bloqueios) e no Windows (`WS_TEST_FAIL=0`, 3 bloqueios de ambiente por
  NASM em crates fora do caminho ativo).
- **Gasto**: US$ 0 autorizado e realizado; nenhuma chamada paga; o catálogo está
  com `live_requests_enabled = false`.
