//! Gemeinsame Typen und Konstanten für die Kommunikation zwischen Scout und Basecamp.
//!
//! Versionierung: Jede Komponente hat eine eigene, streng monoton steigende
//! Build-Nummer ([`Build`]). Unabhängig davon beschreibt [`PROTOCOL_VERSION`] die
//! API-Kompatibilität und wird nur bei inkompatiblen Änderungen erhöht.

pub mod api;
mod build;
mod fingerprint;
mod metrics;

pub use build::Build;
pub use fingerprint::{Fingerprint, ParseFingerprintError};
pub use metrics::{CpuStats, DiskUsage, LoadAvg, MemoryStats, NetStats, Sample, Snapshot};

use std::fmt;
use std::str::FromStr;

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

    pub fn as_str(self) -> &'static str {
        match self {
            Scope::ReadOnly => "read_only",
            Scope::Update => "update",
        }
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Scope {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "read_only" => Ok(Scope::ReadOnly),
            "update" => Ok(Scope::Update),
            other => Err(format!("unbekannter Scope: {other:?}")),
        }
    }
}

/// Antwort auf `GET /v1/info`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoutInfo {
    /// Stabile ID, beim ersten Start erzeugt.
    pub id: String,
    pub hostname: String,
    /// Optionaler Anzeigename aus der Scout-Konfiguration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub build: Build,
    pub protocol: u16,
    /// Rust-Target-Triple, z. B. `x86_64-unknown-linux-musl`.
    pub target: String,
    /// Scope des anfragenden Basecamps.
    pub scope: Scope,
    /// Ob dieser Scout Updates überhaupt annimmt (globaler Schalter in der Config).
    pub updates_enabled: bool,
    pub sample_interval_secs: u32,
    pub retention_hours: u32,
    /// Public Key (Ed25519, Base64), gegen den der Scout Updates prüft. Fehlt bei Builds ohne
    /// `FY_UPDATE_PUBKEY` (Entwicklung) – solche Scouts nehmen keine Updates an.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_key: Option<String>,
    /// Build, der nach einem Update wiederholt abgestürzt ist und zurückgerollt wurde.
    /// Bleibt gesetzt, bis ein neueres Update gelingt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_update: Option<Build>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_serializes_snake_case() {
        for scope in [Scope::ReadOnly, Scope::Update] {
            let json = serde_json::to_string(&scope).unwrap();
            assert_eq!(json, format!("\"{scope}\""));
            assert_eq!(scope.as_str().parse::<Scope>().unwrap(), scope);
        }
    }

    fn snapshot() -> Snapshot {
        Snapshot {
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
                available_bytes: 55 << 30,
            }],
            net: vec![NetStats {
                interface: "eth0".into(),
                rx_bytes_per_sec: 1200,
                tx_bytes_per_sec: 800,
            }],
        }
    }

    #[test]
    fn scout_info_without_update_fields() {
        // Ältere Scouts kennen update_key und failed_update noch nicht.
        let json = r#"{"id":"u","hostname":"h","build":3,"protocol":1,
            "target":"x86_64-unknown-linux-musl","scope":"update","updates_enabled":true,
            "sample_interval_secs":10,"retention_hours":24}"#;
        let info: ScoutInfo = serde_json::from_str(json).unwrap();
        assert_eq!((info.update_key, info.failed_update), (None, None));
    }

    #[test]
    fn sample_roundtrip_is_flat() {
        let sample = Sample {
            seq: 42,
            snapshot: snapshot(),
        };
        let json = serde_json::to_value(&sample).unwrap();
        assert_eq!(json["seq"], 42);
        assert_eq!(json["cpu"]["cores"], 4);
        assert_eq!(serde_json::from_value::<Sample>(json).unwrap(), sample);
    }

    #[test]
    fn snapshot_without_optional_lists() {
        let json = r#"{"ts_ms":0,"cpu":{"usage_pct":1.0,"cores":1},
            "memory":{"total_bytes":1,"used_bytes":1,"available_bytes":0,"swap_total_bytes":0,"swap_used_bytes":0},
            "load":null}"#;
        let snapshot: Snapshot = serde_json::from_str(json).unwrap();
        assert!(snapshot.disks.is_empty() && snapshot.net.is_empty());
    }
}
