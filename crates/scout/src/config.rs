use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

pub const DEFAULT_CONFIG_PATH: &str = "/etc/fyscout/config.toml";

/// Inhalt von `config.toml`. Fehlende Felder bekommen Defaults, unbekannte sind ein Fehler
/// (Tippfehler sollen auffallen statt still ignoriert zu werden).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Adresse, auf der der Scout für Basecamps erreichbar ist.
    pub listen: SocketAddr,
    pub sample_interval_secs: u32,
    /// Höchstalter gepufferter Messwerte, auch wenn sie noch nicht abgeholt wurden.
    pub retention_hours: u32,
    /// Globaler Schalter für Remote-Updates, überstimmt jeden Pairing-Scope.
    pub allow_updates: bool,
    /// Optionaler Anzeigename statt des Hostnamens.
    pub name: Option<String>,
    /// Ablage für Datenbank, Zertifikat und Schlüssel.
    pub data_dir: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            listen: SocketAddr::from(([0, 0, 0, 0], fy_protocol::DEFAULT_SCOUT_PORT)),
            sample_interval_secs: 10,
            retention_hours: 24,
            allow_updates: true,
            name: None,
            data_dir: PathBuf::from("/var/lib/fyscout"),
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
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                crate::log::warn(format_args!(
                    "{} nicht gefunden, verwende Defaults",
                    path.display()
                ));
                Config::default()
            }
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), String> {
        if !(1..=3600).contains(&self.sample_interval_secs) {
            return Err("sample_interval_secs muss zwischen 1 und 3600 liegen".into());
        }
        if !(1..=24 * 365).contains(&self.retention_hours) {
            return Err("retention_hours muss zwischen 1 und 8760 liegen".into());
        }
        if self.name.as_deref().is_some_and(|n| n.trim().is_empty()) {
            return Err("name darf nicht leer sein".into());
        }
        Ok(())
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("scout.db")
    }

    pub fn retention_ms(&self) -> i64 {
        i64::from(self.retention_hours) * 3_600_000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_config_parses() {
        let text = include_str!("../../../packaging/config.toml");
        let config: Config = toml::from_str(text).unwrap();
        config.validate().unwrap();
        assert_eq!(config.listen.port(), 7443);
    }

    #[test]
    fn partial_config_uses_defaults() {
        let config: Config = toml::from_str("retention_hours = 6").unwrap();
        assert_eq!(config.retention_hours, 6);
        assert_eq!(config.sample_interval_secs, 10);
    }

    #[test]
    fn unknown_fields_are_rejected() {
        assert!(toml::from_str::<Config>("retention_hour = 6").is_err());
    }

    #[test]
    fn invalid_values_are_rejected() {
        let config: Config = toml::from_str("sample_interval_secs = 0").unwrap();
        assert!(config.validate().is_err());
    }
}
