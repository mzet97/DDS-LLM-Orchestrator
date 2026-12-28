# Pendências Exclusivamente Humanas e Decisões do Autor / Orientador — Fase A5

Este documento lista **apenas** os itens que exigem decisão editorial do autor, orientação acadêmica ou avaliação humana independente — separados de todas as tarefas técnicas, de código, de auditoria estatística e de reprodução já concluídas na Fase A5.

---

## 1. Avaliação Humana Cega de Adequação Semântica do `EXP6-B` (RQ6)

### Situação verificada na A5
- Os indicadores automáticos dos 500 planos históricos (série 917, 100 prompts × 5 repetições) foram conferidos em `fontes/exp6_b.jsonl`:
  - `schema_valid`: **`500/500`** (`100%`)
  - `matches.qos_profile`: **`500/500`** (`100%`) — *ressalva:* confirma aderência ao rótulo do prompt, mas não comprova isoladamente toda a política ADR-01 nem adequação semântica.
  - `dag_acyclic`: **`499/500`** (`99,8%`) — a única reprovação (`exp6-090`, repetição `0`) decorre de divergência de acentuação em identificador de nó referenciado, e não de ciclo no grafo.
- A cópia histórica da segunda ficha continha `revisao_ia` nos 100 itens, o que **não comprova dupla anotação humana**. Nenhuma IA pode preencher ou arbitrar essas fichas.

### Protocolo pronto para execução humana independente (retrospectivo, custo US\$ 0,00)
1. **Amostra congelada:** reutilizar as respostas preservadas dos `100` prompts originais (1 resposta representativa por prompt ou a amostra definida pelo orientador), ocultando metadados de sistema/origem e qualquer anotação prévia.
2. **Dois avaliadores humanos independentes e cegos (A e B):** cada avaliador preenche sua própria cópia da ficha avaliando, em escala binária ou ordinal definida antes do início, (i) aderência semântica das etapas ao pedido, (ii) suficiência das dependências do DAG e (iii) ausência de violação do escopo/QoS solicitado pelo chamador.
3. **Cálculo de concordância antes do consenso:** computar o coeficiente **$\kappa$ de Cohen** (e concordância percentual) sobre as fichas independentes **antes** de qualquer reunião de reconciliação (meta pré-registrada: **$\kappa \ge 0{,}75$**).
4. **Registro transparente na dissertação:** declarar o caráter retrospectivo da dupla avaliação humana, preservar intactos os rótulos originais sem expor nomes ou identidades pessoais no repositório público e registrar as divergências reconciliadas separadamente.

---

## 2. Observação Visual em Monitor Físico do `EXP12` (RQ8 — Studio)

### Situação verificada na A5
- Evidências já concluídas: 206 testes *headless* do Studio, auditoria de QoS (`DataSpace` herda `Deadline = ∞` em `c49c109`), latência de atualização via API de serviço em 10 execuções (`mediana 15,48 ms`, `p95 17,90 ms`, `fontes/exp12_a1_summary.json`) e capturas históricas (Figuras 23–25).
- **Decisão pendente do orientador:** definir se as evidências atuais (206 testes *headless* + latência de API + Figuras 23–25, declarando explicitamente a ausência de medição cronometrada evento → primeiro quadro na tela) são suficientes para a defesa, ou se deseja executar uma sessão presencial em monitor físico medindo o intervalo evento → primeiro quadro correto (meta `< 2 s`) no roteiro de 9 passos em 3 máquinas.

---

## 3. Inserção Manual das Atualizações no `dissertacao.tex` (Overleaf)

- Para preservar o *tracking* manual no Overleaf, nenhum arquivo do projeto LaTeX original foi modificado automaticamente.
- O autor deve aplicar os trechos prontos de `dissertacao/GUIA_MODIFICACOES_DISSERTACAO_919_A5.md`, copiar as 4 figuras vetoriais (`dissertacao/figures_a5/*.pdf`) e as 7 tabelas (`dissertacao/tabelas_a5/*.tex`), conferindo visualmente no PDF compilado do Overleaf que:
  1. Todas as menções legadas a *"classificador de QoS"* (`L631` e `L3959`) foram corrigidas para preservar a **ADR-01**.
  2. Os resultados do protótipo nativo Rust **`wf-daemon` (A5)** estão claramente distinguidos dos resultados históricos do caminho híbrido (`c49c109`, A3).

---

## 4. Decisões Editoriais / Escopo Opcional para a Banca

1. **Alinhamento de `mcp>=2,<3` no ambiente Python:** opcional caso o autor deseje reexecutar os 23 testes unitários do servidor MCP em Python (não altera nenhum resultado experimental da dissertação).
2. **Estender `wf-daemon` (A5) para sessão longa de 15 min ou `EXT4`:** opcional; o ensaio controlado de 4 braços em `c=8` (`30` blocos) já demonstra que a execução 100% em Rust mantém e amplia (+16,6%) o ganho do caminho híbrido.
3. **Submissão *upstream* ao Eclipse CycloneDDS:** opcional pós-defesa, usando o reproduzidor isolado de `dds_rhc_default.c:546` documentado no Apêndice C (`5.371.568 B` em `10.000` chaves).
