# PARITY_REPORT — M5 (2026-12-09)

## 1. O que foi implementado

- **Representação canônica** (`baselines/py/baselines/canonical.py`):
  workflow id, benchmark case id, DAG com dependências, identidade lógica dos
  agentes, prompts, ferramentas, contratos de entrada/saída, modelo por nó
  (pedido e resolvido), parâmetros de inferência, política de retries, timeouts,
  critérios de conclusão e recursos permitidos — com **hash sha256** da
  serialização canônica.
- **Validação estrutural**: dependência inexistente, ciclo, modelo resolvido
  ausente, saída não declarada, node_id duplicado.
- **Teste diferencial** (`compare_projections`): qualquer divergência de DAG,
  prompt, modelo ou parâmetro entre braços aparece; não normaliza conteúdo
  semântico.

## 2. Testes (7, verdes)

- hash estável e sensível a mutação;
- a forma canônica **não** contém o nome do framework;
- validação detecta dependência inexistente, modelo ausente, saída ausente e ciclo;
- três braços com a mesma forma canônica → sem divergência;
- **controle negativo**: divergência de um único braço (teto de tokens do nó C) é
  detectada e apontada por nó;
- mudança de prompt em um braço é detectada.

## 3. Divergências conhecidas (não mascaradas)

| Divergência | Estado |
|---|---|
| Montagem de prompt: engine = 1 mensagem de usuário com template + seções de artefato; baselines = `build_messages` (system + ENTRADA + rótulos) | **estrutural**, registrada em `evidence/PARITY_CROSS_ARM.json`; a comparação deve ser feita sobre a **requisição enviada**, não sobre o template |
| Teto de tokens 526 × 512 | **corrigido** pela política de tokens (M2): o teto por nó agora é explícito |
| `dds_versus_python_byte_identical = false` | permanece; a paridade exigida é de **trabalho lógico**, não de bytes |

## 3.1 Formato das mensagens alinhado aos baselines (2026-12-09)

Os baselines montam (`baselines/systems/assembly.py::build_messages`):

- `system`: o prompt inteiro do estágio (`load_prompt`);
- `user`: `ENTRADA: {entry}`;
- `user` por saída anterior: `{rótulo}: {conteúdo}`, na ordem.

O engine passou a emitir **exatamente** esse formato
(`build_user_messages` + `build_messages_json`): o template do nó é a
mensagem de sistema e a ENTRADA e cada artefato de entrada viram mensagens
de usuário separadas, rotuladas por `produtor.saída` (a referência
completa do input declarado — só o nome da saída seria ambíguo quando dois
producers declaram a mesma saída). Antes, tudo
era concatenado em um único `user` com seções `=== input ... ===`.

O braço DDS do driver já alimentava o `luna-run` com os **mesmos arquivos de
prompt** dos baselines (`--proposal-file` gerado por `build_proposal`), então
o alinhamento é de forma, não de conteúdo.

Testes: `user_messages_follow_the_baseline_shape`,
`messages_json_preserves_roles_and_order`,
`messages_json_without_system_has_only_user_messages` — suíte do engine com
53 testes lib + 10 de streaming, verde.

## 4. Subgates do G19

| Subgate | Estado |
|---|---|
| G19.a — configuração offline | **PASS** (representação canônica + teste diferencial) |
| G19.b — funcional com fixtures | **PASS** (`evidence/PARITY_OFFLINE.json`, `PARITY_DDS_ARM.json`, ensaio dos três braços) |
| G19.c — inferência real | **não autorizado** |
| G19.d — científica confirmatória | **não autorizado** |

**O G19 global permanece BLOCKED.**

## 5. Pendências

- Comparar as **requisições efetivamente enviadas** ao provedor (hoje o
  diferencial compara a forma canônica; falta capturar o corpo HTTP por braço).
- Modo B (sistema completo) depende de aprovação metodológica.
