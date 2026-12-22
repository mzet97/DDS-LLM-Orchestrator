# REPORT — Frontier Rust Decision Router (2026-12-08)

## O que foi implementado

Nova crate [decision-router](/Z:/tese/src/rust/crates/decision-router/Cargo.toml)
(lib+bin, 22º member do workspace): recebe `Workflow.Intent`, classifica sob
POLICY_V7/QUESTIONS_REVISION=2 com `gpt-6-luna` (Responses API, Structured
Outputs estritos), valida os 12 eixos em Rust e publica `Routing.Decision`
pelo contrato DDS existente. Zero IDL nova, zero Python, zero alteração em
`workflow-engine`/`dds-contract`. Dossiê SDD completo nesta pasta
(spec/requirements/design/tasks/ADRs/traceability/tests/RUNBOOK/ROLLBACK).

## Provas (executadas nesta sessão, custo de API = US$ 0)

- `cargo test -p decision-router`: **38 testes verdes** (33 unit + 5 fake
  HTTP local) — incluindo `questions_digest(2)` = pin
  `3f8d8974f77130ce58899bdf98ce33d5ef41753022bb455cfaa8cca7418ad35a`,
  vetor golden do `payload_hash` igual ao Python, e aceitação pelo
  validador real (`workflow_engine::validate`) em shadow e active.
- Loopback DDS real (domínio 229, dois participants):
  intent → decisão → `Verdict::Accept{shadow_only:true}`. 1 passed.
- `cargo clippy --all-targets [--features dds]`: 0 warnings.
  `cargo build --features dds` (CYCLONEDDS_STATIC=1): verde.
- Smoke `--intent-json` (mock): `DECIDED`, audit só com `prompt_hash`.
- `cargo tree`: nenhum Python/torch/unsloth. `--provider openai` sem
  `--allow-paid-api` é recusado; sem chave, erro tipado.

## Fronteira Rust

Binário sobe offline sem chave e sem Python; DDS compila e roda loopback
neste host Windows. `LIVE_API_NOT_TESTED`: nenhuma chamada paga foi feita
(sem autorização/orçamento nesta sessão) — latência/F1 do Luna seguem
desconhecidos, nada foi afirmado sobre eles.

## Segurança/custo

Segredo só via `OPENAI_API_KEY` (ambiente), nunca logado (audit sem
Authorization/texto). Gasto medido: US$ 0. Orçamento: nenhum configurado
pelo autor ainda; o teto é `--budget-micro-usd`.

## Pendências (prioridade até 03/03/2027)

- P0: aprovação do orientador (Opção A/RQ5) — bloqueia M7/cutover.
- P0: caminho crítico da tese (O-4b, EXP1–EXP4 n≥30) — intocado por esta
  entrega, continua sendo a prioridade sobre qualquer evolução do router.
- P1: A1 humano adjudicado (harness `eval.rs` pronto; gold PENDENTE).
- P1: árvore git suja pré-existente em arquivos congelados (branch
  `t912-dose-capabilities`, HEAD `d58d1fd`) — por isso NÃO houve commit/tag:
  as adições estão não rastreadas (`crates/decision-router/`,
  `specs/frontier-rust-decision-router/`, 1 linha em `Cargo.toml`,
  atualização do `Cargo.lock`). Sugerido: sanear a proveniência da sujeira
  e commitar como `[FR-001]` + tag `legacy-laya-t900-t912-freeze-2026-12-08`.
- Falha pré-existente não relacionada: `workflow-engine` journal lock test
  quebra no Windows (`/proc`, journal.rs:521); Linux CI é a referência.

## Decisão de cutover

`BLOCKED_WITH_IMPLEMENTED_CANDIDATE` (ver DECISION.json). Nada promovido,
nenhum serviço legado desativado, EXP1–EXP4 livres da API externa.
