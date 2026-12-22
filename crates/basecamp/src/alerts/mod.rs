//! Alarme: Regeln, Auswertung, Verlauf und Benachrichtigungen.
//!
//! - **Regeln** (`alert_rules`) beschreiben eine Bedingung (Metrik, Vergleich, Schwelle, Mindestdauer)
//!   für alle Scouts, die Scouts mit einem Tag oder einen einzelnen Scout.
//! - **Auswertung** ([`eval::Engine`]): ein Hintergrund-Task prüft die Regeln im Abfragetakt gegen
//!   die gespeicherten Messwerte – nach deren Zeitstempel, nicht nach der Ankunftszeit. Holt ein
//!   Scout nach einem Ausfall gepufferte Werte nach, werden sie in der richtigen Reihenfolge
//!   ausgewertet. Zustände: unauffällig → ausstehend (Bedingung erfüllt, Mindestdauer läuft) →
//!   ausgelöst → behoben (mit Hysterese und Beruhigungszeit, damit Werte um die Schwelle herum
//!   nicht ständig Alarme erzeugen).
//! - **Verlauf** (`alert_events`): ein Eintrag je Alarm mit Beginn, Ende, Spitzen- und letztem Wert.
//! - **Benachrichtigungen** ([`notify`]): Webhook (JSON), ntfy, Discord, Slack und Gotify; beim
//!   Auslösen und beim Beheben, mit Wiederholungen bei Fehlern.

pub mod api;
pub mod eval;
mod http;
pub mod notify;
pub mod store;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::store::Db;
use crate::{log, now_ms};

/// Gemessene Größe, auf die sich eine Regel bezieht.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    /// CPU-Auslastung in %
    Cpu,
    /// RAM-Belegung in %
    Mem,
    /// Swap-Belegung in % (nur mit Swap)
    Swap,
    /// Belegung eines Dateisystems in % (wie `df`)
    Disk,
    /// Load (1 Minute) je CPU-Kern
    Load,
    /// Kein Kontakt zum Scout seit der Mindestdauer
    Offline,
    /// Abruffehler (z. B. geändertes Zertifikat)
    Error,
}

impl Metric {
    pub const ALL: [Metric; 7] = [
        Metric::Cpu,
        Metric::Mem,
        Metric::Swap,
        Metric::Disk,
        Metric::Load,
        Metric::Offline,
        Metric::Error,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Metric::Cpu => "cpu",
            Metric::Mem => "mem",
            Metric::Swap => "swap",
            Metric::Disk => "disk",
            Metric::Load => "load",
            Metric::Offline => "offline",
            Metric::Error => "error",
        }
    }

    pub fn parse(s: &str) -> Option<Metric> {
        Metric::ALL.into_iter().find(|m| m.as_str() == s)
    }

    /// Regeln mit Schwellenwert auf Messwerten (alles außer offline und Fehler).
    pub fn has_threshold(self) -> bool {
        !matches!(self, Metric::Offline | Metric::Error)
    }

    pub fn is_percent(self) -> bool {
        matches!(
            self,
            Metric::Cpu | Metric::Mem | Metric::Swap | Metric::Disk
        )
    }

    /// Bezeichnung für Benachrichtigungen.
    pub fn label(self) -> &'static str {
        match self {
            Metric::Cpu => "CPU",
            Metric::Mem => "RAM",
            Metric::Swap => "Swap",
            Metric::Disk => "Disk",
            Metric::Load => "Load je Kern",
            Metric::Offline => "Offline",
            Metric::Error => "Abruffehler",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Comparison {
    Above,
    Below,
}

impl Comparison {
    pub fn as_str(self) -> &'static str {
        match self {
            Comparison::Above => "above",
            Comparison::Below => "below",
        }
    }

    pub fn parse(s: &str) -> Option<Comparison> {
        match s {
            "above" => Some(Comparison::Above),
            "below" => Some(Comparison::Below),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Comparison::Above => "über",
            Comparison::Below => "unter",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Warning,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Warning => "warning",
            Severity::Critical => "critical",
        }
    }

    pub fn parse(s: &str) -> Option<Severity> {
        match s {
            "warning" => Some(Severity::Warning),
            "critical" => Some(Severity::Critical),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Severity::Warning => "Warnung",
            Severity::Critical => "Kritisch",
        }
    }
}

