//! Tabellen und Abfragen der Alarme. Die Funktionen arbeiten auf einer `Connection`, damit die
//! Auswertung alles in einer Transaktion erledigen kann.

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;

use super::notify::ChannelKind;
use super::{Comparison, ErrorKind, Metric, Rule, Scope, Severity};
use crate::store::Result;

/// Regeln, Kanäle und Verlauf, dazu sinnvolle Standardregeln.
pub const SCHEMA: &str = "
-- AUTOINCREMENT: IDs gelöschter Regeln kommen nie wieder. Sonst hielte die Auswertung eine neu
-- angelegte, gleich lautende Regel für die gelöschte und führte deren Zustand fort.
CREATE TABLE alert_rules (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    name           TEXT NOT NULL,
    -- cpu | mem | swap | disk | load | offline | error
    metric         TEXT NOT NULL,
    -- Nur disk: bestimmter Mountpoint, NULL = jeder Mount einzeln
    mount          TEXT,
    -- Nur error: any | certificate | protocol
    error_kind     TEXT,
    -- above | below
    comparison     TEXT NOT NULL DEFAULT 'above',
    threshold      REAL NOT NULL DEFAULT 0,
    -- So lange muss die Bedingung ununterbrochen gelten (offline: so lange kein Kontakt)
    duration_min   INTEGER NOT NULL DEFAULT 0,
    -- all | tag | scout
    scope          TEXT NOT NULL DEFAULT 'all',
    scope_tag      TEXT,
    scope_scout_id INTEGER REFERENCES scouts (id) ON DELETE CASCADE,
    -- warning | critical
    severity       TEXT NOT NULL DEFAULT 'warning',
    enabled        INTEGER NOT NULL DEFAULT 1,
    notify         INTEGER NOT NULL DEFAULT 1,
    created_ms     INTEGER NOT NULL,
    updated_ms     INTEGER NOT NULL
) STRICT;

-- AUTOINCREMENT auch bei Kanälen und Alarmen: Die Zustellung ordnet Meldungen je Alarm- und
-- Kanal-ID; gelöschte Kanäle und aufgeräumte Alarme dürfen ihre IDs nicht weitergeben.
CREATE TABLE alert_channels (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    name          TEXT NOT NULL,
    -- webhook | ntfy | discord | slack | gotify
    kind          TEXT NOT NULL,
    -- Enthält oft ein Geheimnis (Discord/Slack); die API zeigt sie nur gekürzt.
    url           TEXT NOT NULL,
    token         TEXT,
    enabled       INTEGER NOT NULL DEFAULT 1,
    min_severity  TEXT NOT NULL DEFAULT 'warning',
    created_ms    INTEGER NOT NULL,
    last_ok_ms    INTEGER,
    last_error    TEXT,
    last_error_ms INTEGER
) STRICT;

-- Ein Eintrag je Alarm. Regel-Angaben werden kopiert, damit der Verlauf auch nach dem Ändern
-- oder Löschen der Regel lesbar bleibt.
CREATE TABLE alert_events (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    rule_id         INTEGER REFERENCES alert_rules (id) ON DELETE SET NULL,
    rule_name       TEXT NOT NULL,
    metric          TEXT NOT NULL,
    severity        TEXT NOT NULL,
    comparison      TEXT NOT NULL,
    threshold       REAL NOT NULL,
    duration_min    INTEGER NOT NULL,
    scout_id        INTEGER NOT NULL REFERENCES scouts (id) ON DELETE CASCADE,
    -- Mountpoint bei Disk-Regeln, sonst ''
    subject         TEXT NOT NULL DEFAULT '',
    -- Beginn der Bedingung (Zeitstempel der Messwerte)
    started_ms      INTEGER NOT NULL,
    -- Mindestdauer erreicht, Alarm ausgelöst
    fired_ms        INTEGER NOT NULL,
    ended_ms        INTEGER,
    -- resolved | rule_changed | rule_disabled | rule_deleted | out_of_scope | vanished
    end_reason      TEXT,
    value           REAL,
    peak            REAL,
    detail          TEXT,
    -- Benachrichtigung über das Auslösen verschickt
    notified        INTEGER NOT NULL DEFAULT 0,
    acknowledged_ms INTEGER,
    acknowledged_by TEXT
) STRICT;

