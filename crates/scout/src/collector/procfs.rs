//! Parser für Dateien unter `/proc`. Reine Funktionen auf Text, damit sie auf jeder
//! Plattform getestet werden können; gelesen wird nur unter Linux.

use fy_protocol::{LoadAvg, MemoryStats};

/// Kumulierte CPU-Zeiten aller Kerne aus `/proc/stat` (in Jiffies).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTimes {
    pub busy: u64,
    pub total: u64,
}

/// `/proc/stat` → Gesamt-CPU-Zeiten und Anzahl der Kerne.
pub fn parse_stat(text: &str) -> Option<(CpuTimes, u16)> {
    let mut times = None;
    let mut cores: u16 = 0;
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("cpu") else {
            continue;
        };
        if rest.starts_with(' ') {
            // user nice system idle iowait irq softirq steal [guest guest_nice]
            // guest/guest_nice sind bereits in user/nice enthalten und werden ignoriert.
            let mut fields = [0u64; 8];
            let mut n = 0;
            for (slot, value) in fields.iter_mut().zip(rest.split_ascii_whitespace()) {
                *slot = value.parse().ok()?;
                n += 1;
            }
            if n < 4 {
                return None;
            }
            let total: u64 = fields.iter().sum();
            let idle = fields[3] + fields[4];
            times = Some(CpuTimes {
                busy: total - idle,
                total,
            });
        } else if rest.starts_with(|c: char| c.is_ascii_digit()) {
            cores = cores.saturating_add(1);
        }
    }
    times.map(|t| (t, cores.max(1)))
}

/// Auslastung in Prozent zwischen zwei Messungen.
pub fn cpu_usage_pct(prev: CpuTimes, cur: CpuTimes) -> f32 {
    let total = cur.total.saturating_sub(prev.total);
    if total == 0 {
        return 0.0;
    }
    let busy = cur.busy.saturating_sub(prev.busy).min(total);
    (busy as f64 * 100.0 / total as f64) as f32
}

/// `/proc/meminfo` → Speicher in Bytes.
pub fn parse_meminfo(text: &str) -> Option<MemoryStats> {
    let mut total = None;
    let mut available = None;
    let (mut free, mut buffers, mut cached, mut swap_total, mut swap_free) = (0, 0, 0, 0, 0);
    for line in text.lines() {
        let mut parts = line.split_ascii_whitespace();
        let (Some(key), Some(value)) = (parts.next(), parts.next()) else {
            continue;
        };
        let Ok(kib) = value.parse::<u64>() else {
            continue;
        };
        let bytes = kib.saturating_mul(1024);
        match key {
            "MemTotal:" => total = Some(bytes),
            "MemAvailable:" => available = Some(bytes),
            "MemFree:" => free = bytes,
            "Buffers:" => buffers = bytes,
            "Cached:" => cached = bytes,
            "SwapTotal:" => swap_total = bytes,
            "SwapFree:" => swap_free = bytes,
            _ => {}
        }
    }
    let total = total?;
    // MemAvailable gibt es seit Linux 3.14; davor grob schätzen.
    let available = available.unwrap_or(free + buffers + cached).min(total);
    Some(MemoryStats {
        total_bytes: total,
        used_bytes: total - available,
        available_bytes: available,
        swap_total_bytes: swap_total,
        swap_used_bytes: swap_total.saturating_sub(swap_free),
    })
}

/// `/proc/loadavg` → Load 1/5/15.
pub fn parse_loadavg(text: &str) -> Option<LoadAvg> {
    let mut parts = text.split_ascii_whitespace();
    Some(LoadAvg {
        one: parts.next()?.parse().ok()?,
        five: parts.next()?.parse().ok()?,
        fifteen: parts.next()?.parse().ok()?,
    })
}

