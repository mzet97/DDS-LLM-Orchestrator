# cargo audit — 2026-12-12

Auditoria reproduzida na VM .62 com `cargo audit` (687 dependências).

| Estado | Vulnerabilidades | Avisos permitidos |
|---|---|---|
| Antes (lock de `1cb2173`) | **10** | 17 |
| Depois (lock final) | **0** | 12 |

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
| rusqlite | 0.32.1 | 0.41.1 | traz `libsqlite3-sys` >= 0.39 |
| libsqlite3-sys | 0.30.1 | 0.39.1 | RUSTSEC-2026-0459 |
| hashlink | 0.9.1 | 0.12.3 | transitiva |

## Vulnerabilidades restantes

**Nenhuma.** O último advisory (`libsqlite3-sys` 0.30.1, RUSTSEC-2026-0459) foi
corrigido migrando `rusqlite` de 0.32 para 0.41.1, que traz `libsqlite3-sys`
0.39.1. A única adaptação de código foi em `crates/studio-node/src/storage.rs`
(`usize` deixou de implementar `ToSql`; o valor passou a ser gravado como `i64`).
`cargo check` e os testes de `workflow-engine`, `openrouter` e `studio-node`
passaram na VM .62 — o journal e o ledger, que usam `rusqlite`, não precisaram de
mudança.

## Histórico da remediação

1. `cargo update` de `tokio`, `rustix`, `crypto-bigint`, `curve25519-dalek`,
   `serde_json`, `url`, `p521`, `ecdsa`, `elliptic-curve` e `form_urlencoded`
   (10 → 3 vulnerabilidades).
2. `russh` 0.63.3 → 0.65.4 e `rsa` 0.10.0-rc.18 → 0.10.0 (3 → 1), com duas
   adaptações de assinatura em testes do `studio-ssh` e do
   `orchestrator-studio` (`auth_publickey` passou a receber `VerifiedPublicKey`).
   As cinco seções afetadas (studio-ssh, orchestrator-studio default/dds,
   studio-node default/dds) passaram na VM .62.
3. `rusqlite` 0.32.1 → 0.41.1 (1 → 0), com uma adaptação em
   `crates/studio-node/src/storage.rs` (`usize` deixou de implementar `ToSql`;
   o valor passou a ser gravado como `i64`). `workflow-engine` (journal) e
   `openrouter` (ledger) passaram **sem alteração de código**.

## `cargo deny check` (job `dependencies` do CI)

Com o `cargo audit` em zero, o passo `cargo deny check` — que antes era **pulado**
porque o audit falhava primeiro — passou a rodar e acusou dois pontos de
configuração, corrigidos no mesmo dia:

- **licença**: `webpki-roots` 1.0.12 usa `CDLA-Permissive-2.0` (permissiva; raízes
  TLS embutidas) — adicionada à lista `allow` do `deny.toml`;
- **advisory**: `chrono` 0.4.45 marcado como *unmaintained* (RUSTSEC-2026-0543),
  usado em timestamps de telemetria e do journal — ignorado com justificativa,
  no mesmo padrão dos demais *unmaintained* já registrados.

Verificado na VM .62 com `cargo deny` 0.20.2 e o `deny.toml` sincronizado:
**advisories ok, bans ok, licenses ok, sources ok**. No CI do commit `83f63e8`,
`Run cargo audit` e `Run cargo deny check` terminaram em **success**.

## Avisos sem correção disponível

`chrono`, `ttf-parser`, `zbus_names`, `zvariant` e `zvariant_derive` estão
marcados como não mantidos; há também crates yanked (`serde` 1.0.229,
`pin-project-lite` 0.2.17, entre outros).