CREATE INDEX alert_events_active ON alert_events (id) WHERE ended_ms IS NULL;
CREATE INDEX alert_events_by_started ON alert_events (started_ms);
CREATE INDEX alert_events_by_scout ON alert_events (scout_id, started_ms);
CREATE INDEX alert_events_by_rule ON alert_events (rule_id);
CREATE INDEX alert_rules_by_scout ON alert_rules (scope_scout_id);

INSERT INTO alert_rules
    (name, metric, mount, error_kind, comparison, threshold, duration_min, severity,
     created_ms, updated_ms)
VALUES
    ('Scout offline', 'offline', NULL, NULL, 'above', 0, 5, 'critical',
     unixepoch() * 1000, unixepoch() * 1000),
    ('Zertifikat des Scouts geändert', 'error', NULL, 'certificate', 'above', 0, 0, 'critical',
     unixepoch() * 1000, unixepoch() * 1000),
    ('Disk fast voll', 'disk', NULL, NULL, 'above', 90, 0, 'critical',
     unixepoch() * 1000, unixepoch() * 1000),
    ('CPU dauerhaft hoch', 'cpu', NULL, NULL, 'above', 90, 10, 'warning',
     unixepoch() * 1000, unixepoch() * 1000),
    ('RAM dauerhaft hoch', 'mem', NULL, NULL, 'above', 90, 10, 'warning',
     unixepoch() * 1000, unixepoch() * 1000);
";

// ---------------------------------------------------------------------------------------------
// Regeln

const RULE_COLUMNS: &str =
    "id, name, metric, mount, error_kind, comparison, threshold, duration_min,
    scope, scope_tag, scope_scout_id, severity, enabled, notify, created_ms, updated_ms";

fn invalid(column: usize, what: &str, value: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        column,
        rusqlite::types::Type::Text,
        format!("unbekannter Wert für {what}: {value:?}").into(),
    )
}

fn rule_from_row(r: &Row<'_>) -> rusqlite::Result<Rule> {
    let metric: String = r.get(2)?;
    let error_kind: Option<String> = r.get(4)?;
    let comparison: String = r.get(5)?;
    let scope: String = r.get(8)?;
    let severity: String = r.get(11)?;
    let scope = match scope.as_str() {
        "tag" => Scope::Tag(r.get::<_, Option<String>>(9)?.unwrap_or_default()),
        "scout" => Scope::Scout(r.get::<_, Option<i64>>(10)?.unwrap_or_default()),
        _ => Scope::All,
    };
    Ok(Rule {
        id: r.get(0)?,
        name: r.get(1)?,
        metric: Metric::parse(&metric).ok_or_else(|| invalid(2, "metric", &metric))?,
        mount: r.get(3)?,
        error_kind: error_kind.as_deref().and_then(ErrorKind::parse),
        comparison: Comparison::parse(&comparison)
            .ok_or_else(|| invalid(5, "comparison", &comparison))?,
        threshold: r.get(6)?,
        duration_min: r.get(7)?,
        scope,
        severity: Severity::parse(&severity).ok_or_else(|| invalid(11, "severity", &severity))?,
        enabled: r.get(12)?,
        notify: r.get(13)?,
        created_ms: r.get(14)?,
        updated_ms: r.get(15)?,
    })
}

pub fn rules(conn: &Connection) -> Result<Vec<Rule>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {RULE_COLUMNS} FROM alert_rules ORDER BY id"
    ))?;
    let rows = stmt.query_map([], rule_from_row)?;
    rows.collect()
}

