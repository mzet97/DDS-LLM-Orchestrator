# REQUIREMENTS — prontidão experimental

Estado: `ATENDIDO` (verificado nesta etapa), `PARCIAL`, `AUSENTE`, `BLOQUEADO`,
`EM_ANDAMENTO`. Nenhum item é marcado sem evidência; a evidência vive em
`evidence/` ou no documento citado.

## Arquitetura

| ID | Requisito | Motivação | Aceitação | Testes | Evidência | Estado |
|---|---|---|---|---|---|---|
| REQ-ARCH-001 | Cloud-only: inferência real só via OpenRouter; sem llama.cpp/GGUF/Ollama/vLLM/modelo local no caminho ativo | Evitar dependência de infraestrutura local e manter o objeto de estudo | Nenhum servidor local de inferência sobe no caminho ativo; `--engine cloud` é o default | suíte do `agent` e `frontier-runtime` | `README_CLOUD_ONLY.md`, `crates/agent/src/main.rs` | ATENDIDO |
| REQ-ARCH-002 | Rust-first: Python só para MAF, LangGraph, harness, coleta, estatística e relatórios | O braço DDS não pode ter coordenação em Python | Nenhuma decisão de coordenação do braço DDS em Python | revisão de código | `baselines/py/baselines/systems/dds_active.py` (só lança processos e lê journal) | ATENDIDO |
| REQ-ARCH-003 | DDS preservado como substrato (sem HTTP/gRPC/Redis/filas entre agentes) | É a contribuição científica | Comunicação entre agentes e engine só por DDS | testes DDS reais | `crates/dds-dataspace`, `evidence/WS_TEST_LINUX_2026-12-09.log` | ATENDIDO |
| REQ-ARCH-004 | Sem fuzzy/FCM/neuro-fuzzy no caminho científico ativo | Escopo da dissertação | `qos-nfcm` isolado como legado | revisão de escopo | `crates/qos-nfcm` (marcado LEGADO) | ATENDIDO |

## Financeiro

| ID | Requisito | Motivação | Aceitação | Testes | Evidência | Estado |
|---|---|---|---|---|---|---|
| REQ-BUDGET-001 | Saldo de US$ 10 **não** é autorização de gasto | Evitar consumo acidental | Nenhum caminho pago é habilitado por existir saldo ou chave | — | `CLOUD_BUDGET_REPORT.md` | ATENDIDO |
| REQ-BUDGET-002 | Teto científico global de US$ 200 | Viabilidade da campanha | Invariante `confirmado + reservado <= autorizado` no ledger | teste do ledger | `CLOUD_BUDGET_POLICY.md` | PARCIAL (política documentada; ledger em M3) |
| REQ-BUDGET-003 | Etapa atual = preparação, sem campanha | Nada de coleta confirmatória | Nenhum comando de campanha executado | — | `gates.json` | ATENDIDO |
| REQ-BUDGET-004 | `live_requests_enabled = false`; sem `--allow-paid-api`; sem chamada paga de sondagem | Gasto só com autorização explícita | Cliente recusa chamada paga; scripts de campanha não passam a flag | teste fail-closed do `openrouter` | `config/models.openrouter.toml`, `crates/openrouter/src/client.rs:383` | ATENDIDO |
| REQ-BUDGET-005 | Perfis `development` (US$ 0), `smoke` (desabilitado), `pilot`, `confirmatory`; contingência só com autorização | Controle por fase | Perfis existem e somam dentro do teto global | testes de perfil | `CLOUD_BUDGET_POLICY.md` | AUSENTE |

## Modelos

| ID | Requisito | Motivação | Aceitação | Testes | Evidência | Estado |
|---|---|---|---|---|---|---|
| REQ-MODEL-001 | Descoberta de capacidades nos endpoints públicos do OpenRouter (`GET /models`, `GET /models/{author}/{slug}/endpoints`), com snapshot versionado | Paridade e congelamento exigem limites/preços reais | Snapshot com id pedido/resolvido, provedor, endpoint, janela, limites, preços, parâmetros, streaming, structured outputs e timestamp; campos ausentes marcados como desconhecidos | teste com resposta fixa (sem rede paga) | `TOKEN_POLICY.md` | AUSENTE |
| REQ-MODEL-002 | Lockfile experimental (model id, resolvido, endpoint, limites, roteamento, preços, timestamp, hash, revisão) | Reprodutibilidade | Lockfile gerado e verificado; alias móvel resolvido antes da campanha | teste de hash/revisão | `ModelCatalogSnapshot` em `crates/openrouter/src/catalog.rs:232` | PARCIAL |

