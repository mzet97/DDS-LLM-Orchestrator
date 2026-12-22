//! # dds-bench — CLI de benchmark
//!
//! Roda um cenário E1–E5/OP1–OP4 contra a malha DDS e grava JSONL.
//!
//! ## Uso
//! ```bash
//! CYCLONEDDS_STATIC=1 cargo run -p benchmarks --features dds -- \
//!   --scenario E4 --domain 0 --duration 60 --arm nfcm --out ./bench_out
//! ```
//!
//! ## Stream de status em closed-loop (`--tasks-reader`, P1-13)
//!
//! - `per-worker` (default, histórico): um `stream_tasks()` por worker. Cada
//!   um dos W readers recebe TODAS as amostras de tasks da corrida — o driver
//!   processa ~W × N amostras e põe W readers na malha. Mantido como default
//!   para não mudar o instrumento das campanhas já coletadas.
//! - `shared`: um `stream_tasks()` para a corrida, com demux por `task_id` —
//!   cada worker só recebe as amostras das próprias requests.
//!
//! O resumo imprime `amostras_status=` (quantas amostras de `Tasks` o driver
//! leu), que é a diferença direta entre os dois modos.
//!
//! Medido em 2026-12-19 (Windows, build debug, agente mock com 5 chunks de
//! 50 ms por task, `--scenario E2 --duration 12`, corridas de 40 s / 15 s):
//!
//! | workers | modo       | amostras de status | CPU do dds-bench | p50 (ms) | p99 (ms) |
//! |--------:|------------|-------------------:|-----------------:|---------:|---------:|
//! |      64 | per-worker |           1.179.648 |          25,4 s  |    312,2 |    340,0 |
//! |      64 | shared     |              26.622 |           3,2 s  |    311,8 |    317,0 |
//! |      16 | per-worker |              82.782 |           4,3 s  |    310,3 |    314,9 |
//! |      16 | shared     |               8.192 |           1,7 s  |    310,0 |    314,5 |
//!
//! Mesma vazão nos dois modos (2.048 e 752 tasks concluídas). Com 64 workers
//! o driver deixa de processar 44× mais amostras de status do que existem e
//! gasta 8× menos CPU. Evidência em
//! `specs/913-code-review-2026-12-18/evidence/p1-13-tasks-reader-modes.log`.

#[cfg(feature = "dds")]
mod app {
    use anyhow::{bail, Result};
    use benchmarks::{BenchmarkDriver, DriverConfig, E2Observe, E4Arrival, TasksReader};
    use std::path::PathBuf;
    use std::str::FromStr;

    /// Parse estrito de flag numérica (REQ/T-820-13): valor ausente ou
    /// inválido é ERRO — fallback silencioso invalida a comparação entre
    /// braços (ex.: `--duration abc` rodaria com a duração do cenário).
    fn parse_flag<T: FromStr>(args: &[String], i: usize, flag: &str) -> Result<T> {
        let raw = args
            .get(i + 1)
            .ok_or_else(|| anyhow::anyhow!("{flag} requer um valor"))?;
        raw.parse::<T>()
            .map_err(|_| anyhow::anyhow!("valor inválido para {flag}: '{raw}'"))
    }

