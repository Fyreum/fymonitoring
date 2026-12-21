use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Umgebungsvariable für den Pfad der Konfiguration (z. B. im Docker-Image).
pub const CONFIG_ENV: &str = "FYBASECAMP_CONFIG";
const LOCAL_CONFIG: &str = "basecamp.toml";
/// Ort der Konfiguration nach `install-basecamp.sh`.
const SYSTEM_CONFIG: &str = "/etc/fybasecamp/basecamp.toml";

/// Konfiguration ohne `--config`: `$FYBASECAMP_CONFIG`, sonst `./basecamp.toml`, sonst
/// `/etc/fybasecamp/basecamp.toml` – jeweils die erste, die existiert. So findet z. B.
/// `fybasecamp user add` auf einem installierten Server dieselbe Datenbank wie der Dienst.
pub fn default_path() -> PathBuf {
    if let Some(path) = std::env::var_os(CONFIG_ENV).filter(|p| !p.is_empty()) {
        return path.into();
    }
    [LOCAL_CONFIG, SYSTEM_CONFIG]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(LOCAL_CONFIG))
}

/// Inhalt der Konfigurationsdatei. Fehlende Felder bekommen Defaults, unbekannte sind ein Fehler.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Adresse der Web-UI und REST-API. Default nur lokal erreichbar: Das Basecamp spricht kein
    /// HTTPS, für Zugriff von außen gehört ein Reverse-Proxy mit HTTPS davor.
    pub listen: SocketAddr,
    /// Ablage für Datenbank, Zertifikat und Schlüssel.
    pub data_dir: PathBuf,
    /// Wie oft jeder Scout abgefragt wird.
    pub poll_interval_secs: u32,
    /// Wie lange Messwerte aufbewahrt werden.
    pub retention_days: u32,
    /// Scout-Binaries für den Installer als `<scout_dir>/<target>/fyscout`.
    /// Default: `<data_dir>/scout`. Neben jedem Binary liegt dessen Signatur `fyscout.sig`.
    pub scout_dir: Option<PathBuf>,
    /// Scouts automatisch auf den neuesten Build aus `scout_dir` aktualisieren, sobald sie mit
    /// älterem Build abgefragt werden (nur mit Scope `update`). Default: aus, Updates per Web-UI.
    pub auto_update_scouts: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            listen: SocketAddr::from(([127, 0, 0, 1], 8080)),
            data_dir: PathBuf::from("data"),
            poll_interval_secs: 10,
            retention_days: 30,
            scout_dir: None,
            auto_update_scouts: false,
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
    fn packaged_configs_parse() {
        for text in [
            include_str!("../../../packaging/basecamp.toml"),
            include_str!("../../../packaging/basecamp.docker.toml"),
        ] {
            let config: Config = toml::from_str(text).unwrap();
            config.validate().unwrap();
            assert!(!config.auto_update_scouts, "Auto-Update ist Opt-in");
        }
    }

    #[test]
    fn older_configs_still_parse() {
        // Konfigurationen von vor den Remote-Updates kennen auto_update_scouts nicht.
        let config: Config = toml::from_str("poll_interval_secs = 5").unwrap();
        assert!(!config.auto_update_scouts);
        let config: Config = toml::from_str("auto_update_scouts = true").unwrap();
        assert!(config.auto_update_scouts);
    }

    #[test]
    fn rejects_unknown_and_invalid() {
        assert!(toml::from_str::<Config>("poll_interval = 5").is_err());
        let config: Config = toml::from_str("retention_days = 0").unwrap();
        assert!(config.validate().is_err());
    }
}
