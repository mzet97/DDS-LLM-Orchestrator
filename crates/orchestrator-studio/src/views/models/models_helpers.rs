//! Parte de `views::models` (extraída para manter os arquivos revisáveis).

use super::*;

pub(super) fn caption(text: &str) -> egui::RichText {
    egui::RichText::new(text)
        .small()
        .strong()
        .color(theme::ON_SURFACE_VARIANT)
}

/// SHA truncado para a tabela (32 hex + …; completo no hover).
pub(super) fn short_sha(sha: &str) -> String {
    // P2 (review de 2026-12-18): o corte era por BYTE (`&sha[..32]`) — com
    // qualquer caractere multibyte antes do byte 32, entrava em pânico.
    // Corta na fronteira do 32º CARACTERE; em hex ASCII fica idêntico.
    if sha.chars().count() <= 34 {
        return String::from(sha);
    }
    let cut = sha.char_indices().nth(32).map_or(sha.len(), |(at, _)| at);
    format!("{}…", &sha[..cut])
}

/// GiB com 2 casas ("4.68 GB" do mockup usa GB decimal — aqui GB=1e9).
pub(super) fn fmt_gb2(bytes: u64) -> String {
    format!("{:.2} GB", bytes as f64 / 1_000_000_000.0)
}

/// Segundos → HH:MM:SS (ETA do mockup).
pub(super) fn fmt_hhmmss(secs: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3600,
        (secs / 60) % 60,
        secs % 60
    )
}

/// Hostname da máquina (chip STORAGE-HOST); "—" se indisponível.
pub(super) fn hostname() -> String {
    #[cfg(target_os = "linux")]
    {
        let mut buf = [0 as libc::c_char; 256];
        // SAFETY: gethostname escreve no máximo o tamanho dado; NUL garantido.
        let ok = unsafe { libc::gethostname(buf.as_mut_ptr(), buf.len()) == 0 };
        if ok {
            // SAFETY: buf é NUL-terminado pelo gethostname em sucesso.
            let cstr = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) };
            if let Ok(name) = cstr.to_str() {
                if !name.is_empty() {
                    return String::from(name);
                }
            }
        }
        String::from("—")
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| String::from("—"))
    }
}