pub fn rule(conn: &Connection, id: i64) -> Result<Option<Rule>> {
    conn.prepare_cached(&format!(
        "SELECT {RULE_COLUMNS} FROM alert_rules WHERE id = ?1"
    ))?
    .query_row([id], rule_from_row)
    .optional()
}

fn scope_columns(scope: &Scope) -> (&'static str, Option<&str>, Option<i64>) {
    match scope {
        Scope::All => ("all", None, None),
        Scope::Tag(tag) => ("tag", Some(tag.as_str()), None),
        Scope::Scout(id) => ("scout", None, Some(*id)),
    }
}

/// Legt die Regel an; `id`, `created_ms` und `updated_ms` werden ignoriert bzw. gesetzt.
pub fn insert_rule(conn: &Connection, rule: &Rule, now_ms: i64) -> Result<i64> {
    let (scope, tag, scout) = scope_columns(&rule.scope);
    conn.execute(
        "INSERT INTO alert_rules (name, metric, mount, error_kind, comparison, threshold,
            duration_min, scope, scope_tag, scope_scout_id, severity, enabled, notify,
            created_ms, updated_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)",
        params![
            rule.name,
            rule.metric.as_str(),
            rule.mount,
            rule.error_kind.map(ErrorKind::as_str),
            rule.comparison.as_str(),
            rule.threshold,
            rule.duration_min,
            scope,
            tag,
            scout,
            rule.severity.as_str(),
            rule.enabled,
            rule.notify,
            now_ms,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// `false`, wenn es die Regel nicht gibt.
pub fn update_rule(conn: &Connection, rule: &Rule, now_ms: i64) -> Result<bool> {
    let (scope, tag, scout) = scope_columns(&rule.scope);
    Ok(conn.execute(
        "UPDATE alert_rules SET name = ?2, metric = ?3, mount = ?4, error_kind = ?5,
            comparison = ?6, threshold = ?7, duration_min = ?8, scope = ?9, scope_tag = ?10,
            scope_scout_id = ?11, severity = ?12, enabled = ?13, notify = ?14, updated_ms = ?15
         WHERE id = ?1",
        params![
            rule.id,
            rule.name,
            rule.metric.as_str(),
            rule.mount,
            rule.error_kind.map(ErrorKind::as_str),
            rule.comparison.as_str(),
            rule.threshold,
            rule.duration_min,
            scope,
            tag,
            scout,
            rule.severity.as_str(),
            rule.enabled,
            rule.notify,
            now_ms,
        ],
    )? > 0)
}

pub fn delete_rule(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn.execute("DELETE FROM alert_rules WHERE id = ?1", [id])? > 0)
}

/// Anzahl laufender Alarme je Regel.
pub fn active_counts(conn: &Connection) -> Result<Vec<(i64, i64)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT rule_id, COUNT(*) FROM alert_events
         WHERE ended_ms IS NULL AND rule_id IS NOT NULL GROUP BY rule_id",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

// ---------------------------------------------------------------------------------------------
// Kanäle

#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub id: i64,
    pub name: String,
    pub kind: ChannelKind,
    pub url: String,
    pub token: Option<String>,
    pub enabled: bool,
    pub min_severity: Severity,
    pub created_ms: i64,
    pub last_ok_ms: Option<i64>,
    pub last_error: Option<String>,
    pub last_error_ms: Option<i64>,
}

const CHANNEL_COLUMNS: &str = "id, name, kind, url, token, enabled, min_severity, created_ms,
    last_ok_ms, last_error, last_error_ms";

fn channel_from_row(r: &Row<'_>) -> rusqlite::Result<Channel> {
    let kind: String = r.get(2)?;
    let severity: String = r.get(6)?;
    Ok(Channel {
        id: r.get(0)?,
        name: r.get(1)?,
        kind: ChannelKind::parse(&kind).ok_or_else(|| invalid(2, "kind", &kind))?,
        url: r.get(3)?,
        token: r.get(4)?,
        enabled: r.get(5)?,
        min_severity: Severity::parse(&severity)
            .ok_or_else(|| invalid(6, "min_severity", &severity))?,
        created_ms: r.get(7)?,
        last_ok_ms: r.get(8)?,
        last_error: r.get(9)?,
        last_error_ms: r.get(10)?,
    })
}

