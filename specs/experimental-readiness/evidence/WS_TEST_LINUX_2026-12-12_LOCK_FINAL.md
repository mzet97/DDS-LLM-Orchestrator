# Gate do workspace com o lock final — 2026-12-12 (VM .62)

Validação do gate por crate (`bash tools/ws_test.sh`) depois das atualizações de
dependência que reduziram o `cargo audit` de 10 para 3 vulnerabilidades.

## Ambiente

```bash
export CARGO_TARGET_DIR=$HOME/.cache/tese-rust-target
export CARGO_PROFILE_TEST_DEBUG=0
export CARGO_PROFILE_DEV_DEBUG=0
bash tools/ws_test.sh        # CYCLONEDDS_STATIC=1 é aplicado pelo próprio gate
```

## Resultado

- **Run completo: 39 seções verdes, 0 `FALHOU`.**
- 7 seções foram classificadas como **bloqueio de ambiente** (disco a 100%):
  `spike-interop (dds)`, `studio-core (default)`, `studio-node (default)`,
  `studio-node (dds)`, `studio-ssh (default)`, `workflow-engine (default)`,
  `workflow-engine (dds)`.
- Após `cargo clean` (15,6 GiB liberados), as 7 foram reexecutadas
  isoladamente: **todas verdes** (`S1..S7 = 0`).

**Total: 46/46 seções verdes com o lock final.**

## Revalidação após o bump de `rusqlite` (0.41.1) e `russh` (0.65.4)

O gate foi repetido do zero (`cargo clean` + `ws_test.sh`) com o lock final:
**45 de 46 seções verdes** e **1 falha por instabilidade**:

- `dds-dataspace (dds)` → `backlog_a_stream_unico_reader_rapido` (alvo
  `llm_result_backlog`) falhou dentro do gate, que rodava com o rebuild completo
  concorrente.
- Repetido **3 vezes isoladamente** na mesma VM: **8 passed, 0 failed** em todas
  (25,25 s cada). O crate `dds-dataspace` não foi alterado nesta rodada e o
  `hashlink` atualizado pelo `rusqlite` não entra na sua árvore de dependências —
  ou seja, é **flakiness sob carga**, não regressão.

`cargo audit` no mesmo lock: **0 vulnerabilidades** (12 avisos permitidos).

## Observação de ambiente

A VM .62 tem 48 GB e o build completo do workspace (com `CARGO_TARGET_DIR`
próprio) consome ~15 GB; o disco já estava ocupado pelo modelo GGUF e pelo swap.
O gate completo coube apenas depois de `cargo clean` e com
`CARGO_PROFILE_DEV_DEBUG=0`. Para repetir em outra VM, reserve ~20 GB livres.
