# Manual do Usuário — DDS Orchestrator Studio

> Aplicativo: `orchestrator-studio` (binário `studio` / `studio.exe`) + `studio-node` (binário `studio-noded`).
> Referência técnica: [crates/orchestrator-studio.md](crates/orchestrator-studio.md), [crates/studio-node.md](crates/studio-node.md).
> Telas marcadas **[requer `dds`]** exigem compilação com `--features dds`.

O **Studio** é a interface desktop nativa (`egui`) para operar o **DDS-LLM-Orchestrator** em **Linux e Windows**: inspecionar a malha DDS de 19 tópicos, consultar o catálogo Cloud OpenRouter M1 e modelos GGUF locais, enviar prompts com perfil de QoS escolhido pelo chamador, disparar workflows A→B→C, acompanhar agentes (HRW Fast-Confirm) e governar o catálogo compartilhado — sempre com dados reais e sem valores fictícios.

## 1. Instalação e Execução (Linux e Windows)

### Windows (nativo)

```powershell
cd src\rust
.\scripts\run-studio.ps1 -Release
# Opcional: com DDS real (requer CMake + MSVC + CycloneDDS):
.\scripts\run-studio.ps1 -Release -WithDds -Domain 170
```

O script configura automaticamente `CARGO_TARGET_DIR` em `%LOCALAPPDATA%\tese-rust-target` (fora de shares SMB), aponta `STUDIO_CATALOG_PATH` para `config\models.openrouter.toml` e inicia `studio.exe`.

### Linux (completo com DDS)

```bash
cd src/rust
export CARGO_TARGET_DIR="$HOME/.cache/tese-rust-target"
export CYCLONEDDS_STATIC=1
cargo run -p studio-node --bin studio-noded                    # 1) nó administrativo (127.0.0.1:4317)
cargo run -p orchestrator-studio --bin studio --features dds   # 2) GUI completa
```

Sem `--features dds`, a GUI abre em modo HTTP-only (ideal para inspeção rápida, chat contra gateway HTTP, auditoria do catálogo Cloud M1/GGUF e operação remota via `studio-noded`).

## 2. Conceitos Fundamentais

- **QoS definido pelo chamador (ADR-01):** o perfil de QoS (`LowCost`, `Balanced`, `Critical`, `Failover`, `StreamLike`) é **sempre selecionado explicitamente pelo operador/chamador** nas telas 3.3 e 3.12 — nunca inferido por IA.
- **Catálogo Cloud M1 (`config/models.openrouter.toml`):** lido em modo somente-leitura na inicialização; exibe planner (`openai/gpt-6-luna`), 4 tiers (`low`/`medium`/`advanced`/`ultra`), limites fail-closed e presença de `OPENROUTER_API_KEY` (apenas booleano — o segredo nunca é gravado ou exibido).
- **Nó alvo (`studio-noded`):** instância selecionada no header; operações de serviços e catálogo OCC referem-se a esse alvo.
- **Modo protegido:** desarmado por padrão (somente leitura); ações destrutivas exigem armar + confirmação em 2 passos.
- **Segredos só em memória:** tokens Bearer e passphrases SSH nunca são persistidos em disco.

## 3. Tour pelas 14 Telas

### 3.1 Visão Geral
Resumo operacional da malha (26 crates · 19 tópicos · `cyclonedds 3.2.0` · HRW + Cloud M1): 6 cards de saúde + descoberta em tempo real. Atalhos `+`/`-`/`0` ajustam a escala da fonte.

### 3.2 Nó `studio-node`
Conexão RPC ao alvo (`GET /version`, `GET /operations`), token em memória, RTT com média móvel, lease 10 s e log de operações com inspetor JSON.

### 3.3 Inferência & Chat
Chat OpenAI-compatível contra `llm-gateway` ou endpoint local (`STUDIO_INFER_URL`, padrão `http://127.0.0.1:8080`):
- Probe `GET /v1/models` com RTT medido;
- **Atalhos do Catálogo Cloud M1** (seleção em 1 clique de `low`/`medium`/`advanced`/`ultra`) + indicador booleano de `OPENROUTER_API_KEY`;
- **Seletor de Perfil QoS (chamador)** (`LowCost`, `Balanced`, `Critical`, `Failover`, `StreamLike`);
- Parâmetros (`temperature`, `top_p`, `max_tokens`), transcript com estatísticas por turno e exportação JSON.

### 3.4 Runner Local (Opcional)
Subprocesso local opcional de `llama-server` para testes offline com GGUF. Detecta binários e GPU (`nvidia-smi` / `hwmon`) de forma portável entre Linux e Windows. Para produção com custo controlado, prefira o plano Cloud M1 via `llm-gateway`.

### 3.5 Agentes (HRW)
Duas fontes independentes lado a lado:
- **Seção A (DDS):** `AgentRegistry` ao vivo (slots, lease, saúde);
- **Seção B (HTTP):** `GET /api/v1/agents` no orquestrador (`STUDIO_ORCH_URL`, padrão `http://127.0.0.1:8080`), taxas de conclusão, EMA de latência e exportação JSON.