pub fn channels(conn: &Connection) -> Result<Vec<Channel>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {CHANNEL_COLUMNS} FROM alert_channels ORDER BY id"
    ))?;
    let rows = stmt.query_map([], channel_from_row)?;
    rows.collect()
}

pub fn channel(conn: &Connection, id: i64) -> Result<Option<Channel>> {
    conn.prepare_cached(&format!(
        "SELECT {CHANNEL_COLUMNS} FROM alert_channels WHERE id = ?1"
    ))?
    .query_row([id], channel_from_row)
    .optional()
}

pub fn insert_channel(conn: &Connection, c: &Channel, now_ms: i64) -> Result<i64> {
    conn.execute(
        "INSERT INTO alert_channels (name, kind, url, token, enabled, min_severity, created_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            c.name,
            c.kind.as_str(),
            c.url,
            c.token,
            c.enabled,
            c.min_severity.as_str(),
            now_ms
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Ändert die Einstellungen; der Zustellstatus bleibt.
pub fn update_channel(conn: &Connection, c: &Channel) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE alert_channels SET name = ?2, url = ?3, token = ?4, enabled = ?5,
            min_severity = ?6,
            -- Neue Adresse: alter Fehler gilt nicht mehr
            last_error = CASE WHEN url = ?3 AND token IS ?4 THEN last_error END,
            last_error_ms = CASE WHEN url = ?3 AND token IS ?4 THEN last_error_ms END
         WHERE id = ?1",
        params![
            c.id,
            c.name,
            c.url,
            c.token,
            c.enabled,
            c.min_severity.as_str()
        ],
    )? > 0)
}

pub fn delete_channel(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn.execute("DELETE FROM alert_channels WHERE id = ?1", [id])? > 0)
}

/// Ergebnis der letzten Zustellung (nach allen Wiederholungen).
pub fn record_delivery(
    conn: &Connection,
    id: i64,
    result: &std::result::Result<(), String>,
    now_ms: i64,
) -> Result<()> {
    match result {
        Ok(()) => conn.execute(
            "UPDATE alert_channels SET last_ok_ms = ?2, last_error = NULL, last_error_ms = NULL
             WHERE id = ?1",
            params![id, now_ms],
        )?,
        Err(e) => conn.execute(
            "UPDATE alert_channels SET last_error = ?2, last_error_ms = ?3 WHERE id = ?1",
            params![id, e, now_ms],
        )?,
    };
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Verlauf

/// Ein Alarm, wie API und Benachrichtigungen ihn sehen.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AlertEvent {
    pub id: i64,
    /// `null`, wenn die Regel inzwischen gelöscht ist.
    pub rule_id: Option<i64>,
    pub rule_name: String,
    pub metric: Metric,
    pub severity: Severity,
    pub comparison: Comparison,
    pub threshold: f64,
    pub duration_min: u32,
    pub scout_id: i64,
    pub scout_name: String,
    /// Mountpoint bei Disk-Regeln.
    pub subject: Option<String>,
    pub started_ms: i64,
    pub fired_ms: i64,
    /// `null` = läuft noch.
    pub ended_ms: Option<i64>,
    pub end_reason: Option<String>,
    /// Letzter Wert; bei offline: Minuten ohne Kontakt.
    pub value: Option<f64>,
    /// Höchster (bei „unter“: niedrigster) Wert während des Alarms.
    pub peak: Option<f64>,
    /// Fehlermeldung bei Fehler-Regeln.
    pub detail: Option<String>,
    pub notified: bool,
    pub acknowledged_ms: Option<i64>,
    pub acknowledged_by: Option<String>,
}

