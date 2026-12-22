# CI_SECURITY_REPORT — M6

Data: 2026-12-09. Escopo: tornar o `security.yml` consistente com os gates
canônicos do projeto, sem remover verificações e sem afrouxar a política.

## 1. Situação anterior

O `security.yml` estava vermelho em todos os runs observados
(`PROBLEMAS_REAIS.md`, `REMAINING_BLOCKERS.md` item 7,
`frontier-dag-luna/CLOUD_MIGRATION_GATES.json`). A política de workflow
(`scripts/ci/check-security-workflows.sh`) exigia, no job `quality`:

- `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`
- `cargo test --workspace --all-features --locked`

Esses comandos **unificam features entre pacotes** (um crate que liga
`dds-contract/dds` força o tipo gerado nos demais) e quebram os testes
escritos para o mock — razão pela qual os gates canônicos do projeto são
por crate (`tools/ws_clippy.sh`, `tools/ws_test.sh`), nas três configurações
`default` / `dds` / `research-openai`.

## 2. Decisão aplicada

O SDD §27 autoriza substituir `--workspace --all-features` por uma matriz
de configurações válidas. O job `quality` passou a executar
`bash tools/ws_clippy.sh` e `bash tools/ws_test.sh`, e o
`check-security-workflows.sh` foi atualizado para exigir exatamente esses
dois comandos (os 24 padrões exigidos continuam sendo verificados; nenhum
gate foi removido).

`libssl-dev` foi adicionado às dependências de build do job `quality` por
precaução; **a necessidade não foi confirmada** — o `Cargo.lock` não contém
`openssl-sys` (verificado em 2026-12-09).

## 3. Verificação executada (neste host)

| Verificação | Resultado |
|---|---|
| `python specs/experimental-readiness/tools/check_workflow_policy.py --self-test` | 24 padrões exigidos, `politica: OK`, 5/5 controles negativos detectados |
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy -p openrouter --all-targets -- -D warnings` | exit 0 |
| `cargo test -p openrouter --lib` | 41 passed, 0 failed |
| `cargo test -p workflow-engine --features dds --test parity_request` | 1 passed |
| `python -m unittest tests.test_openrouter_provider tests.test_request_parity` | 23 testes, OK |

O verificador Python existe porque **este host não tem Git Bash para `Z:`**:
`scripts/ci/check-security-workflows.sh` não pode ser executado aqui. Ele
reproduz a semântica do script (incluindo `grep -E` por linha, via
`re.MULTILINE`) e tem controles negativos para: remoção de `permissions`,
action com referência mutável, `continue-on-error: true`, cache sem
`cache-targets: false` e remoção de `bash tools/ws_test.sh`.

## 4. O que NÃO foi verificado

- **Nenhuma execução real do CI.** O efeito da mudança só é confirmado em um
  run do GitHub Actions.
- A falha de unificação de features **não foi reproduzida localmente**: no
  Windows, `cargo test --workspace --all-features --locked` para antes, em
  `aws-lc-sys`/NASM (bloqueio de ambiente), de modo que a causa raiz
  descrita em `PROBLEMAS_REAIS.md` permanece a explicação documentada, não
  uma reprodução neste host.
- O job `dependencies` (`cargo audit` / `cargo deny check`) **não foi
  tocado**. Se a causa real do vermelho for a auditoria de dependências,
  o workflow continuará vermelho — e isso deve ser tratado como achado, não
  como ruído.
- `ws_test.sh` e `ws_clippy.sh` saem com 2 quando há bloqueio de ambiente;
  no runner Linux (cmake + clang presentes) esse caso não é esperado, mas
  também não foi verificado.

## 5. Gates

- **FIX21 (CI consistente): BLOCKED** — mudança aplicada e política validada
  localmente; falta o run real do CI.
- **FIX22 (segurança validada): BLOCKED** — política de workflow validada
  pelo verificador equivalente; permanecem abertos os itens de M6 (lock do
  journal no Windows, timeouts distintos, telemetria sem writers no
  caminho cloud).
