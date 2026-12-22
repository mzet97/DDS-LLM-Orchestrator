use super::*;
// As funções de filesystem moram em `crate::models::models_fs`; a view só
// usa o cache (`state.fs.get`), então o `use` explícito é para os testes.
use crate::models::{fs_info, fs_total_bytes};

#[test]
fn formatters_match_design() {
    assert_eq!(fmt_gb2(4_680_000_000), "4.68 GB");
    assert_eq!(fmt_gb2(0), "0.00 GB");
    assert_eq!(fmt_hhmmss(9), "00:00:09");
    assert_eq!(fmt_hhmmss(3723), "01:02:03");
    assert_eq!(short_sha("abcdef"), "abcdef");
    assert_eq!(
        short_sha("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
        "0123456789abcdef0123456789abcdef…"
    );
}

#[test]
fn host_and_fs_helpers_are_honest() {
    // Caminho inexistente nunca inventa filesystem.
    assert_eq!(
        fs_info(std::path::Path::new("/definitivamente/inexistente-3-7")),
        None
    );
    assert_eq!(
        fs_total_bytes(std::path::Path::new("/definitivamente/inexistente-3-7")),
        None
    );
    #[cfg(target_os = "linux")]
    {
        assert!(!hostname().is_empty(), "hostname real ou —");
        assert!(
            fs_total_bytes(std::path::Path::new("/tmp")).unwrap_or(0) > 0,
            "/tmp tem tamanho"
        );
    }
}

#[test]
fn short_sha_nao_panica_com_caractere_multibyte() {
    // P2 (review de 2026-12-18): o corte por byte entrava em pânico aqui.
    let longo = "é".repeat(40);
    let curto = short_sha(&longo);
    assert!(curto.ends_with('…'), "{curto}");
    assert_eq!(curto.trim_end_matches('…').chars().count(), 32);
    // Até 34 caracteres não há o que truncar (64 bytes de 32 "é" incluídos).
    assert_eq!(short_sha(&"é".repeat(32)), "é".repeat(32));
    assert_eq!(short_sha(&"é".repeat(34)), "é".repeat(34));
    // Hex ASCII: comportamento inalterado (32 caracteres + …).
    assert_eq!(short_sha(&"ab".repeat(20)), format!("{}…", "ab".repeat(16)));
}
