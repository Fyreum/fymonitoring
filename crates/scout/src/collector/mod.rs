//! Erfasst Messwerte des Systems. Gelesen wird direkt aus `/proc` und per `statvfs`,
//! ohne Hilfsbibliothek – das hält Binary und Speicherbedarf klein.

// Außerhalb von Linux nur von den Tests genutzt.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod procfs;

use std::io;

use fy_protocol::Snapshot;

/// Hält die Zählerstände der letzten Messung, um Raten (CPU, Netzwerk) zu berechnen.
#[derive(Default)]
pub struct Collector {
    #[cfg(target_os = "linux")]
    prev: Option<linux::Previous>,
}

impl Collector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Erstellt einen Snapshot. Raten beziehen sich auf den Zeitraum seit dem letzten Aufruf;
    /// beim allerersten Aufruf sind sie 0.
    #[cfg(target_os = "linux")]
    pub fn sample(&mut self, ts_ms: i64) -> io::Result<Snapshot> {
        linux::sample(&mut self.prev, ts_ms)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn sample(&mut self, _ts_ms: i64) -> io::Result<Snapshot> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Metriken werden bisher nur unter Linux erfasst",
        ))
    }
}

/// Hostname des Systems.
pub fn hostname() -> String {
    #[cfg(target_os = "linux")]
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").ok();
    #[cfg(not(target_os = "linux"))]
    let name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok();
    name.map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashMap;
    use std::fs;
    use std::io;
    use std::time::Instant;

    use fy_protocol::{CpuStats, DiskUsage, NetStats, Snapshot};

    use super::procfs::{self, CpuTimes};

    pub struct Previous {
        at: Instant,
        cpu: CpuTimes,
        net: HashMap<String, (u64, u64)>,
    }

    fn invalid(file: &str) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, format!("{file} nicht lesbar"))
    }

    pub fn sample(prev: &mut Option<Previous>, ts_ms: i64) -> io::Result<Snapshot> {
        let now = Instant::now();

        let (cpu_times, cores) = procfs::parse_stat(&fs::read_to_string("/proc/stat")?)
            .ok_or_else(|| invalid("/proc/stat"))?;
        let memory = procfs::parse_meminfo(&fs::read_to_string("/proc/meminfo")?)
            .ok_or_else(|| invalid("/proc/meminfo"))?;
        let load = fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|t| procfs::parse_loadavg(&t));
        let disks = disks();
        let counters = fs::read_to_string("/proc/net/dev")
            .map(|t| procfs::parse_net_dev(&t))
            .unwrap_or_default();

        let usage_pct = prev
            .as_ref()
            .map_or(0.0, |p| procfs::cpu_usage_pct(p.cpu, cpu_times));
        let elapsed = prev
            .as_ref()
            .map(|p| now.duration_since(p.at).as_secs_f64())
            .filter(|&s| s > 0.0);
        let net = counters
            .iter()
            .map(|c| {
                let rate = |cur: u64, old: Option<u64>| match (old, elapsed) {
                    (Some(old), Some(secs)) => (cur.saturating_sub(old) as f64 / secs) as u64,
                    _ => 0,
                };
                let old = prev.as_ref().and_then(|p| p.net.get(&c.interface));
                NetStats {
                    interface: c.interface.clone(),
                    rx_bytes_per_sec: rate(c.rx_bytes, old.map(|o| o.0)),
                    tx_bytes_per_sec: rate(c.tx_bytes, old.map(|o| o.1)),
                }
            })
            .collect();

        *prev = Some(Previous {
            at: now,
            cpu: cpu_times,
            net: counters
                .into_iter()
                .map(|c| (c.interface, (c.rx_bytes, c.tx_bytes)))
                .collect(),
        });

        Ok(Snapshot {
            ts_ms,
            cpu: CpuStats { usage_pct, cores },
            memory,
            load,
            disks,
            net,
        })
    }

    fn disks() -> Vec<DiskUsage> {
        let Ok(text) = fs::read_to_string("/proc/self/mounts") else {
            return Vec::new();
        };
        procfs::parse_mounts(&text)
            .into_iter()
            .filter_map(|m| {
                // Nicht lesbare Mounts (fehlende Rechte, systemd-Sandbox) werden übersprungen.
                let st = rustix::fs::statvfs(m.path.as_str()).ok()?;
                if st.f_blocks == 0 {
                    return None;
                }
                // Volle Read-only-Abbilder (WSL-Kernel-Header, ISO, eingebundene Images) können
                // nicht volllaufen und würden nur dauerhaft als kritisch erscheinen.
                let read_only = st.f_flag.contains(rustix::fs::StatVfsMountFlags::RDONLY);
                if read_only && st.f_bfree == 0 {
                    return None;
                }
                let total = st.f_blocks.saturating_mul(st.f_frsize);
                let free = st.f_bfree.saturating_mul(st.f_frsize);
                Some(DiskUsage {
                    mount: m.path,
                    fs_type: m.fs_type,
                    total_bytes: total,
                    used_bytes: total.saturating_sub(free),
                    available_bytes: st.f_bavail.saturating_mul(st.f_frsize),
                })
            })
            .collect()
    }
}