## Tokens

| ID | Requisito | Motivação | Aceitação | Testes | Evidência | Estado |
|---|---|---|---|---|---|---|
| REQ-TOKEN-001 | Limites independentes: por nó, planner, workflow, entrada, contexto, raciocínio, retries, paralelismo, nós, custo | O teto por nó implícito (526) quebra a paridade | Nenhum limite deriva de outro de forma implícita | testes de política e compilador | `TOKEN_POLICY.md` | AUSENTE |
| REQ-TOKEN-002 | Perfis `standard-16k/32k`, `extended-64k`, `stress-128k`, `model-max` | Operacionalizar limites por condição | Perfil seleciona limites; `model-max` respeita endpoint e janela | testes de perfil | — | AUSENTE |
| REQ-TOKEN-003 | Limite efetivo = min(solicitado, endpoint, contexto − reserva, agregado restante, orçamento restante); rejeitar se os três braços não puderem ter o mesmo | Nunca reduzir um braço em silêncio | Configuração inválida é recusada antes de executar | teste de recusa | — | AUSENTE |
| REQ-TOKEN-004 | Reserva do planner separada da reserva dos nós | Variação do planner não pode mexer no teto dos agentes | Teto por nó independe de `planner_tokens` | teste do compilador | `crates/luna-planner/src/compiler_v2.rs:253-255` (hoje deriva) | PARCIAL |
| REQ-TOKEN-005 | Paridade de parâmetros de inferência entre os três braços | Validade da comparação | Modelo resolvido, endpoint, temperatura, top-p, limite de saída, raciocínio, streaming, timeout, retries, ferramentas, structured outputs e formato de mensagens idênticos | teste diferencial | `PARITY_REPORT.md` | PARCIAL |

## Financeiro operacional (FinOps)

| ID | Requisito | Motivação | Aceitação | Testes | Evidência | Estado |
|---|---|---|---|---|---|---|
| REQ-FINOPS-001 | Ledger persistente e compartilhado (campanha, autorizações, reservas, chamadas, reconciliação) | Teto global real com múltiplos processos | Ledger sobrevive a reinício; cobre planner, agentes, MAF, LangGraph, retries e chamadas em andamento | testes do ledger | — | AUSENTE |
| REQ-FINOPS-002 | Reserva atômica antes da chamada (validar → preço → estimar → reservar → autorizar → registrar → reconciliar) | Nunca estourar o teto | Invariante mantido sob concorrência | teste de concorrência | `openrouter::Budget` hoje é em processo | PARCIAL |
| REQ-FINOPS-003 | Custo desconhecido não vira zero | Honestidade financeira | Estado `desconhecido`; reserva não é liberada sem evidência | teste de reconciliação | `openrouter/src/client.rs` | PARCIAL |
| REQ-FINOPS-004 | Fail-closed quando ledger indisponível, preço desconhecido, teto atingido, autorização ausente, modelo fora do manifesto | Não gastar sem garantia | Chamada recusada com erro tipado | teste de falha | — | PARCIAL |
| REQ-FINOPS-005 | Estimador de custo por cenário/modelo/benchmark, sem inferência | Planejar a campanha | Cenários otimista/esperado/conservador com premissas | dry-run | `tools/budget_dry_run.py` | PARCIAL |

## Streaming

| ID | Requisito | Motivação | Aceitação | Testes | Evidência | Estado |
|---|---|---|---|---|---|---|
| REQ-STREAM-001 | Auditoria de `ResourceLimits` e histórico dos tópicos DDS | Respostas longas | Relatório com limites por tópico e folga | — | `STREAMING_VALIDATION_REPORT.md` | AUSENTE |
| REQ-STREAM-002 | Avaliação de memória por agente/slot/workflow/chunk/artefato/cópias | Evitar OOM em campanha | Estimativa documentada com limites | — | — | AUSENTE |
| REQ-STREAM-003 | Backpressure, limites de memória, integridade, cancelamento, liberação; nunca descartar chunk em silêncio nem entregar artefato incompleto | Correção | Comportamento verificável por teste | testes de integridade | `assemble_task_output` falha tipada | PARCIAL |
| REQ-STREAM-004 | Testes offline de 1K–128K tokens, >8 192 chunks, duplicados, fora de ordem, final ausente, buracos, desconexão SSE, saturação, concorrência, cancelamento, reinício | Validar antes da campanha | Suíte verde sem inferência | testes de fixture | — | AUSENTE |

## Paridade

