//! Gemeinsame Typen und Konstanten für die Kommunikation zwischen Scout und Basecamp.
//!
//! Versionierung: Jede Komponente hat eine eigene, streng monoton steigende
//! Build-Nummer ([`Build`]). Unabhängig davon beschreibt [`PROTOCOL_VERSION`] die
//! API-Kompatibilität und wird nur bei inkompatiblen Änderungen erhöht.

pub mod api;
mod build;
mod metrics;

pub use build::Build;
pub use metrics::{CpuStats, DiskUsage, LoadAvg, MemoryStats, NetStats, Sample};

use serde::{Deserialize, Serialize};

/// Version der Scout-API. Nur bei inkompatiblen Änderungen erhöhen.
pub const PROTOCOL_VERSION: u16 = 1;

/// Standard-Port, auf dem ein Scout lauscht.
pub const DEFAULT_SCOUT_PORT: u16 = 7443;

/// Was ein Basecamp auf einem Scout darf. Wird beim Pairing festgelegt und
/// vom Scout durchgesetzt, nicht vom Basecamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Nur Daten abrufen und bestätigen.
    ReadOnly,
    /// Zusätzlich neue Scout-Versionen einspielen.
    Update,
}

impl Scope {
    pub fn allows_update(self) -> bool {
        matches!(self, Scope::Update)
    }
}

/// Antwort auf `GET /v1/info`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoutInfo {
    /// Stabile ID, beim Installieren erzeugt.
    pub id: String,
    pub hostname: String,
    pub build: Build,
    pub protocol: u16,
    /// Rust-Target-Triple, z. B. `x86_64-unknown-linux-musl`.
    pub target: String,
    /// Scope des anfragenden Basecamps.
    pub scope: Scope,
    pub sample_interval_secs: u32,
    pub retention_hours: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_serializes_snake_case() {
        assert_eq!(
            serde_json::to_string(&Scope::ReadOnly).unwrap(),
            "\"read_only\""
        );
        assert_eq!(serde_json::to_string(&Scope::Update).unwrap(), "\"update\"");
    }

    #[test]
    fn sample_roundtrip() {
        let sample = Sample {
            seq: 42,
            ts_ms: 1_766_332_800_000,
            cpu: CpuStats {
                usage_pct: 12.5,
                cores: 4,
            },
            memory: MemoryStats {
                total_bytes: 8 << 30,
                used_bytes: 3 << 30,
                available_bytes: 5 << 30,
                swap_total_bytes: 0,
                swap_used_bytes: 0,
            },
            load: Some(LoadAvg {
                one: 0.4,
                five: 0.3,
                fifteen: 0.2,
            }),
            disks: vec![DiskUsage {
                mount: "/".into(),
                fs_type: "ext4".into(),
                total_bytes: 100 << 30,
                used_bytes: 40 << 30,
            }],
            net: vec![NetStats {
                interface: "eth0".into(),
                rx_bytes_per_sec: 1200,
                tx_bytes_per_sec: 800,
            }],
        };
        let json = serde_json::to_string(&sample).unwrap();
        assert_eq!(serde_json::from_str::<Sample>(&json).unwrap(), sample);
    }

    #[test]
    fn sample_without_optional_lists() {
        let json = r#"{"seq":1,"ts_ms":0,"cpu":{"usage_pct":1.0,"cores":1},
            "memory":{"total_bytes":1,"used_bytes":1,"available_bytes":0,"swap_total_bytes":0,"swap_used_bytes":0},
            "load":null}"#;
        let sample: Sample = serde_json::from_str(json).unwrap();
        assert!(sample.disks.is_empty() && sample.net.is_empty());
    }
}