    #[tokio::main]
    pub async fn main() -> Result<()> {
        tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| "info".into()),
            )
            .init();

        let mut scenario_id: Option<String> = None;
        let mut cfg = DriverConfig::default();
        let args: Vec<String> = std::env::args().collect();
        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--scenario" => {
                    scenario_id = Some(
                        args.get(i + 1)
                            .ok_or_else(|| anyhow::anyhow!("--scenario requer um valor"))?
                            .clone(),
                    );
                    i += 2;
                }
                "--domain" => {
                    cfg.domain = parse_flag(&args, i, "--domain")?;
                    i += 2;
                }
                "--duration" => {
                    cfg.duration_s = parse_flag(&args, i, "--duration")?;
                    i += 2;
                }
                "--seed" => {
                    cfg.seed = parse_flag(&args, i, "--seed")?;
                    i += 2;
                }
                "--out" => {
                    if let Some(v) = args.get(i + 1) {
                        cfg.out_dir = PathBuf::from(v);
                    }
                    i += 2;
                }
                "--model" => {
                    if let Some(v) = args.get(i + 1) {
                        cfg.model_name = v.clone();
                    }
                    i += 2;
                }
                "--arm" => {
                    if let Some(v) = args.get(i + 1) {
                        cfg.qos_arm = v.clone();
                    }
                    i += 2;
                }
                "--workers" => {
                    cfg.workers = parse_flag(&args, i, "--workers")?;
                    i += 2;
                }
                "--timeout-ms" => {
                    cfg.timeout_ms = parse_flag(&args, i, "--timeout-ms")?;
                    i += 2;
                }
                "--tasks-reader" => {
                    // Parse estrito: modo desconhecido é ERRO (mesma regra dos
                    // valores numéricos — um fallback silencioso mudaria o
                    // instrumento sem aviso).
                    let raw = args
                        .get(i + 1)
                        .ok_or_else(|| anyhow::anyhow!("--tasks-reader requer um valor"))?;
                    cfg.tasks_reader = TasksReader::parse(raw).ok_or_else(|| {
                        anyhow::anyhow!(
                            "valor inválido para --tasks-reader: '{raw}' (use per-worker ou shared)"
                        )
                    })?;
                    i += 2;
                }
                "--e2-observe" => {
                    let raw = args
                        .get(i + 1)
                        .ok_or_else(|| anyhow::anyhow!("--e2-observe requer um valor"))?;
                    cfg.e2_observe = E2Observe::parse(raw).ok_or_else(|| {
                        anyhow::anyhow!(
                            "valor inválido para --e2-observe: '{raw}' (use status ou stream)"
                        )
                    })?;
                    i += 2;
                }
                "--e4-arrival" => {
                    let raw = args
                        .get(i + 1)
                        .ok_or_else(|| anyhow::anyhow!("--e4-arrival requer um valor"))?;
                    cfg.e4_arrival = E4Arrival::parse(raw).ok_or_else(|| {
                        anyhow::anyhow!(
                            "valor inválido para --e4-arrival: '{raw}' (use serialized ou open)"
                        )
                    })?;
                    i += 2;
                }
                "--e4-max-inflight" => {
                    cfg.e4_max_inflight = parse_flag(&args, i, "--e4-max-inflight")?;
                    i += 2;
                }
                "--list" => {
                    for s in benchmarks::registry() {
                        println!("{:<4} {:<32} fonte: {}", s.id, s.name, s.source);
                    }
                    return Ok(());
                }
                other => bail!("flag desconhecida: {other} (use --list para cenários)"),
            }
        }

        let scenario_id = scenario_id.unwrap_or_else(|| "E4".into());
        let scenario = benchmarks::get_scenario(&scenario_id)
            .ok_or_else(|| anyhow::anyhow!("cenário desconhecido: {scenario_id}"))?
            .clone();

        tracing::info!(
            scenario = %scenario.id,
            name = %scenario.name,
            domain = cfg.domain,
            duration_s = cfg.duration_s,
            arm = %cfg.qos_arm,
            workers = cfg.workers,
            tasks_reader = cfg.tasks_reader.as_str(),
            e2_observe = cfg.e2_observe.as_str(),
            e4_arrival = cfg.e4_arrival.as_str(),
            e4_max_inflight = cfg.e4_max_inflight,
            "dds-bench iniciando"
        );

        let driver = BenchmarkDriver::new(cfg, scenario)?;
        let summary = driver.run().await?;

        let concurrency = if summary.concurrency_levels.is_empty() {
            String::new()
        } else {
            format!(" concurrency={:?}", summary.concurrency_levels)
        };
        println!(
            "submetidas={} ok={} erros={} timeouts={} stream_ended={} dds_erros={} recusadas={} canceladas={} amostras_status={} (read={} routed={} consumed={} no_sub={} box_full={} box_closed={}) client_pumps=(tasks={},outputs={}) qos_set_falhas={} open_drop={} em {:.1}s{} → {}",
            summary.submitted,
            summary.ok,
            summary.errors,
            summary.timeouts,
            summary.stream_ended,
            summary.dds_errors,
            summary.rejected,
            summary.cancelled,
            summary.status_samples,
            summary.status_samples_read,
            summary.status_samples_routed,
            summary.status_samples_consumed,
            summary.status_no_subscriber,
            summary.status_box_full,
            summary.status_box_closed,
            summary.client_internal_tasks_pumped,
            summary.client_internal_outputs_pumped,
            summary.qos_set_failures,
            summary.open_loop_dropped,
            summary.elapsed_s,
            concurrency,
            summary.out_file.display()
        );
        Ok(())
    }
}

#[cfg(feature = "dds")]
fn main() -> anyhow::Result<()> {
    app::main()
}

#[cfg(not(feature = "dds"))]
fn main() {
    eprintln!("dds-bench: build sem feature `dds` — nada a fazer (use --features dds)");
    eprintln!("cenários disponíveis no código: E1..E5, OP1..OP4");
}
