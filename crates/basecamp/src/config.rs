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
    /// Adresse der Web-UI und REST-API. Default nur lokal erreichbar: Für Zugriff von außen
    /// gehört HTTPS davor – eingebaut (`tls_cert`/`tls_key`, `tls_self_signed`) oder per Proxy.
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
    /// Default: `<data_dir>/scout`. Neben jedem Binary liegt dessen Signatur `fyscout.sig`.
    pub scout_dir: Option<PathBuf>,
    /// HTTPS direkt im Basecamp: Zertifikatskette als PEM (Server-Zertifikat zuerst, z. B.
    /// certbots `fullchain.pem`). Nur zusammen mit `tls_key`.
    pub tls_cert: Option<PathBuf>,
    /// Privater Schlüssel zu `tls_cert` als PEM (z. B. `privkey.pem`).
    pub tls_key: Option<PathBuf>,
    /// HTTPS mit einem selbstsignierten Zertifikat, das beim ersten Start in `data_dir`
    /// entsteht. Für das LAN; Browser warnen, bis man dem Zertifikat vertraut.
    pub tls_self_signed: bool,
    /// Scouts automatisch auf den neuesten Build aus `scout_dir` aktualisieren, sobald sie mit
    /// älterem Build abgefragt werden (nur mit Scope `update`). Default: aus, Updates per Web-UI.
    pub auto_update_scouts: bool,
}

/// Woher das Zertifikat für eingebautes HTTPS kommt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TlsSource {
    Files { cert: PathBuf, key: PathBuf },
    SelfSigned,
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
            tls_cert: None,
            tls_key: None,
            tls_self_signed: false,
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
        for (key, days) in [
            ("retention_days", self.retention_days),
            ("retention_minute_days", self.retention_minute_days),
            ("retention_hour_days", self.retention_hour_days),
        ] {
            if !(1..=3650).contains(&days) {
                return Err(format!("{key} muss zwischen 1 und 3650 liegen"));
            }
        }
        match (&self.tls_cert, &self.tls_key) {
            (Some(_), None) => return Err("tls_cert braucht auch tls_key".into()),
            (None, Some(_)) => return Err("tls_key braucht auch tls_cert".into()),
            (Some(_), Some(_)) if self.tls_self_signed => {
                return Err(
                    "tls_self_signed und tls_cert/tls_key schließen sich aus – eines entfernen"
                        .into(),
                );
            }
            _ => {}
        }
        for (key, path) in [("tls_cert", &self.tls_cert), ("tls_key", &self.tls_key)] {
            if path.as_ref().is_some_and(|p| p.as_os_str().is_empty()) {
                return Err(format!("{key} darf nicht leer sein"));
            }
        }
        Ok(())
    }

    /// Eingebautes HTTPS, falls konfiguriert.
    pub fn tls(&self) -> Option<TlsSource> {
        match (&self.tls_cert, &self.tls_key) {
            (Some(cert), Some(key)) => Some(TlsSource::Files {
                cert: cert.clone(),
                key: key.clone(),
            }),
            _ if self.tls_self_signed => Some(TlsSource::SelfSigned),
            _ => None,
        }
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
            assert!(!config.auto_update_scouts, "Auto-Update ist Opt-in");
        }
    }

    /// Die auskommentierten HTTPS-Beispiele in den Vorlagen müssen gültig sein.
    #[test]
    fn packaged_tls_examples_parse() {
        for text in [
            include_str!("../../../packaging/basecamp.toml"),
            include_str!("../../../packaging/basecamp.docker.toml"),
        ] {
            // Zeilen wie `# tls_cert = "…"` einkommentieren.
            let uncomment = |keys: &[&str]| -> Config {
                let text: Vec<&str> = text
                    .lines()
                    .map(|line| match line.strip_prefix("# ") {
                        Some(rest) if keys.iter().any(|k| rest.starts_with(&format!("{k} ="))) => {
                            rest
                        }
                        _ => line,
                    })
                    .collect();
                let config: Config = toml::from_str(&text.join("\n")).unwrap();
                config.validate().unwrap();
                config
            };
            let files = uncomment(&["tls_cert", "tls_key"]);
            assert!(matches!(files.tls(), Some(TlsSource::Files { .. })));
            let self_signed = uncomment(&["tls_self_signed"]);
            assert_eq!(self_signed.tls(), Some(TlsSource::SelfSigned));
        }
    }

    #[test]
    fn tls_settings() {
        let parse = |text: &str| -> Result<Config, String> {
            let config: Config = toml::from_str(text).map_err(|e| e.to_string())?;
            config.validate().map(|()| config)
        };
        assert_eq!(parse("").unwrap().tls(), None);
        assert_eq!(parse("tls_self_signed = false").unwrap().tls(), None);
        assert_eq!(
            parse("tls_self_signed = true").unwrap().tls(),
            Some(TlsSource::SelfSigned)
        );
        assert_eq!(
            parse("tls_cert = \"/c/fullchain.pem\"\ntls_key = \"/c/privkey.pem\"")
                .unwrap()
                .tls(),
            Some(TlsSource::Files {
                cert: "/c/fullchain.pem".into(),
                key: "/c/privkey.pem".into()
            })
        );
        assert!(parse("tls_cert = \"/c/fullchain.pem\"").is_err());
        assert!(parse("tls_key = \"/c/privkey.pem\"").is_err());
        assert!(parse("tls_cert = \"\"\ntls_key = \"/c/privkey.pem\"").is_err());
        assert!(
            parse("tls_cert = \"a.pem\"\ntls_key = \"b.pem\"\ntls_self_signed = true").is_err()
        );
        assert!(parse("tls_self_signed = \"ja\"").is_err());
        assert!(parse("tls = true").is_err());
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
