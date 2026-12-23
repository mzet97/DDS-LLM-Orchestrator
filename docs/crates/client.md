# `client` — cliente DDS, `submit-daemon` persistente e drivers

> Crate: `src/rust/crates/client/` · Lib + 4 binários (`submit-one`, `submit-daemon`, `wf-run`, `e2e-bench`, exigem `--features dds`).

## Propósito

Submeter tasks e coletar resultados com **UM participante DDS servindo N tasks assíncronas** via roteamento direto `DashMap` por `task_id` (Fase 916 — elimina broadcast global O(N) e resolve o deadlock de ~20 clientes do Python). Inclui o daemon persistente `submit-daemon` (submissão `< 1 ms` sem custo de criação de participante por processo) e a montagem canônica de mensagens A→B→C.

## Binários

| Binário | Uso |
|---|---|
| `submit-daemon` | Daemon DDS persistente com participante pré-aquecido (TCP/JSON local) — usado por `EXT1`/`EXT2`/`EXT3`/`EXT4` para eliminar cold-start RTPS |
| `submit-one` | `<domain> <model> <messages_json> [--timeout-ms N] [--max-tokens N] [--temperature F] [--stream]` → JSON com `content/latency_ms/ttfc_ms/tokens` |
| `wf-run` | Driver de benchmark (`seq_chain_v1`, `fork_join_v1`, `fork_join_serial_v1`) com prompts congelados |
| `e2e-bench` | `<domain> <n> [--concurrent]` → `RESULT_JSON {...}` (p50/p95/p99) |

```bash
cd src/rust
CYCLONEDDS_STATIC=1 cargo run --release -p client --features dds --bin submit-daemon -- --dds-domain 170
CYCLONEDDS_STATIC=1 cargo run --release -p client --features dds --bin submit-one -- 170 \
  "deepseek/deepseek-v4.1-flash-1017" '[{"role":"user","content":"oi"}]'
```

> **Nota:** `workflow-engine` também expõe um binário `wf-run` (workflows DAG). Use sempre `cargo run -p <crate> --bin wf-run` para evitar ambiguidade.

## API Pública (lib)

- `DdsClient::{new, create_task, submit_http}`, `ClientConfig` (domínio padrão 0, timeout 120 s, `event_channel_capacity` padrão 4096), `ClientError`, `TaskResult`, `seq_gap` (validação de contiguidade `seq_num`).
- `wf_assembly::{build_messages, load_prompt, SEQ_PROMPTS, ANALYSIS, REVIEW, CORRECTNESS, SECURITY}` — prompts congelados byte-idênticos entre MAF, LangGraph e DDS (validados 45/45 em EXT0).
- Com `dds`: `dds_impl::DdsClientDds::{new, dataspace, submit, submit_stream}` — roteamento por `task_id` em `DashMap`, validação de `is_final` + contiguidade de chunks (`IncompleteStream`) antes de retornar sucesso.

## Testes

```bash
cargo test -p client
CYCLONEDDS_STATIC=1 cargo test -p client --features dds -- --test-threads=1
```

## Limites

- `submit_http` é unidirecional (retorna `task_id` sem aguardar conclusão).
- `DdsClientDds` exige runtime Tokio ativo; DDS Security é opt-in.
