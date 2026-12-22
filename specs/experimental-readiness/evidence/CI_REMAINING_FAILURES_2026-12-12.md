# Falhas remanescentes do CI — investigação de 2026-12-12 (VM .62)

Reprodução local dos três jobs vermelhos do workflow *Runtime security gates*.
Os logs do CI não são acessíveis sem permissão de administrador (403); a
investigação foi feita reproduzindo os comandos na VM .62.

## 1. Miri — causa raiz encontrada e corrigida

Comando reproduzido (nightly + miri, mesmos MIRIFLAGS do CI):
`cargo +nightly miri test -p orch-common -p policy-engine --locked` → exit 101.

**Não é falha de Miri.** O nightly atual descontinuou
`std::sync::atomic::Atomic::fetch_update` (renomeado para `try_update`) e, com
`-D warnings` do workspace, o uso vira erro de compilação em
`crates/dds-dataspace/src/cache.rs:194`.

Correção aplicada: `#[allow(deprecated)]` nos seis pontos que usam
`fetch_update` — `dds-dataspace/src/cache.rs` (`sub`, `remove_key`),
`llm-gateway/src/lib.rs` (`try_acquire`, `refill`) e
`agent/src/heartbeat.rs` (`record_completion`, `acquire_slot`) — com comentário
explicando que o stable do projeto ainda não expõe o nome novo. Neutro no stable.

Revalidação na VM .62: `MIRI1_EXIT=0` e `MIRI2_EXIT=0`; no stable,
`cargo fmt --all -- --check` = 0, clippy (`-D warnings`) de `agent`,
`llm-gateway` e `dds-dataspace` = 0, e os testes de `llm-gateway` e
`dds-dataspace` = 0.

## 2. ASan — mesma causa provável, não reproduzido

O job de ASan compila `dds-dataspace` e `mcp-gateway` com o mesmo nightly e
`-D warnings`, então o mesmo erro de deprecation o bloqueia. A reprodução
completa exige `clang`; o `apt-get install clang` falhou na .62 (lock do dpkg
com o `unattended-upgrades`).

## 3. cargo audit — 10 vulnerabilidades + 17 avisos

`cargo audit` (687 dependências) sai com 1. Com correção disponível:
`crypto-bigint` 0.7.5 (>=0.7.6), `curve25519-dalek` 5.0.0 (>=5.1.0),
`libsqlite3-sys` 0.30.1 (CVE de SQLite), `url` 2.5.8 (>=2.5.9),
`rustix` 1.1.4 (>=1.1.6), `tokio` 1.53.1 (>=1.53.3). Sem correção: `chrono`,
`ttf-parser`, `zbus_names`, `zvariant`, `zvariant_derive` (não mantidos) e
diversos crates yanked (`serde` 1.0.229, `pin-project-lite` 0.2.17, entre outros).

**Decisão do autor:** atualizar dependências exige reexecutar o gate completo.

## 4. Confirmação no CI (run `f1fb939`)

Com o `#[allow(deprecated)]` em `fetch_update`, os jobs **Miri pure Rust (2
modelos)** e **ASan real DDS loopback** ficaram **verdes** no CI. O workflow
`rust.yml` inteiro terminou em SUCCESS. A única falha restante do workflow de
segurança é `cargo audit`.