/// Anzeigename wie in `store.rs`: eigener Name › gemeldeter Name › Hostname › Adresse.
const SCOUT_NAME: &str = "COALESCE(s.display_name, s.reported_name, s.hostname, s.address)";

fn event_select() -> String {
    format!(
        "SELECT e.id, e.rule_id, e.rule_name, e.metric, e.severity, e.comparison, e.threshold,
                e.duration_min, e.scout_id, {SCOUT_NAME}, e.subject, e.started_ms, e.fired_ms,
                e.ended_ms, e.end_reason, e.value, e.peak, e.detail, e.notified,
                e.acknowledged_ms, e.acknowledged_by
         FROM alert_events e JOIN scouts s ON s.id = e.scout_id"
    )
}

fn event_from_row(r: &Row<'_>) -> rusqlite::Result<AlertEvent> {
    let metric: String = r.get(3)?;
    let severity: String = r.get(4)?;
    let comparison: String = r.get(5)?;
    let subject: String = r.get(10)?;
    Ok(AlertEvent {
        id: r.get(0)?,
        rule_id: r.get(1)?,
        rule_name: r.get(2)?,
        metric: Metric::parse(&metric).ok_or_else(|| invalid(3, "metric", &metric))?,
        severity: Severity::parse(&severity).ok_or_else(|| invalid(4, "severity", &severity))?,
        comparison: Comparison::parse(&comparison)
            .ok_or_else(|| invalid(5, "comparison", &comparison))?,
        threshold: r.get(6)?,
        duration_min: r.get(7)?,
        scout_id: r.get(8)?,
        scout_name: r.get(9)?,
        subject: (!subject.is_empty()).then_some(subject),
        started_ms: r.get(11)?,
        fired_ms: r.get(12)?,
        ended_ms: r.get(13)?,
        end_reason: r.get(14)?,
        value: r.get(15)?,
        peak: r.get(16)?,
        detail: r.get(17)?,
        notified: r.get(18)?,
        acknowledged_ms: r.get(19)?,
        acknowledged_by: r.get(20)?,
    })
}

pub fn event(conn: &Connection, id: i64) -> Result<Option<AlertEvent>> {
    conn.prepare_cached(&format!("{} WHERE e.id = ?1", event_select()))?
        .query_row([id], event_from_row)
        .optional()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EventState {
    Active,
    Ended,
    #[default]
    All,
}

#[derive(Debug, Clone, Default)]
pub struct EventQuery {
    pub state: EventState,
    pub scout: Option<i64>,
    pub rule: Option<i64>,
    /// Alarme, die nach `from` endeten bzw. noch laufen
    pub from: Option<i64>,
    /// Alarme, die vor `to` begannen
    pub to: Option<i64>,
    pub limit: u32,
}

/// Alarme, neueste zuerst. Laufende stehen bei `All` vor beendeten.
pub fn events(conn: &Connection, q: &EventQuery) -> Result<Vec<AlertEvent>> {
    let state = match q.state {
        EventState::Active => "e.ended_ms IS NULL",
        EventState::Ended => "e.ended_ms IS NOT NULL",
        EventState::All => "1",
    };
    let sql = format!(
        "{} WHERE {state}
           AND (?1 IS NULL OR e.scout_id = ?1)
           AND (?2 IS NULL OR e.rule_id = ?2)
           AND (?3 IS NULL OR e.ended_ms IS NULL OR e.ended_ms >= ?3)
           AND (?4 IS NULL OR e.started_ms < ?4)
         ORDER BY e.ended_ms IS NOT NULL, e.started_ms DESC, e.id DESC
         LIMIT ?5",
        event_select()
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(
        params![q.scout, q.rule, q.from, q.to, q.limit],
        event_from_row,
    )?;
    rows.collect()
}

/// Laufender Alarm, wie die Auswertung ihn nach einem Neustart übernimmt.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveEvent {
    pub id: i64,
    pub rule_id: Option<i64>,
    pub scout_id: i64,
    pub subject: String,
    pub started_ms: i64,
    pub value: Option<f64>,
    pub peak: Option<f64>,
    pub notified: bool,
}

pub fn active_events(conn: &Connection) -> Result<Vec<ActiveEvent>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, rule_id, scout_id, subject, started_ms, value, peak, notified
         FROM alert_events WHERE ended_ms IS NULL ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(ActiveEvent {
            id: r.get(0)?,
            rule_id: r.get(1)?,
            scout_id: r.get(2)?,
            subject: r.get(3)?,
            started_ms: r.get(4)?,
            value: r.get(5)?,
            peak: r.get(6)?,
            notified: r.get(7)?,
        })
    })?;
    rows.collect()
}

