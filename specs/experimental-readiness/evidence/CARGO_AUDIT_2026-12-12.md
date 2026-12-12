# cargo audit — 2026-12-12

Auditoria reproduzida na VM .62 com `cargo audit` (687 dependências).

| Estado | Vulnerabilidades | Avisos permitidos |
|---|---|---|
| Antes (lock de `1cb2173`) | **10** | 17 |
| Depois (lock final) | **3** | 12 |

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

## Vulnerabilidades restantes (não aplicadas)

| Crate | Versão | Correção exigida | Por que não foi aplicada |
|---|---|---|---|
| libsqlite3-sys | 0.30.1 | >= 0.39.0 | exige bump de `rusqlite` (salto de 9 versões menores) |
| rsa | 0.10.0-rc.18 | >= 0.10.0 | o crate pai fixa a versão rc |
| russh | 0.63.3 | >= 0.65.0 | salto maior, mexe na API usada pelo `studio-ssh` |

As três exigem mudança de contrato em dependências diretas; com o prazo do
artigo, optou-se por não arriscar o gate. **Decisão do autor.**

## Avisos sem correção disponível

`chrono`, `ttf-parser`, `zbus_names`, `zvariant` e `zvariant_derive` estão
marcados como não mantidos; há também crates yanked (`serde` 1.0.229,
`pin-project-lite` 0.2.17, entre outros).
