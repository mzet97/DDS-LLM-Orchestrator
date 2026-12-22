//! Mede quanto `DataWriter::write` bloqueia sob backpressure (P1-3 do review de
//! 2026-12-18).
//!
//! Todo publish do `DataSpace` é `async fn` com a FFI síncrona do `dds_write`
//! feita inline na thread do worker tokio (nunca `spawn_blocking` — ver
//! `crates/dds-contract/tests/async_soundness.rs`). O comentário em
//! `dds-dataspace/src/lib.rs` afirmava que o write é "não-bloqueante na
//! prática"; este exemplo põe números nisso.
//!
//! Mede p50/p99/p99.9/máx do `write` nos dois writers do hot path:
//! - `TaskOutput` com `profiles::task_output` (sem ResourceLimits);
//! - `LLM.InferenceRequest` com `profiles::llm` (ResourceLimits 10, 1, 10).
//!
//! Cenários (argumento opcional; sem ele rodam os três primeiros em sequência):
//! - `sem-reader`      — nenhum reader na malha;
//! - `reader-parado`   — reader Reliable+TransientLocal no mesmo processo que
//!   nunca lê;
//! - `reader-cai`      — o reader é derrubado na metade das escritas;
//! - `reader-suspenso` — um reader em OUTRO processo, suspenso pelo lançador
//!   (modo `reader` abaixo, depois SIGSTOP/`psutil.suspend()`), que nunca
//!   confirma: é o backpressure real de um par parado.
//!
//! Cada linha usa `n` amostras de 100 B e `n/4` de 4 KB.
//!
//! Rode com:
//! `CYCLONEDDS_STATIC=1 cargo run -p dds-dataspace --features dds --example write_backpressure_profile -- writer <domínio> <n> [cenário]`
//! `CYCLONEDDS_STATIC=1 cargo run -p dds-dataspace --features dds --example write_backpressure_profile -- reader <domínio> <segundos>`

use cyclonedds::{DataReader, DataWriter, DomainParticipant, Publisher, Subscriber, Topic};
use dds_contract::generated::dds_llm_orchestrator::TaskOutput;
use dds_contract::generated::orchestrator::LLMInferenceRequest;
use dds_contract::topics;
use dds_dataspace::qos::profiles;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DEFAULT_DOMAIN: u32 = 114;
const SCENARIOS: [&str; 4] = [
    "sem-reader",
    "reader-parado",
    "reader-cai",
    "reader-suspenso",
];

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}

fn err(e: cyclonedds::DdsError) -> anyhow::Error {
    anyhow::anyhow!("{e}")
}

/// Readers dos dois tópicos num participant próprio, com o QoS espelhado do
/// writer — e que nunca fazem `take`.
struct Readers {
    _dp: DomainParticipant,
    _sub: Subscriber,
    _out_topic: Topic<TaskOutput>,
    _req_topic: Topic<LLMInferenceRequest>,
    _out: DataReader<TaskOutput>,
    _req: DataReader<LLMInferenceRequest>,
}

fn spawn_readers(domain: u32) -> anyhow::Result<Readers> {
    let dp = DomainParticipant::new(domain).map_err(err)?;
    let sub = Subscriber::new(&dp).map_err(err)?;
    let qos_out = profiles::task_output(None).map_err(err)?;
    let qos_req = profiles::llm().map_err(err)?;
    let out_topic =
        Topic::<TaskOutput>::with_qos(&dp, topics::TASK_OUTPUT, Some(&qos_out)).map_err(err)?;
    let req_topic =
        Topic::<LLMInferenceRequest>::with_qos(&dp, topics::LLM_REQUEST, Some(&qos_req))
            .map_err(err)?;
    let out = DataReader::<TaskOutput>::with_qos(&sub, &out_topic, Some(&qos_out)).map_err(err)?;
    let req = DataReader::<LLMInferenceRequest>::with_qos(&sub, &req_topic, Some(&qos_req))
        .map_err(err)?;
    Ok(Readers {
        _dp: dp,
        _sub: sub,
        _out_topic: out_topic,
        _req_topic: req_topic,
        _out: out,
        _req: req,
    })
}

struct Stats {
    lat_ns: Vec<u64>,
    errors: usize,
    first_error: Option<String>,
}

