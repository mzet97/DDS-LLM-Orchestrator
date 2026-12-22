//! Status de hosts do cluster (paridade reduzida com `host_status.py`):
//! sonda de alcançabilidade SSH/local com cache TTL de 30 s.
//! Facts profundos via Ansible (`setup`) ficam fora: aqui `online` significa
//! porta SSH aberta (ou host local), nunca facts inventados.

use std::collections::BTreeMap;
use std::net::{SocketAddr, TcpStream};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::inventory::VmHost;

const TTL: Duration = Duration::from_secs(30);

/// Sondas simultâneas por leva (uma thread por host fora do cache).
const PROBE_PARALLELISM: usize = 16;

/// Status sondado de um host.
#[derive(Debug, Clone, Serialize)]
pub struct HostStatus {
    pub name: String,
    pub address: String,
    pub online: bool,
    pub connection: Option<String>,
    pub ansible_user: Option<String>,
    pub groups: Vec<String>,
    pub checked_at_unix: u64,
    pub detail: String,
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Sonda um host: local => online; remoto => TCP 22 em até 2 s.
pub fn probe_host(host: &VmHost) -> HostStatus {
    let local = host.connection.as_deref() == Some("local") || host.address == "localhost";
    let (online, detail) = if local {
        (true, "host local".to_string())
    } else {
        let addr = format!("{}:22", host.address);
        match addr.parse::<SocketAddr>() {
            Ok(socket) => match TcpStream::connect_timeout(&socket, Duration::from_secs(2)) {
                Ok(_) => (true, "ssh (tcp/22) aberto".to_string()),
                Err(e) => (false, format!("ssh inacessivel: {e}")),
            },
            Err(_) => (false, "endereco invalido para sonda tcp".to_string()),
        }
    };
    HostStatus {
        name: host.name.clone(),
        address: host.address.clone(),
        online,
        connection: host.connection.clone(),
        ansible_user: host.ansible_user.clone(),
        groups: host.groups.clone(),
        checked_at_unix: now_unix(),
        detail,
    }
}

/// Cache TTL por host (HostStatusCache do Python).
pub struct HostStatusCache {
    entries: Mutex<BTreeMap<String, (Instant, HostStatus)>>,
}

impl HostStatusCache {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(BTreeMap::new()),
        }
    }

    /// Status de todos os hosts (usa cache dentro do TTL), na ordem recebida.
    ///
    /// P1-4 (review 2026-12-18): era sequencial — H hosts fora do cache e
    /// sem resposta custavam H×2 s (o `connect_timeout` de cada um). Os que
    /// estão no cache voltam sem rede; os outros são sondados em paralelo,
    /// em levas de [`PROBE_PARALLELISM`] (o pior caso vira ⌈H/16⌉×2 s).
    pub fn get_all(&self, hosts: &[VmHost]) -> Vec<HostStatus> {
        self.get_all_with(hosts, probe_host)
    }

    /// Como [`get_all`](Self::get_all), com a sonda injetável (testes).
    pub(crate) fn get_all_with(
        &self,
        hosts: &[VmHost],
        probe: impl Fn(&VmHost) -> HostStatus + Sync,
    ) -> Vec<HostStatus> {
        let probe = &probe;
        let mut slots: Vec<Option<HostStatus>> = hosts.iter().map(|h| self.cached(h)).collect();
        // `(slot vazio, host)`: cada slot é escrito por uma thread só.
        let mut pending: Vec<(&mut Option<HostStatus>, &VmHost)> = slots
            .iter_mut()
            .zip(hosts)
            .filter(|(slot, _)| slot.is_none())
            .collect();
        for batch in pending.chunks_mut(PROBE_PARALLELISM) {
            std::thread::scope(|scope| {
                for (slot, host) in batch.iter_mut() {
                    scope.spawn(move || {
                        let status = probe(host);
                        self.put(status.clone());
                        **slot = Some(status);
                    });
                }
            });
        }
        slots.into_iter().flatten().collect()
    }

    /// Status de um host; `force` ignora o cache.
    pub fn get_one(&self, host: &VmHost, force: bool) -> HostStatus {
        if !force {
            if let Some(status) = self.cached(host) {
                return status;
            }
        }
        let status = probe_host(host);
        self.put(status.clone());
        status
    }

    /// Status em cache e ainda dentro do TTL.
    fn cached(&self, host: &VmHost) -> Option<HostStatus> {
        let entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        entries
            .get(&host.name)
            .filter(|(when, _)| when.elapsed() < TTL)
            .map(|(_, status)| status.clone())
    }

    fn put(&self, status: HostStatus) {
        self.entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(status.name.clone(), (Instant::now(), status));
    }

    pub fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }
}

impl Default for HostStatusCache {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{HostStatus, HostStatusCache, PROBE_PARALLELISM};
    use crate::inventory::VmHost;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    fn host(i: usize) -> VmHost {
        VmHost {
            name: format!("h{i}"),
            // Endereço de documentação (RFC 5737); nunca sondado de verdade.
            address: format!("192.0.2.{i}"),
            groups: vec![String::from("teste")],
            ansible_user: None,
            connection: None,
            variables: Default::default(),
        }
    }

    fn fake(host: &VmHost, online: bool) -> HostStatus {
        HostStatus {
            name: host.name.clone(),
            address: host.address.clone(),
            online,
            connection: None,
            ansible_user: None,
            groups: host.groups.clone(),
            checked_at_unix: 0,
            detail: String::from("sonda de teste"),
        }
    }

    /// P1-4: 4 sondas de 300 ms em paralelo custam ~300 ms; em sequência
    /// seriam 1,2 s. Depois, tudo vem do cache e a sonda não roda.
    #[test]
    fn hosts_fora_do_cache_sao_sondados_em_paralelo() {
        let cache = HostStatusCache::new();
        let hosts: Vec<VmHost> = (0..4).map(host).collect();
        let started = Instant::now();
        let statuses = cache.get_all_with(&hosts, |h| {
            std::thread::sleep(Duration::from_millis(300));
            fake(h, true)
        });
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(900),
            "em paralelo seria ~300 ms, custou {elapsed:?}"
        );
        let names: Vec<&str> = statuses.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["h0", "h1", "h2", "h3"]);
        assert!(statuses.iter().all(|s| s.online));

        let probes = AtomicUsize::new(0);
        let again = cache.get_all_with(&hosts, |h| {
            probes.fetch_add(1, Ordering::Relaxed);
            fake(h, false)
        });
        assert_eq!(probes.load(Ordering::Relaxed), 0, "re-sondou dentro do TTL");
        assert!(again.iter().all(|s| s.online));
    }

    /// Mais hosts que uma leva: todos respondidos, na ordem, e nunca mais
    /// sondas simultâneas do que o teto.
    #[test]
    fn mais_hosts_que_uma_leva_mantem_a_ordem_e_o_teto() {
        let cache = HostStatusCache::new();
        let total = 2 * PROBE_PARALLELISM + 3;
        let hosts: Vec<VmHost> = (0..total).map(host).collect();
        let live = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let statuses = cache.get_all_with(&hosts, |h| {
            let now = live.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(20));
            live.fetch_sub(1, Ordering::SeqCst);
            fake(h, true)
        });
        assert_eq!(statuses.len(), total);
        assert!(statuses
            .iter()
            .enumerate()
            .all(|(i, s)| s.name == format!("h{i}")));
        let peak = peak.load(Ordering::SeqCst);
        assert!(peak <= PROBE_PARALLELISM, "teto da leva furado: {peak}");
    }
}
