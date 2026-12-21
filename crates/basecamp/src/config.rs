use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

pub const DEFAULT_CONFIG_PATH: &str = "basecamp.toml";

/// Inhalt der Konfigurationsdatei. Fehlende Felder bekommen Defaults, unbekannte sind ein Fehler.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Adresse der Web-UI und REST-API. Default nur lokal erreichbar, solange es keinen
    /// Login gibt – für Zugriff von außen einen Reverse-Proxy mit Authentifizierung vorschalten.
    pub listen: SocketAddr,
    /// Ablage für Datenbank, Zertifikat und Schlüssel.
    pub data_dir: PathBuf,
    /// Wie oft jeder Scout abgefragt wird.
    pub poll_interval_secs: u32,
    /// Wie lange Messwerte aufbewahrt werden.
    pub retention_days: u32,
    /// Scout-Binaries für den Installer als `<scout_dir>/<target>/fyscout`.
    /// Default: `<data_dir>/scout`.
    pub scout_dir: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            listen: SocketAddr::from(([127, 0, 0, 1], 8080)),
            data_dir: PathBuf::from("data"),
            poll_interval_secs: 10,
            retention_days: 30,
            scout_dir: None,
        }
    }
}

impl Config {
    /// Lädt die Konfiguration. Fehlt die Datei, gelten die Defaults.
    pub fn load(path: &Path) -> Result<Config, String> {
        let config = match std::fs::read_to_string(path) {
            Ok(text) => {
                toml::from_str::<Config>(&text).map_err(|e| format!("{}: {e}", path.display()))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), String> {
        if !(1..=3600).contains(&self.poll_interval_secs) {
            return Err("poll_interval_secs muss zwischen 1 und 3600 liegen".into());
        }
        if !(1..=3650).contains(&self.retention_days) {
            return Err("retention_days muss zwischen 1 und 3650 liegen".into());
        }
        Ok(())
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("basecamp.db")
    }

    pub fn scout_dir(&self) -> PathBuf {
        self.scout_dir
            .clone()
            .unwrap_or_else(|| self.data_dir.join("scout"))
    }

    pub fn retention_ms(&self) -> i64 {
        i64::from(self.retention_days) * 86_400_000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_config_parses() {
        let text = include_str!("../../../packaging/basecamp.toml");
        let config: Config = toml::from_str(text).unwrap();
        config.validate().unwrap();
    }

    #[test]
    fn rejects_unknown_and_invalid() {
        assert!(toml::from_str::<Config>("poll_interval = 5").is_err());
        let config: Config = toml::from_str("retention_days = 0").unwrap();
        assert!(config.validate().is_err());
    }
}
