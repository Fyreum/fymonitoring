use serde::{Deserialize, Serialize};

/// Ein gespeicherter Messzeitpunkt eines Scouts, wie ihn `GET /v1/samples` liefert.
///
/// Im JSON flach: `{"seq": 1, "ts_ms": …, "cpu": {…}, …}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Fortlaufende Nummer je Scout, streng monoton steigend und nie wiederverwendet.
    /// Basis für Abruf und Ack.
    pub seq: u64,
    #[serde(flatten)]
    pub snapshot: Snapshot,
}

/// Messwerte eines Zeitpunkts, wie der Collector sie erzeugt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Unix-Zeit in Millisekunden.
    pub ts_ms: i64,
    pub cpu: CpuStats,
    pub memory: MemoryStats,
    /// Nicht auf jedem System verfügbar.
    pub load: Option<LoadAvg>,
    #[serde(default)]
    pub disks: Vec<DiskUsage>,
    #[serde(default)]
    pub net: Vec<NetStats>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CpuStats {
    /// Auslastung über alle Kerne seit der letzten Messung, 0–100.
    pub usage_pct: f32,
    pub cores: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryStats {
    pub total_bytes: u64,
    /// `total - available`, entspricht „used“ in `free` inkl. nicht freigebbarer Caches.
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LoadAvg {
    pub one: f32,
    pub five: f32,
    pub fifteen: f32,
}

/// Belegung eines Dateisystems.
///
/// Wie bei `df` gilt: `used + available` kann kleiner als `total` sein
/// (für root reservierte Blöcke). Prozent wie `df`: `used / (used + available)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskUsage {
    pub mount: String,
    pub fs_type: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
}

/// Durchsatz eines Netzwerk-Interfaces seit der letzten Messung.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetStats {
    pub interface: String,
    pub rx_bytes_per_sec: u64,
    pub tx_bytes_per_sec: u64,
}