/// Dateisysteme auf echten Datenträgern. Netzwerk-Dateisysteme (NFS, CIFS) fehlen bewusst:
/// `statvfs` kann bei hängenden Servern blockieren.
const DISK_FS_TYPES: &[&str] = &[
    "bcachefs", "btrfs", "exfat", "ext2", "ext3", "ext4", "f2fs", "fuseblk", "jfs", "ntfs",
    "ntfs3", "reiserfs", "vfat", "xfs", "zfs",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub device: String,
    pub path: String,
    pub fs_type: String,
}

/// `/proc/self/mounts` → relevante Mounts. Mehrfach eingehängte Geräte (Bind-Mounts,
/// btrfs-Subvolumes) erscheinen nur einmal, mit dem kürzesten Pfad.
pub fn parse_mounts(text: &str) -> Vec<Mount> {
    let mut mounts: Vec<Mount> = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_ascii_whitespace();
        let (Some(device), Some(path), Some(fs_type)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if !DISK_FS_TYPES.contains(&fs_type) {
            continue;
        }
        let mount = Mount {
            device: device.to_owned(),
            path: unescape_octal(path),
            fs_type: fs_type.to_owned(),
        };
        match mounts.iter_mut().find(|m| m.device == mount.device) {
            Some(existing) if mount.path.len() < existing.path.len() => *existing = mount,
            Some(_) => {}
            None => mounts.push(mount),
        }
    }
    mounts
}

