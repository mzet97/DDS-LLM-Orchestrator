# `agent` — worker de claim HRW Fast-Confirm e inferência

> Crate: `src/rust/crates/agent/` · Binário `agent` (`agent.exe`) ·
> Substitui `src/orchestrator/agent/` (~2k LOC Python).

## Propósito

Worker data-centric que reivindica tasks `PENDING` diretamente do tópico `Tasks` via **Rendezvous HRW Fast-Confirm** + arbitragem `Ownership::Exclusive`, executa inferência no `Engine` configurado (`dds-gateway`, `cloud`, `dds`, `http`, `mock`) e publica chunks em `TaskOutput` + estados terminais (`DONE`/`FAILED`).

## Como rodar

```bash
cd src/rust
export CARGO_TARGET_DIR="$HOME/.cache/tese-rust-target"
export CYCLONEDDS_STATIC=1

# Modo produção cloud M1 (via llm-gateway DDS)
cargo run --release -p agent --features dds -- \
  --agent-id agent-rust-01 --engine dds-gateway --slots 8 --dds-domain 170

# Modo benchmark/validação sem custo cloud
cargo run --release -p agent --features dds -- \
  --agent-id agent-mock-01 --engine mock --slots 8 --dds-domain 170

# Modo standalone sem DDS (1 task mock local)
cargo run -p agent
```

Flags principais: `--agent-id`, `--dds-domain`, `--dds-secure` (+ `--dds-security-dir`), `--slots` (default 8), `--model`, `--specialization <text|vision|embedding|transcription>`, `--engine <dds-gateway|cloud|dds|http|mock>`, `--llama-url`, `--target-agent-prefix`, `--provider-constraint <local-only|cloud-only>`, `--adaptive` (modo `workflow-engine`/`frontier-runtime`).
Env: `AGENT_CONFIRM_DELAY_MS`, `RUST_LOG`, `CYCLONEDDS_STATIC=1`.

## Ciclo de Claim HRW Fast-Confirm e Execução (Fases 914–916)

1. **Ingestão:** drena `stream_tasks` → canal bounded `4×slots` (mín 16).
2. **Elegibilidade (`is_eligible`):** `status == PENDING` + idade dentro da janela + especialização (`can_serve`) + prefixo `target_agent`.
3. **Rendezvous HRW Fast-Confirm:** calcula o dono primário via Rendezvous Hashing determinístico sobre os pares vivos em `AgentRegistry`:
   - **Dono primário:** confirma em `0 ms` (elimina a espera fixa de 50 ms no caso sem contenção);
   - **Backups:** aplicam atraso escalonado para assumir instantaneamente em caso de queda (`kill -9`) do primário;
   - **Revalidação no mesh (`read_task_mesh`):** lê o estado arbitrado por `Ownership::Exclusive` antes e depois do claim, garantindo **0 / 17.118 execuções duplicadas** (EXT-C) e **20,98 ms** de failover sob `kill -9` (EXT4).
4. **Execução (`process_and_publish`):** `ASSIGNED → RUNNING`; `request_id = {task}#{retry}`; chunks via `WriterPool`; final via `submit_with_ack`; `DONE` somente após ack (RUST-PROTO-005); timestamps locais `t_agent_queue_ns` e `t_inference_ns`; `FAILED` preservando ownership.
5. **Heartbeat:** publica `AgentRegistry` (`--heartbeat-ms`, padrão 5 s; `AgentDds::run_until` também garante anúncio inicial de presença).

## Engines Suportadas

| Engine | Papel |
|---|---|
| `dds-gateway` | Envia `LLM.InferenceRequest` sobre DDS para o `llm-gateway` (egress OpenRouter M1 com governança fail-closed e ledger SQLite) — **padrão recomendado** |
| `cloud` | Integração direta de inferência cloud via catálogo M1 |
| `dds` | Ponte DDS direta para `llama-server` C++ local (`ServerStatus` / `LLM.InferenceResult`) |
| `http` | Endpoint HTTP loopback OpenAI-compatível (sem credenciais/redirect) |
| `mock` | Respondedor determinístico em memória para testes e benchmarks (`EXT0`/`EXT1`/`EXT3`/`EXT4`) |

## Testes

```bash
cargo test -p agent
CYCLONEDDS_STATIC=1 cargo test -p agent --features dds -- --test-threads=1
```

## Limites

- Sem `--dds-secure`, o barramento DDS roda sem criptografia/autenticação X.509.
- `HttpEngine` é restrito a loopback e não faz streaming SSE.
- Semântica global continua *at-least-once* sob partições de rede severas.