/// Welche Abruffehler eine Fehler-Regel meint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// Jeder Abruffehler
    Any,
    /// Zertifikat des Scouts passt nicht zum gepinnten Fingerprint
    Certificate,
    /// Scout spricht eine andere Protokollversion
    Protocol,
}

impl ErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::Any => "any",
            ErrorKind::Certificate => "certificate",
            ErrorKind::Protocol => "protocol",
        }
    }

    pub fn parse(s: &str) -> Option<ErrorKind> {
        match s {
            "any" => Some(ErrorKind::Any),
            "certificate" => Some(ErrorKind::Certificate),
            "protocol" => Some(ErrorKind::Protocol),
            _ => None,
        }
    }

    /// Ordnet eine Fehlermeldung des Pollers zu (Texte aus `client.rs` und `poller.rs`).
    pub fn matches(self, error: &str) -> bool {
        match self {
            ErrorKind::Any => true,
            ErrorKind::Certificate => error.contains("Zertifikat des Scouts hat sich geändert"),
            ErrorKind::Protocol => error.contains("spricht Protokoll"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ErrorKind::Any => "Abruffehler",
            ErrorKind::Certificate => "Zertifikat geändert",
            ErrorKind::Protocol => "Protokoll inkompatibel",
        }
    }
}

/// Für welche Scouts eine Regel gilt.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    All,
    Tag(String),
    Scout(i64),
}

impl Scope {
    pub fn matches(&self, scout_id: i64, tags: &[String]) -> bool {
        match self {
            Scope::All => true,
            Scope::Tag(tag) => tags.iter().any(|t| t == tag),
            Scope::Scout(id) => *id == scout_id,
        }
    }
}

/// Eine Alarmregel.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub id: i64,
    pub name: String,
    pub metric: Metric,
    /// Nur Disk: bestimmter Mountpoint; `None` = jeder Mount einzeln.
    pub mount: Option<String>,
    /// Nur Fehler-Regeln.
    pub error_kind: Option<ErrorKind>,
    pub comparison: Comparison,
    pub threshold: f64,
    /// Bedingung muss so lange ununterbrochen erfüllt sein; bei offline: so lange kein Kontakt.
    pub duration_min: u32,
    pub scope: Scope,
    pub severity: Severity,
    pub enabled: bool,
    /// Benachrichtigungen senden; ohne erscheinen Alarme nur in der Web-UI.
    pub notify: bool,
    pub created_ms: i64,
    pub updated_ms: i64,
}

impl Rule {
    /// Alles, was die Auswertung beeinflusst. Ändert sich davon etwas, beginnt die Regel von vorn
    /// (laufende Alarme werden beendet); Name, Schwere und Benachrichtigung ändern nichts daran.
    pub fn signature(&self) -> RuleSignature {
        RuleSignature {
            metric: self.metric,
            mount: self.mount.clone(),
            error_kind: self.error_kind,
            comparison: self.comparison,
            threshold_bits: self.threshold.to_bits(),
            duration_min: self.duration_min,
            scope: self.scope.clone(),
        }
    }

