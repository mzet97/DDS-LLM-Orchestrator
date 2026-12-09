# SECURITY_REQUIREMENTS

## 1. Auditoria exigida (REQ-SEC-001)

- Exposição de segredos (chave só por ambiente/`.env`; nunca em argv, log,
  prompt ou commit).
- Validação TLS.
- Autorização de chamadas pagas (dupla chave: `--allow-paid-api` + teto, e
  `live_requests_enabled` no catálogo).
- Consistência do ledger (invariante e reconciliação).
- Concorrência, resource exhaustion, locks, persistência e corrupção de estado.
- Dependências vulneráveis (`cargo audit`/`cargo deny`).
- CI.
- Licenças.

## 2. O que já está verificado

| Item | Estado | Evidência |
|---|---|---|
| Chave fora de argv/log | atendido | `README_CLOUD_ONLY.md`, `vm_push_env.py` (SFTP 0600) |
| Dupla chave de opt-in | atendido | `openrouter/src/client.rs:383` |
| `allow_model_fallback = false` | atendido | catálogo |
| `deny.toml` com ignores justificados | atendido | `deny.toml` |
| `security.yml` | **falha** | `.github/workflows/security.yml` |

## 3. CI — situação e decisão pendente

`scripts/ci/check-security-workflows.sh` **exige** no `security.yml`:
`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets
--all-features --locked -- -D warnings`, `cargo test --workspace --all-features
--locked`, `cargo audit`, `cargo deny check`, jobs DDS reais, Miri e ASan, e
proíbe `continue-on-error`.

Os gates por crate (`tools/ws_test.sh`/`ws_clippy.sh`) existem porque
`--workspace` unifica features e quebra os testes do space v2. Conflito real:
ou se corrige a raiz para que `--workspace --all-features` passe, ou se propõe
emenda da política de workflow **com aprovação do autor**.

**Não** ignorar vulnerabilidades para ter CI verde; **não** remover testes.

## 4. Proibições

Sem operações destrutivas; sem force-push; sem alterar arquivos de configuração
pessoal ou credenciais; sem instalar software sem autorização.