| ID | Requisito | Motivação | Aceitação | Testes | Evidência | Estado |
|---|---|---|---|---|---|---|
| REQ-PARITY-001 | Representação canônica independente de framework, com hashes | Comparar o mesmo trabalho lógico | Estrutura com workflow/case/DAG/agentes/prompts/ferramentas/contratos/modelo/parâmetros/retries/timeouts/conclusão/recursos | teste de hash e de round-trip | `CONTRACTS.md` | AUSENTE |
| REQ-PARITY-002 | Comparar as **requisições enviadas** ao provedor, não só templates; divergências documentadas com impacto | A diferença estrutural de prompt hoje é só registrada | Hash das requisições por braço; divergências com impacto estimado | teste diferencial | `evidence/PARITY_CROSS_ARM.json` | PARCIAL |
| REQ-PARITY-003 | Modos A e B separados; nunca misturar | Validade | Modo A como comparação principal; Modo B complementar | — | `EXPERIMENTAL_PROTOCOL.md` | PARCIAL |
| REQ-PARITY-004 | Baselines configurados conforme recomendação dos frameworks; sem desabilitar checkpoint/persistência/recuperação | Justiça | Diferenças de linguagem/runtime/persistência registradas | — | `PARITY_REPORT.md` | PARCIAL |
| REQ-PARITY-005 | Subgates do G19 (configuração offline, funcional com fixtures, inferência real, científica) | Não declarar paridade além do evidenciado | Subgates offline PASS; G19 global BLOCKED | — | `gates.json` | AUSENTE |

## Literatura e benchmarks

| ID | Requisito | Motivação | Aceitação | Evidência | Estado |
|---|---|---|---|---|---|
| REQ-LIT-001 | Verificação em fonte primária dos 8 candidatos; arXiv não é fundamentação principal; não verificados saem da seleção | Rigor bibliográfico | Tabela com status por obra | `LITERATURE_VERIFICATION.md` | EM_ANDAMENTO |
| REQ-LIT-002 | Pesquisa complementar com estratégia e critérios de inclusão/exclusão | Cobertura | Estratégia registrada | `LITERATURE_VERIFICATION.md` | EM_ANDAMENTO |
| REQ-BENCH-001 | Proveniência por benchmark (13 campos) e versões congeladas | Licença e reprodutibilidade | Proveniência completa | `BENCHMARK_SELECTION.md` | EM_ANDAMENTO |
| REQ-BENCH-002 | Auditoria técnica antes de implementar adaptador, incluindo chamadas pagas ocultas | Não gastar nem herdar risco | Auditoria por benchmark | `BENCHMARK_INTEGRATION_MATRIX.md` | EM_ANDAMENTO |

## Harness, telemetria, reprodutibilidade, estatística e segurança

| ID | Requisito | Motivação | Aceitação | Evidência | Estado |
|---|---|---|---|---|---|
| REQ-HARNESS-001 | Evoluir `driver.py` com `plan/validate/dry-run/run-offline/estimate/report`, perfis, manifestos, ledger, retomada e cancelamento seguro | Um único harness | CLI offline completo | `RUNBOOK.md` | AUSENTE |
| REQ-TELEM-001 | Registro padronizado por execução (campos do SDD §29), allowlist sem segredo/prompt/conteúdo | Comparabilidade | Schema testado | `DATA_MANAGEMENT_PLAN.md` | PARCIAL |
| REQ-REPRO-001 | Manifestos com git SHA, dependências, versões, QoS, processos, SO, hardware, rede, catálogo, endpoint, parâmetros, dataset, seeds, planos, hashes, políticas financeiras e versões de benchmark | Reprodutibilidade | Manifesto gerado e validado | `DATA_MANAGEMENT_PLAN.md` | PARCIAL |
| REQ-STAT-001 | Infraestrutura estatística parametrizável (descritiva, percentis, IC95, efeito, bootstrap, testes, McNemar, TOST, Holm, poder, sobrevivência); margens TOST vazias | Não inventar aprovação | Scripts parametrizados | `STATISTICAL_ANALYSIS_PLAN.md` | PARCIAL (`analysis.py` e scripts TOST existem) |
| REQ-SEC-001 | Auditoria de segredos, TLS, autorização paga, consistência do ledger, concorrência, exaustão, locks, persistência, corrupção, dependências, CI e licenças | Qualidade | Relatório de auditoria | `SECURITY_REQUIREMENTS.md` | PARCIAL |
| REQ-O4B-001 | Investigar a perda de resultados terminais; teste de regressão com causa raiz ou bloqueio documentado | Integridade | Causa raiz explicada | `FAILURE_MODEL.md`, `specs/905-otimizacao/o4b/` | PARCIAL |