/// Der Kernel kodiert Leerzeichen & Co. in Mount-Pfaden als `\040`.
fn unescape_octal(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_owned();
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && bytes[i + 1..i + 4]
                .iter()
                .all(|b| (b'0'..=b'7').contains(b))
        {
            let value = (bytes[i + 1] - b'0') as u32 * 64
                + (bytes[i + 2] - b'0') as u32 * 8
                + (bytes[i + 3] - b'0') as u32;
            if let Ok(byte) = u8::try_from(value) {
                out.push(byte);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Zählerstände eines Netzwerk-Interfaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetCounters {
    pub interface: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

/// `/proc/net/dev` → Zählerstände relevanter Interfaces (ohne Loopback und Container-veths).
pub fn parse_net_dev(text: &str) -> Vec<NetCounters> {
    text.lines()
        .skip(2)
        .filter_map(|line| {
            let (name, rest) = line.split_once(':')?;
            let interface = name.trim();
            if interface == "lo" || interface.starts_with("veth") {
                return None;
            }
            let mut fields = rest.split_ascii_whitespace();
            let rx_bytes = fields.next()?.parse().ok()?;
            let tx_bytes = fields.nth(7)?.parse().ok()?;
            Some(NetCounters {
                interface: interface.to_owned(),
                rx_bytes,
                tx_bytes,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "\
cpu  4705 356 584 3699 23 23 0 0 0 0
cpu0 1393280 32966 572056 13343292 6130 0 17875 0 0 0
cpu1 1335085 32961 566018 13370498 6271 0 8484 0 0 0
intr 114930548 113199788 3 0 5 263 0 4 [...]
ctxt 1990473
btime 1062191376
";

    #[test]
    fn stat_totals_and_cores() {
        let (times, cores) = parse_stat(STAT).unwrap();
        assert_eq!(cores, 2);
        assert_eq!(times.total, 4705 + 356 + 584 + 3699 + 23 + 23);
        assert_eq!(times.busy, 4705 + 356 + 584 + 23);
    }

    #[test]
    fn stat_rejects_garbage() {
        assert!(parse_stat("cpu  a b c d\n").is_none());
        assert!(parse_stat("intr 1 2 3\n").is_none());
    }

    #[test]
    fn usage_between_samples() {
        let a = CpuTimes {
            busy: 100,
            total: 1000,
        };
        let b = CpuTimes {
            busy: 350,
            total: 2000,
        };
        assert_eq!(cpu_usage_pct(a, b), 25.0);
        assert_eq!(cpu_usage_pct(b, b), 0.0);
        // Zähler-Reset (z. B. nach Suspend) darf nicht zu Unsinn führen.
        assert_eq!(cpu_usage_pct(b, a), 0.0);
    }

    const MEMINFO: &str = "\
MemTotal:        8048064 kB
MemFree:          912464 kB
MemAvailable:    5226108 kB
Buffers:          210396 kB
Cached:          4012600 kB
SwapCached:            0 kB
SwapTotal:       2097148 kB
SwapFree:        1048574 kB
HugePages_Total:       0
";

    #[test]
    fn meminfo() {
        let m = parse_meminfo(MEMINFO).unwrap();
        assert_eq!(m.total_bytes, 8_048_064 * 1024);
        assert_eq!(m.available_bytes, 5_226_108 * 1024);
        assert_eq!(m.used_bytes, (8_048_064 - 5_226_108) * 1024);
        assert_eq!(m.swap_used_bytes, (2_097_148 - 1_048_574) * 1024);
    }

    #[test]
    fn meminfo_without_memavailable() {
        let text = MEMINFO.replace("MemAvailable:    5226108 kB\n", "");
        let m = parse_meminfo(&text).unwrap();
        assert_eq!(m.available_bytes, (912_464 + 210_396 + 4_012_600) * 1024);
    }

    #[test]
    fn loadavg() {
        let l = parse_loadavg("0.20 0.18 0.12 1/80 11206\n").unwrap();
        assert_eq!((l.one, l.five, l.fifteen), (0.20, 0.18, 0.12));
    }

    const MOUNTS: &str = "\
sysfs /sys sysfs rw,nosuid,nodev,noexec,relatime 0 0
proc /proc proc rw,nosuid,nodev,noexec,relatime 0 0
/dev/sda2 / ext4 rw,relatime 0 0
tmpfs /run tmpfs rw,nosuid,nodev 0 0
/dev/sda1 /boot/efi vfat rw,relatime 0 0
/dev/sda2 /var/lib/fyscout ext4 rw,relatime 0 0
/dev/sdb1 /mnt/my\\040disk xfs rw,relatime 0 0
overlay /var/lib/docker/overlay2/abc/merged overlay rw 0 0
server:/export /mnt/nfs nfs4 rw 0 0
/dev/nvme0n1p3 /home btrfs rw,subvol=/home 0 0
/dev/nvme0n1p3 /srv/data btrfs rw,subvol=/data 0 0
";

    #[test]
    fn mounts_filtered_and_deduplicated() {
        let mounts = parse_mounts(MOUNTS);
        let paths: Vec<&str> = mounts.iter().map(|m| m.path.as_str()).collect();
        assert_eq!(paths, ["/", "/boot/efi", "/mnt/my disk", "/home"]);
        assert_eq!(mounts[2].fs_type, "xfs");
    }

    #[test]
    fn mount_shorter_path_wins_even_if_later() {
        let text = "/dev/sda2 /var/lib/fyscout ext4 rw 0 0\n/dev/sda2 / ext4 rw 0 0\n";
        assert_eq!(parse_mounts(text)[0].path, "/");
    }

    #[test]
    fn unescape() {
        assert_eq!(unescape_octal("/a\\040b\\011c"), "/a b\tc");
        assert_eq!(unescape_octal("/no\\escape"), "/no\\escape");
        assert_eq!(unescape_octal("/trailing\\04"), "/trailing\\04");
    }

    const NET_DEV: &str = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 2776770   11307    0    0    0     0          0         0  2776770   11307    0    0    0     0       0          0
  eth0: 1215645    2751    0    0    0     0          0         0  1782404    4324    0    0    0   427       0          0
vethab12: 10 1 0 0 0 0 0 0 20 2 0 0 0 0 0 0
";

    #[test]
    fn net_dev() {
        assert_eq!(
            parse_net_dev(NET_DEV),
            [NetCounters {
                interface: "eth0".into(),
                rx_bytes: 1_215_645,
                tx_bytes: 1_782_404,
            }]
        );
    }
}