    pub fn duration_ms(&self) -> i64 {
        i64::from(self.duration_min) * 60_000
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignature {
    metric: Metric,
    mount: Option<String>,
    error_kind: Option<ErrorKind>,
    comparison: Comparison,
    threshold_bits: u64,
    duration_min: u32,
    scope: Scope,
}

/// Wie lange beendete Alarme im Verlauf bleiben.
pub const HISTORY_DAYS: i64 = 90;
const CLEANUP_EVERY: Duration = Duration::from_secs(3600);

/// Alarm-Subsystem: Auswertung und Versand. Wird einmal beim Start angelegt.
pub struct Alerts {
    db: Db,
    engine: Arc<Mutex<eval::Engine>>,
    pub notifier: notify::Notifier,
    interval: Duration,
}

impl Alerts {
    /// `poll_interval`: Abfragetakt der Scouts; die Auswertung läuft im selben Takt (5–30 s), und
    /// „offline“ greift frühestens nach drei verpassten Abfragen.
    pub fn new(db: Db, poll_interval: Duration) -> Result<Arc<Alerts>, String> {
        let poll_ms = i64::try_from(poll_interval.as_millis()).unwrap_or(i64::MAX);
        Ok(Arc::new(Alerts {
            notifier: notify::Notifier::start(db.clone())?,
            db,
            engine: Arc::new(Mutex::new(eval::Engine::new(now_ms(), poll_ms))),
            interval: poll_interval.clamp(Duration::from_secs(5), Duration::from_secs(30)),
        }))
    }

    /// Wertet die Regeln im Takt aus und räumt stündlich den Verlauf auf.
    pub async fn run(self: Arc<Self>) {
        let mut ticker = tokio::time::interval(self.interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last_cleanup: Option<tokio::time::Instant> = None;
        loop {
            ticker.tick().await;
            self.tick().await;
            if last_cleanup.is_none_or(|t| t.elapsed() >= CLEANUP_EVERY) {
                last_cleanup = Some(tokio::time::Instant::now());
                let cutoff = now_ms() - HISTORY_DAYS * 86_400_000;
                match self
                    .db
                    .write(move |s| store::cleanup_events(&s.conn, cutoff))
                    .await
                {
                    Ok(0) => {}
                    Ok(n) => log::info(format_args!("{n} alte Alarme aus dem Verlauf gelöscht")),
                    Err(e) => log::error(format_args!("Alarm-Verlauf aufräumen: {e}")),
                }
            }
        }
    }

    async fn tick(&self) {
        let engine = self.engine.clone();
        let now = now_ms();
        let result = self
            .db
            .write(move |s| {
                let mut engine = engine.lock().unwrap_or_else(|e| e.into_inner());
                tick_once(&mut engine, &mut s.conn, now)
            })
            .await;
        match result {
            Ok(events) => {
                for (event, kind) in events {
                    self.notifier.alert(kind, event).await;
                }
            }
            Err(e) => log::error(format_args!("Alarme auswerten: {e}")),
        }
    }
}

/// Ein Durchlauf der Auswertung in einer Transaktion; liefert die zu verschickenden Alarme.
///
/// Die Auswertung ändert ihren Zustand (Phasen, Cursor, „benachrichtigt“) schon während des
/// Durchlaufs. Scheitert ein Schritt oder der Commit, rollt nur die Datenbank zurück – der Zustand
/// im Speicher wird deshalb verworfen und im nächsten Durchlauf aus der Datenbank neu aufgebaut.
/// Benachrichtigungen gibt es nur nach erfolgreichem Commit.
pub(crate) fn tick_once(
    engine: &mut eval::Engine,
    conn: &mut rusqlite::Connection,
    now: i64,
) -> crate::store::Result<Vec<(store::AlertEvent, notify::NoticeKind)>> {
    let result = (|| {
        let tx = conn.transaction()?;
        let notices = engine.tick(&tx, now)?;
        let events = notices
            .iter()
            .filter_map(|(id, kind)| {
                store::event(&tx, *id)
                    .transpose()
                    .map(|e| e.map(|e| (e, *kind)))
            })
            .collect::<crate::store::Result<Vec<_>>>()?;
        tx.commit()?;
        Ok(events)
    })();
    if result.is_err() {
        engine.reset();
    }
    result
}
