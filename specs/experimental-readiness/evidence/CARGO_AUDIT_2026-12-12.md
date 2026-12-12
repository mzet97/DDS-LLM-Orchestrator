# cargo audit — 2026-12-12

Auditoria reproduzida na VM .62 com `cargo audit` (687 dependências).

| Estado | Vulnerabilidades | Avisos permitidos |
|---|---|---|
| Antes (lock de `1cb2173`) | **10** | 17 |
| Depois (lock final) | **1** | 12 |

## Dependências atualizadas

| Crate | De | Para | Advisory |
|---|---|---|---|
| tokio | 1.53.1 | 1.54.2 | RUSTSEC-2026-0386 |
| rustix | 1.1.4 | 1.1.6 | RUSTSEC-2026-0486 |
| crypto-bigint | 0.7.5 | 0.7.12 | RUSTSEC-2026-0387 |
| curve25519-dalek | 5.0.0 | 5.1.0 | RUSTSEC-2026-0620 |
| serde_json | 1.0.151 | 1.0.157 | RUSTSEC-2026-0649 / 0650 / 0659 |
| url | 2.5.8 | 2.5.9 | RUSTSEC-2026-0592 |
| p521 | 0.14.0 | 0.14.1 | RUSTSEC-2026-0662 |
| ecdsa | 0.17.0 | 0.17.1 | transitiva |
| elliptic-curve | 0.14.1 | 0.14.3 | transitiva |
| form_urlencoded | 1.2.2 | 1.2.3 | transitiva de `url` |
| russh | 0.63.3 | 0.65.4 | RUSTSEC-2026-0495 |
| rsa | 0.10.0-rc.18 | 0.10.0 | RUSTSEC-2023-0071 |
| pkcs1 | 0.8.0-rc.4 | 0.8.0 | transitiva de `rsa` |
| ssh-key | 0.7.0-rc.11 | 0.7.0-rc.12 | transitiva de `russh` |

## Vulnerabilidades restantes (não aplicadas)

| Crate | Versão | Correção exigida | Por que não foi aplicada |
|---|---|---|---|
| libsqlite3-sys | 0.30.1 | >= 0.39.0 | exige bump de `rusqlite` (hoje `0.32`), que é usado pelo **journal** do `workflow-engine` e pelo **ledger** do `openrouter` — código fail-closed central |

`russh` e `rsa` foram corrigidos em 2026-12-12 (bump para `russh` 0.65.4 e `rsa`
0.10.0), com duas adaptações de assinatura em testes do `studio-ssh` e do
`orchestrator-studio` (`auth_publickey` passou a receber `VerifiedPublicKey`).
As cinco seções afetadas (studio-ssh, orchestrator-studio default/dds,
studio-node default/dds) passaram na VM .62.

A única vulnerabilidade restante exige migrar `rusqlite` — o que toca o journal e o
ledger. Com o prazo do artigo, isso fica como **decisão do autor**.

## Avisos sem correção disponível

`chrono`, `ttf-parser`, `zbus_names`, `zvariant` e `zvariant_derive` estão
marcados como não mantidos; há também crates yanked (`serde` 1.0.229,
`pin-project-lite` 0.2.17, entre outros).
