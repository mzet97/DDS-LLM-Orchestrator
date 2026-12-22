//! Parte de `models` (extraída para manter os arquivos revisáveis): dados do
//! filesystem do diretório de modelos e o cache deles.

use super::*;

/// Tempo de vida da sondagem do filesystem (P2 do review de 2026-12-18).
pub(crate) const FS_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(1);

/// Filesystem do caminho ("ext4 · rw,noatime"); `None` se ilegível.
/// Tipo vem do `statfs` (magia), flags do `statvfs` (o `statfs` da libc
/// não expõe `f_flags` no x86_64).
pub(crate) fn fs_info(path: &Path) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let cpath = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
        // SAFETY: statfs preenche a struct zerada; caminho NUL válido.
        if unsafe { libc::statfs(cpath.as_ptr(), &mut stat) } != 0 {
            return None;
        }
        let fstype = match stat.f_type as u64 as u32 {
            0xEF53 => "ext4",
            0x01021994 => "tmpfs",
            0x9123683E => "btrfs",
            0x58465342 => "xfs",
            0x794C7630 => "overlayfs",
            0x6969 => "nfs",
            0xFF534D42 => "smb",
            0xFE534D42 => "smb2",
            0x65735546 => "fuse",
            _ => "fs",
        };
        let mut vfs: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: idem; flags de montagem (ST_RDONLY/ST_NOATIME).
        if unsafe { libc::statvfs(cpath.as_ptr(), &mut vfs) } != 0 {
            return Some(String::from(fstype));
        }
        let flags = vfs.f_flag;
        let rw = if flags & libc::ST_RDONLY != 0 {
            "ro"
        } else {
            "rw"
        };
        let noatime = if flags & libc::ST_NOATIME != 0 {
            ",noatime"
        } else {
            ""
        };
        Some(format!("{fstype} · {rw}{noatime}"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        None
    }
}

/// Bytes totais do filesystem do caminho (`None` se ilegível).
pub(crate) fn fs_total_bytes(path: &Path) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let cpath = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
        // SAFETY: idem fs_info.
        if unsafe { libc::statfs(cpath.as_ptr(), &mut stat) } != 0 {
            return None;
        }
        let block = if stat.f_frsize > 0 {
            stat.f_frsize as u64
        } else {
            stat.f_bsize as u64
        };
        Some(stat.f_blocks as u64 * block)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        None
    }
}

/// Resultado de uma sondagem: (diretório sondado, `fs_info`, `fs_total_bytes`).
type FsProbe = (String, Option<String>, Option<u64>);

/// Dados do filesystem do diretório de modelos, com cache de 1 s.
///
/// P2 (review de 2026-12-18): `statfs` + `statvfs` rodavam A CADA FRAME na
/// thread da UI — no cabeçalho do diretório e de novo nos cards. Em disco
/// local são microssegundos; em FS de rede (SMB/NFS) cada chamada pode
/// bloquear por milissegundos, o bastante para perder frames. Agora a
/// sondagem roda numa thread de fundo no máximo 1×/s ([`FS_CACHE_TTL`]) e o
/// frame só lê o cache — nunca espera o syscall.
#[derive(Debug, Default)]
pub(crate) struct FsCache {
    /// Diretório para o qual `info`/`total` valem.
    dir: PathBuf,
    info: Option<String>,
    total: Option<u64>,
    last_probe: Option<std::time::Instant>,
    /// Sonda em voo; `None` quando não há.
    pending: Option<mpsc::Receiver<FsProbe>>,
}

impl FsCache {
    /// `(fs_info, fs_total_bytes)` do diretório, lidos do cache.
    ///
    /// Renova em segundo plano quando o diretório mudou ou a última sonda
    /// fez 1 s. Diretório mudou ⇒ `(None, None)` até a sonda nova voltar
    /// (nunca mostra o filesystem do diretório antigo), e a sonda nova é
    /// disparada na mesma chamada — o TTL limita a taxa por diretório, não a
    /// reação a uma troca.
    pub(crate) fn get(&mut self, dir: &Path) -> (Option<String>, Option<u64>) {
        self.collect();
        if self.dir != dir {
            self.dir = dir.to_path_buf();
            self.info = None;
            self.total = None;
            self.last_probe = None;
        }
        let due = self
            .last_probe
            .is_none_or(|at| at.elapsed() >= FS_CACHE_TTL);
        if self.pending.is_none() && due && !dir.as_os_str().is_empty() {
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            let probed_dir = dir.to_path_buf();
            std::thread::spawn(move || {
                let probed = probed_dir.display().to_string();
                let _ = tx.send((probed, fs_info(&probed_dir), fs_total_bytes(&probed_dir)));
            });
        }
        (self.info.clone(), self.total)
    }

