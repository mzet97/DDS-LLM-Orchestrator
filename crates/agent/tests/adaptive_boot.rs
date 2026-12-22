//! Boot do modo adaptativo do binário `agent` (`--adaptive`), com processo real.
//!
//! P2 (review de 2026-12-18): nenhum teste subia o agente com `--adaptive`.
//! Coberto aqui:
//! - o runtime adaptativo é O runtime (um `AgentDds` só) e o anunciante
//!   publica `Agent.Capabilities` no domínio adaptativo;
//! - um rótulo fora do catálogo derruba o processo NA LARGADA, com a causa —
//!   antes o anunciante morria em background e o agente subia sem nunca
//!   anunciar (o que bloqueia todo claim adaptativo).
//!
//! Rode com:
//! `CYCLONEDDS_STATIC=1 cargo test -p agent --features dds --test adaptive_boot -- --test-threads=1 --nocapture`
#![cfg(feature = "dds")]

use dds_dataspace::workflow_space::{
    dds_impl::DdsWorkflowSpace, WorkflowSpaceApi, WorkflowSpaceLimits,
};
use futures_util::StreamExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const DOMAIN_OK: u32 = 122;
const DOMAIN_ROTULO_INVALIDO: u32 = 123;
const AGENTE_OK: &str = "boot-adaptive-1";

fn adaptive_command(domain: u32, id: &str, caps: &str) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_agent"));
    cmd.args([
        "--dds-domain",
        &domain.to_string(),
        "--agent-id",
        id,
        "--engine",
        "mock",
        "--slots",
        "1",
        "--heartbeat-ms",
        "1000",
        "--adaptive",
        "--adaptive-capabilities",
        caps,
        "--adaptive-domain",
        &domain.to_string(),
        "--catalog-revision",
        "1",
    ]);
    cmd
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn adaptive_boot_publica_o_anuncio_no_dominio_adaptativo() {
    let space = std::sync::Arc::new(
        DdsWorkflowSpace::new(DOMAIN_OK, WorkflowSpaceLimits::default()).expect("observador sobe"),
    );
    let mut anuncios = space.subscribe_capabilities();
    let mut child = adaptive_command(DOMAIN_OK, AGENTE_OK, "rust_refactor,security_audit")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn do agente");

    let deadline = Instant::now() + Duration::from_secs(30);
    let mut visto = None;
    while Instant::now() < deadline {
        let restante = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(restante, anuncios.next()).await {
            Ok(Some(a)) if a.agent_id.to_string() == AGENTE_OK => {
                visto = Some((*a).clone());
                break;
            }
            // Amostra de outro publicador (replay de anúncios antigos).
            Ok(_) => continue,
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();

    let anuncio = visto.expect("o agente adaptativo nao anunciou em 30 s");
    let rotulos: Vec<String> = anuncio.capabilities.iter().map(|c| c.to_string()).collect();
    assert!(rotulos.iter().any(|c| c == "rust_refactor"), "{rotulos:?}");
    assert!(rotulos.iter().any(|c| c == "security_audit"), "{rotulos:?}");
    assert_eq!(anuncio.capability_catalog_revision, 1);
    assert!(anuncio.announcement_revision >= 1);
    assert!(anuncio.valid_until_ns > anuncio.created_at_ns);
}

/// Rótulo fora do catálogo: o processo NÃO sobe — e diz por quê. Antes o
/// erro morria com o handle do anunciante descartado e o agente ficava de pé,
/// sem anúncio, bloqueando todo claim adaptativo sem nenhum log de causa.
#[test]
fn adaptive_boot_rejeita_rotulo_fora_do_catalogo_na_largada() {
    let mut child = adaptive_command(DOMAIN_ROTULO_INVALIDO, "boot-adaptive-2", "gpt-5")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn do agente");
    let stderr = child.stderr.take().expect("stderr");
    let leitor = std::thread::spawn(move || {
        use std::io::Read;
        let mut s = String::new();
        let _ = std::io::BufReader::new(stderr).read_to_string(&mut s);
        s
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match child.try_wait().expect("try_wait") {
            Some(status) => {
                let saida = leitor.join().unwrap_or_default();
                assert!(
                    !status.success(),
                    "o agente saiu com sucesso com um rotulo invalido; stderr: {saida}"
                );
                assert!(saida.contains("fora do catálogo"), "stderr: {saida}");
                break;
            }
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                let saida = leitor.join().unwrap_or_default();
                panic!("o agente seguiu de pe com um rotulo invalido; stderr: {saida}");
            }
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}