fn percentile(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

/// Escreve `n` amostras cronometrando cada `write`; `drop_reader_at` derruba
/// os readers depois da escrita de índice dado (cenário `reader-cai`).
fn run<T: cyclonedds::DdsType>(
    writer: &DataWriter<T>,
    n: usize,
    mut make: impl FnMut(usize) -> T,
    readers: &mut Option<Readers>,
    drop_reader_at: Option<usize>,
) -> Stats {
    let mut stats = Stats {
        lat_ns: Vec::with_capacity(n),
        errors: 0,
        first_error: None,
    };
    for i in 0..n {
        if drop_reader_at == Some(i) {
            *readers = None;
        }
        let sample = make(i);
        let started = Instant::now();
        match writer.write(&sample) {
            Ok(()) => stats.lat_ns.push(started.elapsed().as_nanos() as u64),
            Err(e) => {
                stats.errors += 1;
                if stats.first_error.is_none() {
                    stats.first_error = Some(e.to_string());
                }
            }
        }
    }
    stats.lat_ns.sort_unstable();
    stats
}

fn report(topic: &str, scenario: &str, bytes: usize, stats: &Stats) {
    let us = |p: f64| percentile(&stats.lat_ns, p) as f64 / 1000.0;
    println!(
        "P1-3 topic={topic} cenario={scenario} bytes={bytes} n={} p50_us={:.1} p99_us={:.1} \
         p999_us={:.1} max_us={:.1} erros={} primeiro_erro={:?}",
        stats.lat_ns.len(),
        us(0.50),
        us(0.99),
        us(0.999),
        stats
            .lat_ns
            .last()
            .map(|v| *v as f64 / 1000.0)
            .unwrap_or(0.0),
        stats.errors,
        stats.first_error.as_deref().unwrap_or("-"),
    );
}

fn writer_main(domain: u32, n: usize, only: Option<&str>) -> anyhow::Result<()> {
    let scenarios: Vec<&str> = match only {
        Some(s) if SCENARIOS.contains(&s) => vec![s],
        Some(s) => anyhow::bail!("cenário desconhecido: {s} (use um de {SCENARIOS:?})"),
        None => SCENARIOS[..3].to_vec(),
    };

    let dp = DomainParticipant::new(domain).map_err(err)?;
    let publisher = Publisher::new(&dp).map_err(err)?;
    // O writer de outputs com a força de agente, como no `WriterPool` real.
    let qos_out =
        profiles::task_output(Some(dds_dataspace::DataSpace::STRENGTH_AGENT)).map_err(err)?;
    let qos_req = profiles::llm().map_err(err)?;
    let out_topic =
        Topic::<TaskOutput>::with_qos(&dp, topics::TASK_OUTPUT, Some(&qos_out)).map_err(err)?;
    let req_topic =
        Topic::<LLMInferenceRequest>::with_qos(&dp, topics::LLM_REQUEST, Some(&qos_req))
            .map_err(err)?;
    let out_writer =
        DataWriter::<TaskOutput>::with_qos(&publisher, &out_topic, Some(&qos_out)).map_err(err)?;
    let req_writer =
        DataWriter::<LLMInferenceRequest>::with_qos(&publisher, &req_topic, Some(&qos_req))
            .map_err(err)?;

    println!(
        "# P1-3 write_backpressure_profile dominio={domain} n={n} \
         (p50/p99/p99.9/max em microssegundos de DataWriter::write)"
    );
    for scenario in scenarios {
        let mut readers = match scenario {
            "reader-parado" | "reader-cai" => Some(spawn_readers(domain)?),
            _ => None, // `reader-suspenso` fica em outro processo (o lançador)
        };
        if readers.is_some() || scenario == "reader-suspenso" {
            // Descoberta antes da primeira escrita cronometrada.
            std::thread::sleep(Duration::from_millis(800));
        }
        for bytes in [100usize, 4096usize] {
            let count = if bytes == 100 { n } else { n / 4 };
            let content = "x".repeat(bytes);
            let drop_at = (scenario == "reader-cai").then_some(count / 2);

            let stats = run(
                &out_writer,
                count,
                |i| TaskOutput {
                    task_id: "bp-task".into(),
                    seq_num: i as u32,
                    content: content.clone(),
                    is_final: false,
                    finish_reason: 0,
                    agent_id: "bp-agent".into(),
                    token_count: i as u32,
                    emitted_at_ns: now_ns(),
                },
                &mut readers,
                drop_at,
            );
            report("TaskOutput", scenario, bytes, &stats);
            std::thread::sleep(Duration::from_millis(200));

            let stats = run(
                &req_writer,
                count,
                |i| LLMInferenceRequest {
                    request_id: format!("bp-{i}"),
                    task_id: "bp-task".into(),
                    agent_id: "bp-agent".into(),
                    model_name: "bp-model".into(),
                    messages_json: content.clone(),
                    temperature: 0.7,
                    max_tokens: 16,
                    stream: true,
                    security_level: 0,
                    provider_constraint: "ANY".into(),
                    created_at_ns: now_ns(),
                },
                &mut readers,
                drop_at,
            );
            report("LLM.InferenceRequest", scenario, bytes, &stats);
            std::thread::sleep(Duration::from_millis(200));
        }
        drop(readers);
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

fn reader_main(domain: u32, secs: u64) -> anyhow::Result<()> {
    let _readers = spawn_readers(domain)?;
    // Marcador para o lançador: a partir daqui o par está na malha.
    println!("READER_READY");
    std::thread::sleep(Duration::from_secs(secs));
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_else(|| "writer".to_string());
    let domain: u32 = args
        .next()
        .and_then(|a| a.parse().ok())
        .unwrap_or(DEFAULT_DOMAIN);
    match mode.as_str() {
        "writer" => {
            let n: usize = args.next().and_then(|a| a.parse().ok()).unwrap_or(20_000);
            writer_main(domain, n, args.next().as_deref())
        }
        "reader" => {
            let secs: u64 = args.next().and_then(|a| a.parse().ok()).unwrap_or(60);
            reader_main(domain, secs)
        }
        other => anyhow::bail!("modo desconhecido: {other} (use writer|reader)"),
    }
}
