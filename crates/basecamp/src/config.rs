use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::rollup::Retention;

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
    /// Wie lange Rohwerte (ein Wert je Messintervall) aufbewahrt werden.
    pub retention_days: u32,
    /// Wie lange Minuten-Rollups aufbewahrt werden; mindestens so lange wie Rohwerte.
    pub retention_minute_days: u32,
    /// Wie lange Stunden-Rollups aufbewahrt werden; mindestens so lange wie Minuten-Rollups.
    pub retention_hour_days: u32,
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
            retention_days: 7,
            retention_minute_days: 30,
            retention_hour_days: 730,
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
        for (key, days) in [
            ("retention_days", self.retention_days),
            ("retention_minute_days", self.retention_minute_days),
            ("retention_hour_days", self.retention_hour_days),
        ] {
            if !(1..=3650).contains(&days) {
                return Err(format!("{key} muss zwischen 1 und 3650 liegen"));
            }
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

    /// Aufbewahrung je Auflösung; zu kurze Werte für Rollups werden auf die der feineren
    /// Auflösung angehoben.
    pub fn retention(&self) -> Retention {
        Retention::from_days(
            self.retention_days,
            self.retention_minute_days,
            self.retention_hour_days,
        )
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
        }
    }

    #[test]
    fn rejects_unknown_and_invalid() {
        assert!(toml::from_str::<Config>("poll_interval = 5").is_err());
        for text in [
            "retention_days = 0",
            "retention_minute_days = 0",
            "retention_hour_days = 3651",
        ] {
            let config: Config = toml::from_str(text).unwrap();
            assert!(config.validate().is_err(), "{text}");
        }
    }

    #[test]
    fn retention_defaults_and_old_configs() {
        use crate::rollup::DAY_MS;

        let r = Config::default().retention();
        assert_eq!(
            (r.raw_ms, r.minute_ms, r.hour_ms),
            (7 * DAY_MS, 30 * DAY_MS, 730 * DAY_MS)
        );
        // Ältere Konfigurationen kennen nur `retention_days`; es gilt weiter für die Rohwerte,
        // Rollups bleiben mindestens so lange.
        let config: Config = toml::from_str("retention_days = 60").unwrap();
        config.validate().unwrap();
        let r = config.retention();
        assert_eq!(
            (r.raw_ms, r.minute_ms, r.hour_ms),
            (60 * DAY_MS, 60 * DAY_MS, 730 * DAY_MS)
        );
    }
}