    /// Aproveita o resultado de uma sonda que já voltou (não bloqueia).
    fn collect(&mut self) {
        let Some(rx) = &self.pending else {
            return;
        };
        match rx.try_recv() {
            // Sonda de um diretório que já mudou é descartada SEM carimbar
            // `last_probe`: quem a descartou foi uma troca, que zerou o
            // carimbo — assim a sonda do diretório novo sai já na sequência.
            Ok((probed, info, total)) => {
                self.pending = None;
                if self.dir == Path::new(&probed) {
                    self.last_probe = Some(std::time::Instant::now());
                    self.info = info;
                    self.total = total;
                }
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
                self.last_probe = Some(std::time::Instant::now());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FsCache;
    use std::path::Path;
    use std::time::{Duration, Instant};

    /// Espera a sonda em voo voltar (deve levar microssegundos).
    fn settle(cache: &mut FsCache, dir: &Path) -> (Option<String>, Option<u64>) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let got = cache.get(dir);
            if cache.pending.is_none() && cache.last_probe.is_some() {
                return got;
            }
            assert!(
                Instant::now() < deadline,
                "a sonda de filesystem nao voltou"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// `settle` em `/proc` + conferência de que o resultado é DELE (0 blocos;
    /// o total de `/tmp` seria o diretório antigo). Fora do Linux as sondas
    /// devolvem `None` e só o `settle` vale.
    fn settle_proc(cache: &mut FsCache) {
        let got = settle(cache, Path::new("/proc"));
        #[cfg(target_os = "linux")]
        assert_eq!(got.1, Some(0), "serviu o diretorio antigo: {got:?}");
        #[cfg(not(target_os = "linux"))]
        assert_eq!(got, (None, None));
    }

    /// P2 (review de 2026-12-18): menos de 1 s depois da última sonda o
    /// frame só lê o cache — nenhuma sonda nova é disparada.
    #[test]
    fn cache_renova_no_maximo_uma_vez_por_segundo() {
        let mut cache = FsCache::default();
        let dir = Path::new("/tmp");
        // Primeiro frame: nada em cache, sonda disparada.
        assert_eq!(cache.get(dir), (None, None));
        assert!(
            cache.pending.is_some(),
            "a primeira chamada dispara a sonda"
        );

        let settled = settle(&mut cache, dir);
        #[cfg(target_os = "linux")]
        assert!(settled.1.unwrap_or(0) > 0, "/tmp tem tamanho: {settled:?}");

        let probe_at = cache.last_probe;
        for _ in 0..50 {
            assert_eq!(cache.get(dir), settled);
        }
        assert_eq!(
            cache.last_probe, probe_at,
            "menos de 1 s depois nao re-sonda"
        );
        assert!(cache.pending.is_none(), "nenhuma sonda nova em voo");
    }

    /// Diretório mudou: o filesystem do diretório antigo não pode aparecer, e
    /// a sonda do novo já está em voo (não espera o TTL de 1 s). `/proc` tem
    /// 0 blocos — se aparecesse o total de `/tmp`, o cache serviu o antigo.
    #[test]
    fn diretorio_mudado_limpa_o_cache_ate_a_sonda_voltar() {
        let mut cache = FsCache::default();
        settle(&mut cache, Path::new("/tmp"));
        assert_eq!(cache.get(Path::new("/proc")), (None, None));
        assert!(cache.pending.is_some(), "sonda do diretório novo em voo");
        settle_proc(&mut cache);
    }

    /// Diretório mudou COM a sonda antiga em voo: quando ela voltar, é
    /// descartada e a sonda do diretório novo sai na mesma chamada (não fica
    /// até 1 s esperando o TTL). Se a sonda antiga já tiver voltado antes da
    /// troca, o caminho é o do teste anterior — os dois convergem aqui.
    #[test]
    fn troca_com_sonda_em_voo_nao_atrasa_a_sonda_nova() {
        let mut cache = FsCache::default();
        assert_eq!(cache.get(Path::new("/tmp")), (None, None));
        assert!(cache.pending.is_some());
        assert_eq!(cache.get(Path::new("/proc")), (None, None));
        settle_proc(&mut cache);
    }

    /// Diretório vazio (a UI pede `STUDIO_MODELS_DIR`): não sonda nada.
    #[test]
    fn diretorio_vazio_nao_sonda() {
        let mut cache = FsCache::default();
        assert_eq!(cache.get(Path::new("")), (None, None));
        assert!(cache.pending.is_none());
        assert!(cache.last_probe.is_none());
    }
}