/// Ein neuer Alarm (Regel-Angaben werden kopiert).
pub struct NewEvent<'a> {
    pub rule: &'a Rule,
    pub scout_id: i64,
    pub subject: &'a str,
    pub started_ms: i64,
    pub fired_ms: i64,
    pub value: f64,
    pub peak: f64,
    pub detail: Option<&'a str>,
}

pub fn insert_event(conn: &Connection, e: &NewEvent<'_>) -> Result<i64> {
    conn.prepare_cached(
        "INSERT INTO alert_events (rule_id, rule_name, metric, severity, comparison, threshold,
            duration_min, scout_id, subject, started_ms, fired_ms, value, peak, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
    )?
    .execute(params![
        e.rule.id,
        e.rule.name,
        e.rule.metric.as_str(),
        e.rule.severity.as_str(),
        e.rule.comparison.as_str(),
        e.rule.threshold,
        e.rule.duration_min,
        e.scout_id,
        e.subject,
        e.started_ms,
        e.fired_ms,
        e.value,
        e.peak,
        e.detail,
    ])?;
    Ok(conn.last_insert_rowid())
}

pub fn update_event(
    conn: &Connection,
    id: i64,
    value: f64,
    peak: f64,
    detail: Option<&str>,
) -> Result<()> {
    conn.prepare_cached(
        "UPDATE alert_events SET value = ?2, peak = ?3, detail = COALESCE(?4, detail)
         WHERE id = ?1 AND ended_ms IS NULL",
    )?
    .execute(params![id, value, peak, detail])?;
    Ok(())
}

pub fn end_event(
    conn: &Connection,
    id: i64,
    ended_ms: i64,
    reason: &str,
    value: Option<f64>,
) -> Result<()> {
    conn.prepare_cached(
        "UPDATE alert_events SET ended_ms = MAX(?2, started_ms), end_reason = ?3,
            value = COALESCE(?4, value)
         WHERE id = ?1 AND ended_ms IS NULL",
    )?
    .execute(params![id, ended_ms, reason, value])?;
    Ok(())
}

pub fn set_notified(conn: &Connection, id: i64) -> Result<()> {
    conn.prepare_cached("UPDATE alert_events SET notified = 1 WHERE id = ?1")?
        .execute([id])?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub enum AckOutcome {
    Done,
    NotFound,
    /// Alarm ist schon beendet.
    Ended,
}

/// Bestätigt einen laufenden Alarm (`by` = Konto) oder nimmt die Bestätigung zurück (`None`).
pub fn acknowledge(conn: &Connection, id: i64, ack: Option<(i64, &str)>) -> Result<AckOutcome> {
    let ended: Option<Option<i64>> = conn
        .query_row(
            "SELECT ended_ms FROM alert_events WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    match ended {
        None => return Ok(AckOutcome::NotFound),
        Some(Some(_)) => return Ok(AckOutcome::Ended),
        Some(None) => {}
    }
    conn.execute(
        "UPDATE alert_events SET acknowledged_ms = ?2, acknowledged_by = ?3 WHERE id = ?1",
        params![id, ack.map(|a| a.0), ack.map(|a| a.1)],
    )?;
    Ok(AckOutcome::Done)
}

/// Löscht beendete Alarme, die vor `cutoff_ms` endeten.
pub fn cleanup_events(conn: &Connection, cutoff_ms: i64) -> Result<usize> {
    conn.execute(
        "DELETE FROM alert_events WHERE ended_ms IS NOT NULL AND ended_ms < ?1",
        [cutoff_ms],
    )
}

// ---------------------------------------------------------------------------------------------
// Daten für die Auswertung

/// Was die Auswertung über einen Scout wissen muss.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoutState {
    pub id: i64,
    pub tags: Vec<String>,
    pub added_ms: i64,
    pub last_contact_ms: Option<i64>,
    pub last_error: Option<String>,
}

