# tests — gates executados e resultados (F0)

> **Estado real em 2026-12-09:** esta tabela é o registro histórico do plano
> F0–F8 e está desatualizada (a frase "nenhum comando `cargo` foi executado"
> já não vale para as linhas abaixo). O estado vivo está em `notes.md`
> (§I.11–§I.13), `CLOUD_MIGRATION_GATES.json` (23 gates: 20 PASS / 0 FAIL /
> 3 BLOCKED) e `PROMOTION_STATE.json`. Correções que invalidam linhas desta
> tabela: **F4, F5 e F6 não estão mais "pendentes"**; a falha de `/proc` no
> Windows foi corrigida (`File::try_lock`; `workflow-engine` 46/46);
> `luna-planner` tem 112 testes no build padrão (inclui as 4 fixtures do
> pacote SDD) e 113 com `research-openai`; `frontier-openai` saiu do build
> padrão do `luna-planner`; e o braço DDS do driver roda no caminho ativo
> (`--dds-mode active`).

Nenhum comando `cargo` foi executado até agora. Esta tabela é atualizada a
cada marco com o comando real e a saída observada.

| Fase | Gate | Comando | Resultado |
|---|---|---|---|
| F0 | Documentação e congelamento | — | **feito** (AS_IS, riscos, inventário, matriz, manifesto, 8 ADRs, requisitos, design, tasks, tests, traceability) |
| F0 | idlc disponível | `Get-Command idlc` | **ausente** ⇒ R1 materializado; tipos v2 sem metadados XTypes |
| F0 | Python para ferramentas de build | `python --version` | 3.12.10 |
| F1 | Contratos v2 | `cargo test -p dds-contract` | **PASS** — 11 lib + 4 fixture v1 + 5 fixture v2 + 1 mock_parity + 3 t809, 0 failed |
| F1 | Contratos v2 | `cargo test -p dds-dataspace` | **PASS** — 14 lib (5 novos v2) + 9 cache + 1 contract + 2 t808 + 9 workflow_space, 0 failed |
| F1 | IDL v2 com `dds` | `cargo check -p dds-contract --features dds` | **PASS** (exit 0) |
| F1 | Lint/formato | `cargo clippy -p dds-contract -p dds-dataspace --all-targets -- -D warnings`; `cargo fmt --check` | **PASS** (0 warnings; fmt limpo) |
| F2 | Parser e política | `cargo test -p luna-planner` | **PASS** — 35 testes, 0 failed (tags 12, request 13, digest 4, wire 6) |
| F2 | Catálogo v2 | `cargo test -p workflow-engine` | **PASS** — 32 passed, 1 failed (falha pré-existente de `/proc` no Windows, documentada) |
| F2 | Catálogo v2 | `cargo test -p agent` | **PASS** — 13 + 1 + 11 + 3, 0 failed |
| F3 | Cliente Responses | `cargo test -p frontier-openai` | **PASS** — 11 unit (4 dotenv) + 10 fake server, 0 failed |
| F3 | Planejador | `cargo test -p luna-planner` | **PASS** — 56 testes, 0 failed |
| F3 | Lint/formato | `cargo clippy -p frontier-openai -p luna-planner --all-targets -- -D warnings`; `cargo fmt --check` | **PASS** |
| F3 | Live | — | **não executado** (teto não confirmado) |
| F4 | Compilador | `cargo test -p luna-planner` | pendente |
| F5 | Integração DDS | `cargo test -p workflow-engine --features dds -- --test-threads=1` | pendente |
| F6 | Telemetria | testes de auditoria | pendente |
| F7 | Matriz de aceitação | por crate + integração | pendente |
| F7 | Live (1ª janela, teto US$ 0,50) | `luna-probe --allow-paid-api --budget-micro-usd 500000 --max-retries 0` | **EXECUTADO** — 3 chamadas, ver §Live |
| F7 | Fail-closed da sonda | `luna-probe` sem `--allow-paid-api` | **PASS** — recusa com exit 1, custo zero |

| F7 | Verificação Linux completa (VM .62, rustc 1.97.1) | `vm_exec.py` + `cargo test -p dds-contract -p dds-dataspace -p workflow-engine -p agent -p luna-planner -p frontier-openai` | **PASS** — `CARGO_EXIT=0`, 0 failed em todos os blocos (dds-contract 11+4+5+1+3, dds-dataspace 14+9+1+2+9, workflow-engine 33+14+8+9, agent 13+1+11+3, luna-planner 56, frontier-openai 11+10) |
| F7 | Pré-requisito de ambiente na VM | `sudo apt-get install -y libssl-dev` (autorizado pelo autor) | **feito** — destravou `openssl-sys` para o `agent` (reqwest com TLS nativo) |

## Live (F7) — primeira janela, teto US$ 0,50 (500 000 micro-USD)

Autorizado pelo autor (chave em `.env`, saldo US$ 8). Executor:
`luna-probe` (`crates/luna-planner/src/bin/luna_probe.rs`), que recusa sem
`--allow-paid-api` e sem `--budget-micro-usd`. `reasoning.effort=none`,
`max_retries=0`, `store:false`, sem tools/temperature.

| # | Catálogo | `proposal_status` | nós | tokens in/out | custo (micro-USD) | latência | `model_reported` |
|---|---|---|---|---|---|---|---|
| 1 | vazio | `rejected` | 0 | 2 254 / 61 | 256 | 2 919 ms | `gpt-6-luna` |
| 2 | 2 agentes | `ready` | 3 | 2 342 / 560 | 353 | 4 819 ms | `gpt-6-luna` |
| 3 | 2 agentes | `ready` | 2 | 2 342 / 397 | 223 | 4 096 ms | `gpt-6-luna` |

- **Total gasto: 832 micro-USD (~US$ 0,00083)** contra teto de 500 000 e
  saldo de US$ 8.
- **Fail-closed observado:** com catálogo vazio a Luna recusou ("Não há
  agentes nem ferramentas autorizados no catálogo") em vez de inventar
  capacidades — comportamento esperado do prompt + validação.
- **Schema aceito:** as 3 respostas parsearam em `PlanProposal` estrito
  (`deny_unknown_fields`, enums fechados, `status` coerente com a forma).
- **Nenhum campo de QoS** nas propostas (invariante do pacote).
- **Não reprodutível:** a mesma entrada produziu 3 nós (fork/join) na
  chamada 2 e 2 nós (cadeia) na chamada 3 — registrado sem afirmar
  reprodutibilidade da geração remota.
- Evidências: `evidence/live_probe.jsonl` (auditoria, sem prompt/chave),
  `evidence/live_proposal_1.json` (proposta integral), `evidence/agents_probe.json`.

## Ferramentas de VM (specs/frontier-dag-luna/tools/)

- `vm_exec.py <inventory.ini> <host|ip> "<comando>" [timeout_s]` — executa um
  comando remoto lendo usuario/senha do `inventory.ini` em tempo de execucao;
  o segredo nunca aparece no comando, no log ou na saida (redigido).
- `vm_sync.py <inventory.ini> <host|ip> <origem> <destino>` — sincroniza
  `Cargo.toml`, `Cargo.lock` e `crates/` por SFTP para um diretorio novo
  (`~/frontier-verify`), sem tocar na copia implantada `~/tese`.

## Falhas pré-existentes conhecidas

- `workflow-engine`: `journal::tests::reopen_after_drop_keeps_decisions_and_lock_is_reusable`
  falha no Windows porque `proc_alive` consulta `/proc/{pid}`. Comportamento
  esperado no Linux (CI de referência) — **confirmado na VM .62: passa**.
  **Não corrigir.**