### 3.6 Despacho
Envio síncrono direto `POST /api/v1/chat/completions/sync` com decomposição real de latência **T1–T6** (fila, inferência, transporte, serialização), modelo padrão do catálogo M1 (`deepseek/deepseek-v4.1-flash-1017`), abas de payload bruto/headers e histórico reenviável.

### 3.7 Catálogo Cloud & GGUF
- **Topo:** card **Catálogo Cloud OpenRouter (M1 — Fail-Closed)** mostrando planner, schema `plan-proposal.v2`, 4 tiers, limites de tokens/paralelismo, flags `LIVE`/`LEDGER` e status de `OPENROUTER_API_KEY`.
- **Base:** auditoria SHA-256 de artefatos GGUF locais (`STUDIO_MODELS_DIR`) contra manifesto congelado, com hash assíncrono, progresso, cancelamento e exportação de relatório.

### 3.8 Serviços (`systemd`)
Controle remoto no `studio-noded` alvo: plano pretendido × efetivo, intertravamento do modo protegido + confirmação em 2 passos e trilha de auditoria.

### 3.9 Catálogo Compartilhado
Cliente OCC de revisões do `studio-noded`: snapshot, feed de mutações, tratamento estruturado de conflito `409` e publicação/tombstone validados.

### 3.10 Máquinas
Descoberta multi-host via `Studio.NodePresence` (lease 10 s), classificação de estado (`online`/`offline`/`auth-pending 401`) e registro manual com probe prévio em `/version`.

### 3.11 Topologia DDS **[requer `dds`]**
Mesh desenhado em tempo real sobre o domínio DDS, 6 contadores, filtros por tópico canônico, 7 abas de inspeção e log de `TaskOutput` (somente `read`, nunca `take`).

### 3.12 Workflow (A→B→C)
Pipeline sequencial canônico sobre `Tasks` → `TaskOutput` com HRW Fast-Confirm e `Ownership::Exclusive`. Inclui seletor explícito de **Perfil QoS (chamador)**, modelo alvo (`deepseek/deepseek-v4.1-flash-1017`), cards por estágio, tabela de auditoria e painel de exceções.

### 3.13 Ferramentas & Tool Calls **[requer `dds`]**
Inspeção ao vivo de `ToolCall.Request` (mesma instância para request e response, cap 8 KB) e política aplicada pelo `mcp-gateway`.

### 3.14 Logs da GUI
Buffer FIFO de 500 entradas com busca, filtros por nível, pausa com snapshot congelado e exportação `.log`.

### 3.15 SSH Dedicado
Bridge `russh` com chave Ed25519 dedicada por instalação, verificação explícita de host key (cofre local JSON) e senha apenas em memória.

## 4. Variáveis de Ambiente

| Variável | Padrão | Finalidade |
|---|---|---|
| `STUDIO_DDS_DOMAIN` | `170` | Domínio DDS da descoberta, topologia e workflow |
| `STUDIO_INFER_URL` | `http://127.0.0.1:8080` | Endpoint HTTP inicial da tela 3.3 |
| `STUDIO_ORCH_URL` | `http://127.0.0.1:8080` | Endpoint HTTP inicial da tela 3.5 |
| `STUDIO_DISPATCH_MODEL` | `deepseek/deepseek-v4.1-flash-1017` | Modelo padrão na tela 3.6 |
| `STUDIO_WF_MODEL` | `deepseek/deepseek-v4.1-flash-1017` | Modelo padrão na tela 3.12 |
| `STUDIO_CATALOG_PATH` | `config/models.openrouter.toml` | Caminho do catálogo Cloud M1 |
| `STUDIO_MODELS_DIR` | `$HOME/tese/models` ou `%USERPROFILE%\tese\models` | Diretório opcional de modelos GGUF |
| `STUDIO_SCREEN` | `3.11` (com `dds`) / `3.1` (sem `dds`) | Tela inicial (`3.1`…`3.15`) |
| `STUDIO_TARGET_URL` | auto | Força seleção de um `studio-noded` específico |

## 5. Solução de Problemas

| Sintoma | Causa provável | Ação |
|---|---|---|
| 3.11/3.13 avisam falta de `dds` | Build sem `--features dds` | Recompilar com `--features dds` (ou `-WithDds` no Windows) |
| `OPENROUTER_API_KEY: AUSENTE` | Variável não definida no shell | Exportar a chave apenas no processo do `llm-gateway` (nunca commitar) |
| Falha `401` ao conectar ao nó | `studio-noded` exige Bearer token | Informar o token na tela 3.2/3.10 (fica só em memória) |
| Build lento ou falha no SMB | `CARGO_TARGET_DIR` dentro do share | Usar `%LOCALAPPDATA%\tese-rust-target` (Windows) ou `$HOME/.cache/tese-rust-target` (Linux) |