pub fn scout_states(conn: &Connection) -> Result<Vec<ScoutState>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, tags, added_ms, last_contact_ms, last_error FROM scouts ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        let tags: String = r.get(1)?;
        Ok(ScoutState {
            id: r.get(0)?,
            tags: serde_json::from_str(&tags).unwrap_or_default(),
            added_ms: r.get(2)?,
            last_contact_ms: r.get(3)?,
            last_error: r.get(4)?,
        })
    })?;
    rows.collect()
}

/// Ein Messwert, umgerechnet in die Größen der Regeln.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub ts_ms: i64,
    pub cpu: f64,
    pub mem: Option<f64>,
    pub swap: Option<f64>,
    /// Load (1 min) je Kern
    pub load: Option<f64>,
}

impl Point {
    pub fn get(&self, metric: Metric) -> Option<f64> {
        match metric {
            Metric::Cpu => Some(self.cpu),
            Metric::Mem => self.mem,
            Metric::Swap => self.swap,
            Metric::Load => self.load,
            Metric::Disk | Metric::Offline | Metric::Error => None,
        }
    }
}

/// Messwerte nach `after_ms`, älteste zuerst, höchstens `limit`.
pub fn points(conn: &Connection, scout: i64, after_ms: i64, limit: u32) -> Result<Vec<Point>> {
    let mut stmt = conn.prepare_cached(
        "SELECT ts_ms, cpu_pct,
                CASE WHEN mem_total > 0 THEN mem_used * 100.0 / mem_total END,
                CASE WHEN swap_total > 0 THEN swap_used * 100.0 / swap_total END,
                CASE WHEN cores > 0 THEN load1 / cores END
         FROM samples WHERE scout_id = ?1 AND ts_ms > ?2 ORDER BY ts_ms LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![scout, after_ms, limit], |r| {
        Ok(Point {
            ts_ms: r.get(0)?,
            cpu: r.get(1)?,
            mem: r.get(2)?,
            swap: r.get(3)?,
            load: r.get(4)?,
        })
    })?;
    rows.collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiskPoint {
    pub ts_ms: i64,
    pub mount: String,
    pub used_pct: f64,
}

/// Disk-Belegung nach `after_ms` wie `df`, älteste zuerst. Wird `limit` erreicht, fehlt der letzte
/// Zeitpunkt ganz, damit er beim nächsten Mal vollständig kommt.
pub fn disk_points(
    conn: &Connection,
    scout: i64,
    after_ms: i64,
    limit: u32,
) -> Result<Vec<DiskPoint>> {
    let mut stmt = conn.prepare_cached(
        "SELECT ts_ms, mount, used * 100.0 / (used + available)
         FROM disk_samples WHERE scout_id = ?1 AND ts_ms > ?2 AND used + available > 0
         ORDER BY ts_ms, mount LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![scout, after_ms, limit], |r| {
        Ok(DiskPoint {
            ts_ms: r.get(0)?,
            mount: r.get(1)?,
            used_pct: r.get(2)?,
        })
    })?;
    let mut out = rows.collect::<Result<Vec<_>>>()?;
    if out.len() >= limit as usize {
        if let Some(last) = out.last().map(|p| p.ts_ms) {
            out.retain(|p| p.ts_ms != last);
        }
    }
    Ok(out)
}
