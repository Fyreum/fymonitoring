//! Dauerhafter Speicher des Basecamps (SQLite): Scouts, Messwerte, Disk-Belegung sowie
//! Konten und Sitzungen der Web-UI.
//!
//! Messwerte sind über `(scout_id, ts_ms)` eindeutig. Doppelt gelieferte Seiten
//! (z. B. wenn ein Ack verloren ging) werden dadurch ignoriert, und eine Neuinstallation
//! des Scouts – dessen `seq` dann wieder bei 1 beginnt – überschreibt nichts.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fy_protocol::{Fingerprint, Sample, Scope, ScoutInfo};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;

pub use rusqlite::Error;
pub type Result<T> = std::result::Result<T, Error>;

const SCHEMA_VERSION: i32 = 6;

const SCHEMA_V1: &str = "
CREATE TABLE scouts (
    id                   INTEGER PRIMARY KEY,
    address              TEXT NOT NULL UNIQUE,
    -- Gepinnter Zertifikats-Fingerprint; NULL = beim ersten Kontakt übernehmen.
    fingerprint          TEXT,
    display_name         TEXT,
    tags                 TEXT NOT NULL DEFAULT '[]',
    added_ms             INTEGER NOT NULL,
    -- Vom Scout gemeldet (GET /v1/info):
    scout_uid            TEXT,
    hostname             TEXT,
    reported_name        TEXT,
    build                INTEGER,
    protocol             INTEGER,
    target               TEXT,
    scope                TEXT,
    updates_enabled      INTEGER,
    sample_interval_secs INTEGER,
    -- Abruf-Stand:
    last_seq             INTEGER NOT NULL DEFAULT 0,
    last_contact_ms      INTEGER,
    last_sample_ms       INTEGER,
    last_error           TEXT
) STRICT;

CREATE TABLE samples (
    scout_id      INTEGER NOT NULL REFERENCES scouts (id) ON DELETE CASCADE,
    ts_ms         INTEGER NOT NULL,
    cpu_pct       REAL NOT NULL,
    cores         INTEGER NOT NULL,
    mem_total     INTEGER NOT NULL,
    mem_used      INTEGER NOT NULL,
    mem_available INTEGER NOT NULL,
    swap_total    INTEGER NOT NULL,
    swap_used     INTEGER NOT NULL,
    load1         REAL,
    load5         REAL,
    load15        REAL,
    -- Summe über alle Interfaces, Bytes/s
    net_rx        INTEGER NOT NULL,
    net_tx        INTEGER NOT NULL,
    PRIMARY KEY (scout_id, ts_ms)
) STRICT, WITHOUT ROWID;

CREATE TABLE disk_samples (
    scout_id  INTEGER NOT NULL REFERENCES scouts (id) ON DELETE CASCADE,
    ts_ms     INTEGER NOT NULL,
    mount     TEXT NOT NULL,
    fs_type   TEXT NOT NULL,
    total     INTEGER NOT NULL,
    used      INTEGER NOT NULL,
    available INTEGER NOT NULL,
    PRIMARY KEY (scout_id, ts_ms, mount)
) STRICT, WITHOUT ROWID;
";

/// Konten der Web-UI. Sitzungen speichern nur den SHA-256 des Tokens, damit ein Blick in die
/// Datenbank (z. B. ein Backup) keine gültigen Sitzungen preisgibt.
const SCHEMA_V2: &str = "
CREATE TABLE users (
    id                  INTEGER PRIMARY KEY,
    name                TEXT NOT NULL UNIQUE COLLATE NOCASE,
    -- argon2id im PHC-Format
    password_hash       TEXT NOT NULL,
    created_ms          INTEGER NOT NULL,
    password_changed_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE sessions (
    token_hash   TEXT PRIMARY KEY,
    user_id      INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_ms   INTEGER NOT NULL,
    last_seen_ms INTEGER NOT NULL,
    expires_ms   INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE INDEX sessions_by_user ON sessions (user_id);
";

/// Verdichtete Messwerte für lange Zeiträume (siehe `rollup.rs`): je Scout und Minute, zehn
/// Minuten bzw. Stunde Mittel-, Minimal- und Höchstwerte. Prozentwerte als ganze Zehntelprozent,
/// Load in Hundertsteln, Netz in Byte/s – ganze Zahlen belegen in SQLite 1–4 statt 8 Byte.
///
/// `rollup_pending` merkt sich per Trigger jede Stunde, in die neue Rohwerte geschrieben wurden –
/// auch Stunden weit in der Vergangenheit, wenn ein Scout nach einem Ausfall seinen Puffer
/// liefert. Der Rollup-Task rechnet diese Stunden neu. Vorhandene Rohwerte werden beim Migrieren
/// vorgemerkt und so nachgetragen.
const SCHEMA_V3: &str = "
CREATE TABLE samples_1m (
    scout_id   INTEGER NOT NULL REFERENCES scouts (id) ON DELETE CASCADE,
    -- Beginn des Fensters
    ts_ms      INTEGER NOT NULL,
    -- Anzahl Rohwerte im Fenster (Gewicht beim weiteren Verdichten)
    n          INTEGER NOT NULL,
    cpu_avg    INTEGER NOT NULL,
    cpu_min    INTEGER NOT NULL,
    cpu_max    INTEGER NOT NULL,
    mem_avg    INTEGER,
    mem_min    INTEGER,
    mem_max    INTEGER,
    swap_avg   INTEGER,
    swap_max   INTEGER,
    load1_avg  INTEGER,
    load1_max  INTEGER,
    net_rx_avg INTEGER NOT NULL,
    net_rx_max INTEGER NOT NULL,
    net_tx_avg INTEGER NOT NULL,
    net_tx_max INTEGER NOT NULL,
    PRIMARY KEY (scout_id, ts_ms)
) STRICT, WITHOUT ROWID;

CREATE TABLE samples_1h (
    scout_id   INTEGER NOT NULL REFERENCES scouts (id) ON DELETE CASCADE,
    ts_ms      INTEGER NOT NULL,
    n          INTEGER NOT NULL,
    cpu_avg    INTEGER NOT NULL,
    cpu_min    INTEGER NOT NULL,
    cpu_max    INTEGER NOT NULL,
    mem_avg    INTEGER,
    mem_min    INTEGER,
    mem_max    INTEGER,
    swap_avg   INTEGER,
    swap_max   INTEGER,
    load1_avg  INTEGER,
    load1_max  INTEGER,
    net_rx_avg INTEGER NOT NULL,
    net_rx_max INTEGER NOT NULL,
    net_tx_avg INTEGER NOT NULL,
    net_tx_max INTEGER NOT NULL,
    PRIMARY KEY (scout_id, ts_ms)
) STRICT, WITHOUT ROWID;

CREATE TABLE samples_10m (
    scout_id   INTEGER NOT NULL REFERENCES scouts (id) ON DELETE CASCADE,
    ts_ms      INTEGER NOT NULL,
    n          INTEGER NOT NULL,
    cpu_avg    INTEGER NOT NULL,
    cpu_min    INTEGER NOT NULL,
    cpu_max    INTEGER NOT NULL,
    mem_avg    INTEGER,
    mem_min    INTEGER,
    mem_max    INTEGER,
    swap_avg   INTEGER,
    swap_max   INTEGER,
    load1_avg  INTEGER,
    load1_max  INTEGER,
    net_rx_avg INTEGER NOT NULL,
    net_rx_max INTEGER NOT NULL,
    net_tx_avg INTEGER NOT NULL,
    net_tx_max INTEGER NOT NULL,
    PRIMARY KEY (scout_id, ts_ms)
) STRICT, WITHOUT ROWID;

-- Belegung wie bei df in Zehntelprozent
CREATE TABLE disk_samples_1m (
    scout_id INTEGER NOT NULL REFERENCES scouts (id) ON DELETE CASCADE,
    ts_ms    INTEGER NOT NULL,
    mount    TEXT NOT NULL,
    n        INTEGER NOT NULL,
    used_avg INTEGER,
    used_max INTEGER,
    PRIMARY KEY (scout_id, ts_ms, mount)
) STRICT, WITHOUT ROWID;

CREATE TABLE disk_samples_10m (
    scout_id INTEGER NOT NULL REFERENCES scouts (id) ON DELETE CASCADE,
    ts_ms    INTEGER NOT NULL,
    mount    TEXT NOT NULL,
    n        INTEGER NOT NULL,
    used_avg INTEGER,
    used_max INTEGER,
    PRIMARY KEY (scout_id, ts_ms, mount)
) STRICT, WITHOUT ROWID;

CREATE TABLE disk_samples_1h (
    scout_id INTEGER NOT NULL REFERENCES scouts (id) ON DELETE CASCADE,
    ts_ms    INTEGER NOT NULL,
    mount    TEXT NOT NULL,
    n        INTEGER NOT NULL,
    used_avg INTEGER,
    used_max INTEGER,
    PRIMARY KEY (scout_id, ts_ms, mount)
) STRICT, WITHOUT ROWID;

CREATE TABLE rollup_pending (
    scout_id INTEGER NOT NULL REFERENCES scouts (id) ON DELETE CASCADE,
    hour_ms  INTEGER NOT NULL,
    PRIMARY KEY (scout_id, hour_ms)
) STRICT, WITHOUT ROWID;

-- Feuert nur für tatsächlich eingefügte Zeilen, nicht für ignorierte Duplikate.
CREATE TRIGGER samples_rollup_pending AFTER INSERT ON samples
BEGIN
    INSERT OR IGNORE INTO rollup_pending (scout_id, hour_ms)
    VALUES (NEW.scout_id, NEW.ts_ms - NEW.ts_ms % 3600000);
END;

INSERT OR IGNORE INTO rollup_pending (scout_id, hour_ms)
SELECT DISTINCT scout_id, ts_ms - ts_ms % 3600000 FROM samples;
";

/// Sitzungen in der Web-UI anzeigen und einzeln beenden: `id` ist eine zufällige, nicht geheime
/// Kennung (der Token-Hash verlässt die Datenbank nie), dazu Browser und IP bei der Anmeldung.
const SCHEMA_V4: &str = "
ALTER TABLE sessions ADD COLUMN id TEXT;
ALTER TABLE sessions ADD COLUMN user_agent TEXT;
ALTER TABLE sessions ADD COLUMN ip TEXT;
UPDATE sessions SET id = lower(hex(randomblob(8)));
CREATE UNIQUE INDEX sessions_by_id ON sessions (id);
";

/// Remote-Updates: was der Scout dazu meldet und wie das letzte Update verlief.
const SCHEMA_V5: &str = "
-- Vom Scout gemeldet: Public Key für Updates (NULL = Build ohne Schlüssel) und der zuletzt
-- zurückgerollte Build.
ALTER TABLE scouts ADD COLUMN update_key TEXT;
ALTER TABLE scouts ADD COLUMN failed_update INTEGER;
-- Letztes Update: running (Übertragung) → sent (installiert, Neustart) → done | failed
ALTER TABLE scouts ADD COLUMN update_state TEXT;
ALTER TABLE scouts ADD COLUMN update_build INTEGER;
ALTER TABLE scouts ADD COLUMN update_error TEXT;
ALTER TABLE scouts ADD COLUMN update_ms INTEGER;
";

/// Schema-Schritte in Reihenfolge; Index + 1 = `user_version` danach.
const MIGRATIONS: [&str; SCHEMA_VERSION as usize] = [
    SCHEMA_V1,
    SCHEMA_V2,
    SCHEMA_V3,
    SCHEMA_V4,
    SCHEMA_V5,
    crate::alerts::store::SCHEMA,
];

/// So lange gilt ein Update als laufend; danach darf ein neues beginnen (z. B. nach einem
/// Neustart des Basecamps mitten in der Übertragung).
const UPDATE_RUNNING_STALE_MS: i64 = 10 * 60_000;
/// Meldet sich der Scout so lange nach dem Senden nicht mit dem neuen Build, gilt das Update
/// als gescheitert.
const UPDATE_SENT_TIMEOUT_MS: i64 = 5 * 60_000;
/// So lange nach dem Senden sind Verbindungsfehler der erwartete Neustart, kein Abruffehler.
pub const UPDATE_RESTART_GRACE_MS: i64 = 2 * 60_000;

/// SQLite speichert nur i64; Byte-Zähler passen praktisch immer hinein.
fn i(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn u(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

/// f32 → f64 ohne Darstellungsrauschen (0.24f32 würde sonst zu 0.23999999463558197).
fn round2(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

/// Ein Scout, wie die REST-API ihn ausliefert.
#[derive(Debug, Clone, Serialize)]
pub struct ScoutView {
    pub id: i64,
    pub address: String,
    pub fingerprint: Option<Fingerprint>,
    /// Anzeigename: eigener Name › vom Scout gemeldeter Name › Hostname › Adresse.
    pub name: String,
    pub display_name: Option<String>,
    pub hostname: Option<String>,
    pub tags: Vec<String>,
    pub added_ms: i64,
    pub scout_uid: Option<String>,
    pub build: Option<u32>,
    pub protocol: Option<u16>,
    pub target: Option<String>,
    pub scope: Option<Scope>,
    pub updates_enabled: Option<bool>,
    pub sample_interval_secs: Option<u32>,
    pub last_contact_ms: Option<i64>,
    pub last_sample_ms: Option<i64>,
    pub last_error: Option<String>,
    /// Public Key, gegen den der Scout Updates prüft; `None` = Build ohne Schlüssel.
    pub update_key: Option<String>,
    pub update: UpdateView,
    pub latest: Option<LatestSample>,
    pub disks: Vec<DiskView>,
}

/// Update-Stand eines Scouts. `available_build` und `blocker` ergänzt die API aus den
/// Scout-Binaries im Scout-Verzeichnis (`updates.rs`), der Rest kommt aus der Datenbank.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct UpdateView {
    /// Neuerer Build für das Target dieses Scouts, den das Basecamp verteilen kann.
    pub available_build: Option<u32>,
    /// Warum das Update nicht möglich ist: `read_only`, `disabled`, `no_key`, `key_mismatch`.
    pub blocker: Option<&'static str>,
    /// Letztes Update: `running`, `sent`, `done` oder `failed`.
    pub state: Option<String>,
    pub target_build: Option<u32>,
    pub error: Option<String>,
    pub changed_ms: Option<i64>,
    /// Vom Scout gemeldet: Build, der nach Abstürzen zurückgerollt wurde.
    pub failed_build: Option<u32>,
}

/// Neuer Update-Stand nach einem Abruf, falls sich etwas ändert.
fn settle_update(
    state: Option<&str>,
    target: Option<u32>,
    sent_ms: Option<i64>,
    info: &ScoutInfo,
    now_ms: i64,
) -> Option<(&'static str, Option<String>)> {
    if state != Some("sent") {
        return None;
    }
    let target = target?;
    if info.build.0 >= target {
        Some(("done", None))
    } else if info.failed_update.is_some_and(|b| b.0 == target) {
        Some((
            "failed",
            Some(format!(
                "b{target} ist auf dem Scout wiederholt abgestürzt und wurde zurückgerollt; \
                 es läuft weiter {}",
                info.build
            )),
        ))
    } else if now_ms - sent_ms.unwrap_or(now_ms) > UPDATE_SENT_TIMEOUT_MS {
        Some((
            "failed",
            Some(format!(
                "Scout meldet nach dem Update weiterhin {} statt b{target}",
                info.build
            )),
        ))
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LatestSample {
    pub ts_ms: i64,
    pub cpu_pct: f64,
    pub cores: u32,
    pub mem_total: u64,
    pub mem_used: u64,
    pub mem_available: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub load1: Option<f64>,
    pub net_rx: u64,
    pub net_tx: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiskView {
    pub mount: String,
    pub fs_type: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
}

/// Was der Poller für eine Abfrage braucht.
#[derive(Debug, Clone)]
pub struct PollTarget {
    pub address: String,
    pub fingerprint: Option<Fingerprint>,
}

/// Neue Werte für einen Scout; `None` = unverändert.
#[derive(Debug, Default)]
pub struct ScoutPatch {
    pub address: Option<String>,
    pub display_name: Option<Option<String>>,
    pub tags: Option<Vec<String>>,
    /// `Some(None)` setzt das Pinning zurück (nächster Kontakt übernimmt den Fingerprint).
    pub fingerprint: Option<Option<Fingerprint>>,
}

/// Ein Zeitfenster einer Serie (Mittelwerte, dazu Höchstwerte für CPU und RAM).
#[derive(Debug, Clone, PartialEq)]
pub struct Bucket {
    pub index: i64,
    pub cpu: f64,
    pub cpu_max: f64,
    pub mem_max: Option<f64>,
    pub mem: Option<f64>,
    pub swap: Option<f64>,
    pub load1: Option<f64>,
    pub net_rx: f64,
    pub net_tx: f64,
}

pub struct DiskBucket {
    pub index: i64,
    pub mount: String,
    pub used_pct: Option<f64>,
}

pub struct Store {
    /// Auch für `rollup.rs` und Module mit eigenen Tabellen (z. B. `alerts::store`).
    pub(crate) conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(10))?;
        conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
        conn.execute_batch(
            "PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA cache_size = -16000;",
        )?;
        let version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(Error::InvalidParameterName(format!(
                "Datenbank-Schema {version} ist neuer als dieses Basecamp ({SCHEMA_VERSION})"
            )));
        }
        for (step, sql) in MIGRATIONS.iter().enumerate().skip(version.max(0) as usize) {
            let next = step + 1;
            conn.execute_batch(&format!(
                "BEGIN; {sql} PRAGMA user_version = {next}; COMMIT;"
            ))?;
        }
        Ok(Store { conn })
    }

    pub fn add_scout(
        &self,
        address: &str,
        fingerprint: Option<Fingerprint>,
        display_name: Option<&str>,
        tags: &[String],
        now_ms: i64,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO scouts (address, fingerprint, display_name, tags, added_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                address,
                fingerprint.map(|f| f.to_string()),
                display_name,
                tags_json(tags),
                now_ms
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// `false`, wenn es den Scout nicht gibt.
    pub fn update_scout(&mut self, id: i64, patch: &ScoutPatch) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let exists = tx
            .query_row("SELECT 1 FROM scouts WHERE id = ?1", [id], |_| Ok(()))
            .optional()?
            .is_some();
        if !exists {
            return Ok(false);
        }
        if let Some(address) = &patch.address {
            tx.execute(
                "UPDATE scouts SET address = ?2 WHERE id = ?1",
                params![id, address],
            )?;
        }
        if let Some(name) = &patch.display_name {
            tx.execute(
                "UPDATE scouts SET display_name = ?2 WHERE id = ?1",
                params![id, name],
            )?;
        }
        if let Some(tags) = &patch.tags {
            tx.execute(
                "UPDATE scouts SET tags = ?2 WHERE id = ?1",
                params![id, tags_json(tags)],
            )?;
        }
        if let Some(fingerprint) = &patch.fingerprint {
            tx.execute(
                "UPDATE scouts SET fingerprint = ?2, last_error = NULL WHERE id = ?1",
                params![id, fingerprint.map(|f| f.to_string())],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Löscht den Scout samt Messwerten. `false`, wenn es ihn nicht gab.
    pub fn delete_scout(&self, id: i64) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM scouts WHERE id = ?1", [id])?
            > 0)
    }

    pub fn scout_ids(&self) -> Result<Vec<i64>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id FROM scouts ORDER BY id")?;
        let ids = stmt.query_map([], |r| r.get(0))?;
        ids.collect()
    }

    pub fn scouts(&self) -> Result<Vec<ScoutView>> {
        self.scout_ids()?
            .into_iter()
            .filter_map(|id| self.scout(id).transpose())
            .collect()
    }

    pub fn scout(&self, id: i64) -> Result<Option<ScoutView>> {
        let Some(mut view) = self
            .conn
            .prepare_cached(
                "SELECT id, address, fingerprint, display_name, tags, added_ms, scout_uid,
                        hostname, reported_name, build, protocol, target, scope,
                        updates_enabled, sample_interval_secs, last_contact_ms,
                        last_sample_ms, last_error, update_key, failed_update, update_state,
                        update_build, update_error, update_ms
                 FROM scouts WHERE id = ?1",
            )?
            .query_row([id], scout_from_row)
            .optional()?
        else {
            return Ok(None);
        };
        view.latest = self.latest_sample(id)?;
        view.disks = self.latest_disks(id)?;
        Ok(Some(view))
    }

    fn latest_sample(&self, id: i64) -> Result<Option<LatestSample>> {
        self.conn
            .prepare_cached(
                "SELECT ts_ms, cpu_pct, cores, mem_total, mem_used, mem_available,
                        swap_total, swap_used, load1, net_rx, net_tx
                 FROM samples WHERE scout_id = ?1 ORDER BY ts_ms DESC LIMIT 1",
            )?
            .query_row([id], |r| {
                Ok(LatestSample {
                    ts_ms: r.get(0)?,
                    cpu_pct: r.get(1)?,
                    cores: r.get(2)?,
                    mem_total: u(r.get(3)?),
                    mem_used: u(r.get(4)?),
                    mem_available: u(r.get(5)?),
                    swap_total: u(r.get(6)?),
                    swap_used: u(r.get(7)?),
                    load1: r.get(8)?,
                    net_rx: u(r.get(9)?),
                    net_tx: u(r.get(10)?),
                })
            })
            .optional()
    }

    fn latest_disks(&self, id: i64) -> Result<Vec<DiskView>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT mount, fs_type, total, used, available FROM disk_samples
             WHERE scout_id = ?1
               AND ts_ms = (SELECT MAX(ts_ms) FROM disk_samples WHERE scout_id = ?1)
             ORDER BY mount",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok(DiskView {
                mount: r.get(0)?,
                fs_type: r.get(1)?,
                total_bytes: u(r.get(2)?),
                used_bytes: u(r.get(3)?),
                available_bytes: u(r.get(4)?),
            })
        })?;
        rows.collect()
    }

    pub fn poll_target(&self, id: i64) -> Result<Option<PollTarget>> {
        self.conn
            .prepare_cached("SELECT address, fingerprint FROM scouts WHERE id = ?1")?
            .query_row([id], |r| {
                let fingerprint: Option<String> = r.get(1)?;
                Ok(PollTarget {
                    address: r.get(0)?,
                    fingerprint: fingerprint.and_then(|f| f.parse().ok()),
                })
            })
            .optional()
    }

    /// Übernimmt `GET /v1/info` und pinnt beim ersten Kontakt den Fingerprint.
    /// Meldet der Scout eine neue ID (Neuinstallation), beginnt der Abruf wieder bei 0.
    /// Liefert die `seq`, ab der abgerufen wird, oder `None`, wenn der Scout gelöscht wurde.
    pub fn record_info(
        &mut self,
        id: i64,
        info: &ScoutInfo,
        fingerprint: Fingerprint,
        now_ms: i64,
    ) -> Result<Option<u64>> {
        let tx = self.conn.transaction()?;
        let Some((previous_uid, update_state, update_build, update_ms)) = tx
            .query_row(
                "SELECT scout_uid, update_state, update_build, update_ms FROM scouts WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<u32>>(2)?,
                        r.get::<_, Option<i64>>(3)?,
                    ))
                },
            )
            .optional()?
        else {
            return Ok(None);
        };
        let reinstalled = previous_uid.is_some_and(|uid| uid != info.id);
        if let Some((state, error)) = settle_update(
            update_state.as_deref(),
            update_build,
            update_ms,
            info,
            now_ms,
        ) {
            tx.execute(
                "UPDATE scouts SET update_state = ?2, update_error = ?3, update_ms = ?4
                 WHERE id = ?1",
                params![id, state, error, now_ms],
            )?;
        }
        tx.execute(
            "UPDATE scouts SET
                fingerprint = COALESCE(fingerprint, ?2), scout_uid = ?3, hostname = ?4,
                reported_name = ?5, build = ?6, protocol = ?7, target = ?8, scope = ?9,
                updates_enabled = ?10, sample_interval_secs = ?11, last_contact_ms = ?12,
                last_error = NULL,
                last_seq = CASE WHEN ?13 THEN 0 ELSE last_seq END,
                update_key = ?14, failed_update = ?15
             WHERE id = ?1",
            params![
                id,
                fingerprint.to_string(),
                info.id,
                info.hostname,
                info.name,
                info.build.0,
                info.protocol,
                info.target,
                info.scope.as_str(),
                info.updates_enabled,
                info.sample_interval_secs,
                now_ms,
                reinstalled,
                info.update_key,
                info.failed_update.map(|b| b.0),
            ],
        )?;
        let last_seq: i64 =
            tx.query_row("SELECT last_seq FROM scouts WHERE id = ?1", [id], |r| {
                r.get(0)
            })?;
        tx.commit()?;
        Ok(Some(u(last_seq)))
    }

    /// Speichert eine Seite Messwerte und liefert den neuen Abruf-Stand (`last_seq`).
    pub fn store_page(&mut self, id: i64, samples: &[Sample]) -> Result<u64> {
        let tx = self.conn.transaction()?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO samples (scout_id, ts_ms, cpu_pct, cores, mem_total,
                    mem_used, mem_available, swap_total, swap_used, load1, load5, load15,
                    net_rx, net_tx)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )?;
            let mut insert_disk = tx.prepare_cached(
                "INSERT OR IGNORE INTO disk_samples
                    (scout_id, ts_ms, mount, fs_type, total, used, available)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for sample in samples {
                let s = &sample.snapshot;
                let (rx, tx_bytes) = s.net.iter().fold((0u64, 0u64), |(rx, tx), n| {
                    (
                        rx.saturating_add(n.rx_bytes_per_sec),
                        tx.saturating_add(n.tx_bytes_per_sec),
                    )
                });
                insert.execute(params![
                    id,
                    s.ts_ms,
                    round2(s.cpu.usage_pct),
                    s.cpu.cores,
                    i(s.memory.total_bytes),
                    i(s.memory.used_bytes),
                    i(s.memory.available_bytes),
                    i(s.memory.swap_total_bytes),
                    i(s.memory.swap_used_bytes),
                    s.load.map(|l| round2(l.one)),
                    s.load.map(|l| round2(l.five)),
                    s.load.map(|l| round2(l.fifteen)),
                    i(rx),
                    i(tx_bytes),
                ])?;
                for d in &s.disks {
                    insert_disk.execute(params![
                        id,
                        s.ts_ms,
                        d.mount,
                        d.fs_type,
                        i(d.total_bytes),
                        i(d.used_bytes),
                        i(d.available_bytes),
                    ])?;
                }
            }
        }
        let max_seq = samples.iter().map(|s| s.seq).max().unwrap_or(0);
        let max_ts = samples.iter().map(|s| s.snapshot.ts_ms).max();
        tx.execute(
            "UPDATE scouts SET
                last_seq = MAX(last_seq, ?2),
                last_sample_ms = MAX(COALESCE(last_sample_ms, ?3), COALESCE(?3, last_sample_ms))
             WHERE id = ?1",
            params![id, i(max_seq), max_ts],
        )?;
        let last_seq: i64 =
            tx.query_row("SELECT last_seq FROM scouts WHERE id = ?1", [id], |r| {
                r.get(0)
            })?;
        tx.commit()?;
        Ok(u(last_seq))
    }

    /// Beginnt ein Update auf `build`; `false`, wenn schon eines läuft (oder der Scout fehlt).
    pub fn begin_update(&self, id: i64, build: u32, now_ms: i64) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE scouts SET update_state = 'running', update_build = ?2, update_error = NULL,
                    update_ms = ?3
             WHERE id = ?1 AND (update_state IS NOT 'running' OR update_ms < ?4)",
            params![id, build, now_ms, now_ms - UPDATE_RUNNING_STALE_MS],
        )? > 0)
    }

    /// Ergebnis der Übertragung: `Ok` = Scout hat installiert und startet neu.
    pub fn finish_update(
        &self,
        id: i64,
        result: std::result::Result<(), &str>,
        now_ms: i64,
    ) -> Result<()> {
        let (state, error) = match result {
            Ok(()) => ("sent", None),
            Err(e) => ("failed", Some(e)),
        };
        self.conn.execute(
            "UPDATE scouts SET update_state = ?2, update_error = ?3, update_ms = ?4 WHERE id = ?1",
            params![id, state, error, now_ms],
        )?;
        Ok(())
    }

    /// Wurde gerade ein Update installiert? Dann ist der Scout kurz weg (Neustart).
    pub fn restarting_for_update(&self, id: i64, now_ms: i64) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM scouts WHERE id = ?1 AND update_state = 'sent' AND update_ms > ?2",
                params![id, now_ms - UPDATE_RESTART_GRACE_MS],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    pub fn record_error(&self, id: i64, message: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE scouts SET last_error = ?2 WHERE id = ?1",
            params![id, message],
        )?;
        Ok(())
    }

    /// Mittelwerte je Zeitfenster `[from + k·step, from + (k+1)·step)` für einen Scout.
    pub fn series(&self, id: i64, from_ms: i64, to_ms: i64, step_ms: i64) -> Result<Vec<Bucket>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT (ts_ms - ?2) / ?4 AS bucket,
                    AVG(cpu_pct),
                    AVG(CASE WHEN mem_total > 0 THEN mem_used * 100.0 / mem_total END),
                    AVG(CASE WHEN swap_total > 0 THEN swap_used * 100.0 / swap_total END),
                    AVG(load1),
                    AVG(net_rx),
                    AVG(net_tx),
                    MAX(cpu_pct),
                    MAX(CASE WHEN mem_total > 0 THEN mem_used * 100.0 / mem_total END)
             FROM samples
             WHERE scout_id = ?1 AND ts_ms >= ?2 AND ts_ms < ?3
             GROUP BY bucket ORDER BY bucket",
        )?;
        let rows = stmt.query_map(params![id, from_ms, to_ms, step_ms.max(1)], |r| {
            Ok(Bucket {
                index: r.get(0)?,
                cpu: r.get(1)?,
                mem: r.get(2)?,
                swap: r.get(3)?,
                load1: r.get(4)?,
                net_rx: r.get(5)?,
                net_tx: r.get(6)?,
                cpu_max: r.get(7)?,
                mem_max: r.get(8)?,
            })
        })?;
        rows.collect()
    }

    /// Belegung je Mount und Zeitfenster in Prozent, gerechnet wie `df`
    /// (belegt / (belegt + frei), die root-Reserve zählt nicht als frei).
    pub fn disk_series(
        &self,
        id: i64,
        from_ms: i64,
        to_ms: i64,
        step_ms: i64,
    ) -> Result<Vec<DiskBucket>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT (ts_ms - ?2) / ?4 AS bucket, mount,
                    AVG(CASE WHEN used + available > 0 THEN used * 100.0 / (used + available) END)
             FROM disk_samples
             WHERE scout_id = ?1 AND ts_ms >= ?2 AND ts_ms < ?3
             GROUP BY bucket, mount ORDER BY mount, bucket",
        )?;
        let rows = stmt.query_map(params![id, from_ms, to_ms, step_ms.max(1)], |r| {
            Ok(DiskBucket {
                index: r.get(0)?,
                mount: r.get(1)?,
                used_pct: r.get(2)?,
            })
        })?;
        rows.collect()
    }

    /// Löscht Rohwerte vor `cutoff_ms`, aber keine, die noch nicht verdichtet sind (vorgemerkte
    /// Stunden in `rollup_pending`). Liefert die Anzahl gelöschter Zeilen.
    pub fn cleanup(&self, cutoff_ms: i64) -> Result<usize> {
        let mut deleted = 0;
        for id in self.scout_ids()? {
            let pending: Option<i64> = self.conn.query_row(
                "SELECT MIN(hour_ms) FROM rollup_pending WHERE scout_id = ?1",
                [id],
                |r| r.get(0),
            )?;
            let cutoff_ms = pending.map_or(cutoff_ms, |p| p.min(cutoff_ms));
            deleted += self.conn.execute(
                "DELETE FROM samples WHERE scout_id = ?1 AND ts_ms < ?2",
                params![id, cutoff_ms],
            )?;
            deleted += self.conn.execute(
                "DELETE FROM disk_samples WHERE scout_id = ?1 AND ts_ms < ?2",
                params![id, cutoff_ms],
            )?;
        }
        Ok(deleted)
    }
}

/// Ein Konto der Web-UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub password_hash: String,
    pub created_ms: i64,
}

/// Eine gültige Sitzung samt Konto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionUser {
    pub user_id: i64,
    pub name: String,
    pub last_seen_ms: i64,
}

/// Woher eine Sitzung stammt; nur zur Anzeige in der Web-UI.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionClient {
    pub user_agent: Option<String>,
    pub ip: Option<String>,
}

/// Eine Sitzung, wie die Web-UI sie unter „Einstellungen“ zeigt – ohne Token-Hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionEntry {
    pub id: String,
    pub created_ms: i64,
    pub last_seen_ms: i64,
    pub expires_ms: i64,
    pub user_agent: Option<String>,
    pub ip: Option<String>,
    /// Die Sitzung der Anfrage selbst
    pub current: bool,
}

/// Ein Konto in der Kontenliste der Web-UI – ohne Passwort-Hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountEntry {
    #[serde(skip)]
    pub id: i64,
    pub name: String,
    pub created_ms: i64,
    pub password_changed_ms: i64,
    /// Gültige Sitzungen
    pub sessions: i64,
    /// Letzte Aktivität über alle gültigen Sitzungen
    pub last_seen_ms: Option<i64>,
}

/// Ergebnis von [`Store::delete_other_user`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteUser {
    Deleted,
    NotFound,
    /// Das eigene Konto lässt sich über die Web-UI nicht löschen.
    IsSelf,
    /// Das letzte Konto bleibt, sonst wäre die Web-UI wieder offen für die Einrichtung.
    LastAccount,
}

impl Store {
    pub fn user_count(&self) -> Result<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
    }

    /// Legt ein Konto an; ein vergebener Name (Groß-/Kleinschreibung egal) ist ein
    /// `ConstraintViolation`.
    pub fn create_user(&self, name: &str, password_hash: &str, now_ms: i64) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO users (name, password_hash, created_ms, password_changed_ms)
             VALUES (?1, ?2, ?3, ?3)",
            params![name, password_hash, now_ms],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Legt das erste Konto an – aber nur, solange es noch keines gibt (Einrichtung über die
    /// Web-UI, während parallel jemand `fybasecamp user add` ausführen könnte).
    pub fn create_first_user(
        &mut self,
        name: &str,
        password_hash: &str,
        now_ms: i64,
    ) -> Result<Option<i64>> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let count: i64 = tx.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?;
        if count > 0 {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO users (name, password_hash, created_ms, password_changed_ms)
             VALUES (?1, ?2, ?3, ?3)",
            params![name, password_hash, now_ms],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(Some(id))
    }

    fn user_where(&self, condition: &str, value: impl rusqlite::ToSql) -> Result<Option<User>> {
        self.conn
            .prepare_cached(&format!(
                "SELECT id, name, password_hash, created_ms FROM users WHERE {condition}"
            ))?
            .query_row([value], |r| {
                Ok(User {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    password_hash: r.get(2)?,
                    created_ms: r.get(3)?,
                })
            })
            .optional()
    }

    pub fn user_by_name(&self, name: &str) -> Result<Option<User>> {
        self.user_where("name = ?1", name)
    }

    pub fn user_by_id(&self, id: i64) -> Result<Option<User>> {
        self.user_where("id = ?1", id)
    }

    /// Alle Konten mit der Zahl ihrer gültigen Sitzungen.
    pub fn users(&self, now_ms: i64) -> Result<Vec<(User, i64)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT u.id, u.name, u.password_hash, u.created_ms,
                    (SELECT COUNT(*) FROM sessions s
                     WHERE s.user_id = u.id AND s.expires_ms > ?1)
             FROM users u ORDER BY u.name",
        )?;
        let rows = stmt.query_map([now_ms], |r| {
            Ok((
                User {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    password_hash: r.get(2)?,
                    created_ms: r.get(3)?,
                },
                r.get(4)?,
            ))
        })?;
        rows.collect()
    }

    /// Setzt ein neues Passwort und beendet alle Sitzungen des Kontos außer `keep_session`.
    pub fn set_password(
        &mut self,
        user_id: i64,
        password_hash: &str,
        keep_session: Option<&str>,
        now_ms: i64,
    ) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE users SET password_hash = ?2, password_changed_ms = ?3 WHERE id = ?1",
            params![user_id, password_hash, now_ms],
        )?;
        tx.execute(
            "DELETE FROM sessions WHERE user_id = ?1 AND token_hash IS NOT ?2",
            params![user_id, keep_session],
        )?;
        tx.commit()?;
        Ok(changed > 0)
    }

    /// Alle Konten für die Kontenliste der Web-UI, nach Namen sortiert.
    pub fn accounts(&self, now_ms: i64) -> Result<Vec<AccountEntry>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT u.id, u.name, u.created_ms, u.password_changed_ms,
                    COUNT(s.token_hash), MAX(s.last_seen_ms)
             FROM users u LEFT JOIN sessions s ON s.user_id = u.id AND s.expires_ms > ?1
             GROUP BY u.id ORDER BY u.name",
        )?;
        let rows = stmt.query_map([now_ms], |r| {
            Ok(AccountEntry {
                id: r.get(0)?,
                name: r.get(1)?,
                created_ms: r.get(2)?,
                password_changed_ms: r.get(3)?,
                sessions: r.get(4)?,
                last_seen_ms: r.get(5)?,
            })
        })?;
        rows.collect()
    }

    /// Löscht ein anderes Konto als `current_user_id` samt Sitzungen – aber nie das letzte.
    pub fn delete_other_user(&mut self, name: &str, current_user_id: i64) -> Result<DeleteUser> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let Some(id) = tx
            .query_row("SELECT id FROM users WHERE name = ?1", [name], |r| {
                r.get::<_, i64>(0)
            })
            .optional()?
        else {
            return Ok(DeleteUser::NotFound);
        };
        if id == current_user_id {
            return Ok(DeleteUser::IsSelf);
        }
        let count: i64 = tx.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?;
        if count <= 1 {
            return Ok(DeleteUser::LastAccount);
        }
        tx.execute("DELETE FROM users WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(DeleteUser::Deleted)
    }

    /// Löscht ein Konto samt Sitzungen. `false`, wenn es den Namen nicht gab.
    pub fn delete_user(&self, name: &str) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM users WHERE name = ?1", [name])?
            > 0)
    }

    /// Legt eine Sitzung an; die anzeigbare `id` erzeugt SQLite zufällig.
    pub fn create_session(
        &self,
        token_hash: &str,
        user_id: i64,
        now_ms: i64,
        expires_ms: i64,
        client: &SessionClient,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sessions
                (token_hash, user_id, created_ms, last_seen_ms, expires_ms, id, user_agent, ip)
             VALUES (?1, ?2, ?3, ?3, ?4, lower(hex(randomblob(8))), ?5, ?6)",
            params![
                token_hash,
                user_id,
                now_ms,
                expires_ms,
                client.user_agent,
                client.ip
            ],
        )?;
        Ok(())
    }

    /// Gültige Sitzungen eines Kontos, die aktuelle zuerst, dann nach letzter Aktivität.
    pub fn user_sessions(
        &self,
        user_id: i64,
        current_hash: &str,
        now_ms: i64,
    ) -> Result<Vec<SessionEntry>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, created_ms, last_seen_ms, expires_ms, user_agent, ip, token_hash = ?2
             FROM sessions WHERE user_id = ?1 AND expires_ms > ?3
             ORDER BY token_hash = ?2 DESC, last_seen_ms DESC, created_ms DESC",
        )?;
        let rows = stmt.query_map(params![user_id, current_hash, now_ms], |r| {
            Ok(SessionEntry {
                id: r.get(0)?,
                created_ms: r.get(1)?,
                last_seen_ms: r.get(2)?,
                expires_ms: r.get(3)?,
                user_agent: r.get(4)?,
                ip: r.get(5)?,
                current: r.get(6)?,
            })
        })?;
        rows.collect()
    }

    /// Beendet eine Sitzung des Kontos über ihre `id`. `None`, wenn es sie (für dieses Konto)
    /// nicht gibt, sonst ob es die Sitzung `current_hash` war.
    pub fn delete_user_session(
        &self,
        user_id: i64,
        id: &str,
        current_hash: &str,
    ) -> Result<Option<bool>> {
        let Some(hash) = self
            .conn
            .query_row(
                "SELECT token_hash FROM sessions WHERE user_id = ?1 AND id = ?2",
                params![user_id, id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        else {
            return Ok(None);
        };
        self.delete_session(&hash)?;
        Ok(Some(hash == current_hash))
    }

    /// Beendet alle Sitzungen des Kontos außer `keep_hash`; liefert ihre Anzahl.
    pub fn delete_other_sessions(&self, user_id: i64, keep_hash: &str) -> Result<usize> {
        self.conn.execute(
            "DELETE FROM sessions WHERE user_id = ?1 AND token_hash != ?2",
            params![user_id, keep_hash],
        )
    }

    /// Die Sitzung zum Token-Hash, sofern sie noch nicht abgelaufen ist.
    pub fn session(&self, token_hash: &str, now_ms: i64) -> Result<Option<SessionUser>> {
        self.conn
            .prepare_cached(
                "SELECT s.user_id, u.name, s.last_seen_ms
                 FROM sessions s JOIN users u ON u.id = s.user_id
                 WHERE s.token_hash = ?1 AND s.expires_ms > ?2",
            )?
            .query_row(params![token_hash, now_ms], |r| {
                Ok(SessionUser {
                    user_id: r.get(0)?,
                    name: r.get(1)?,
                    last_seen_ms: r.get(2)?,
                })
            })
            .optional()
    }

    /// Verlängert eine Sitzung (gleitender Ablauf).
    pub fn touch_session(&self, token_hash: &str, now_ms: i64, expires_ms: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET last_seen_ms = ?2, expires_ms = ?3 WHERE token_hash = ?1",
            params![token_hash, now_ms, expires_ms],
        )?;
        Ok(())
    }

    pub fn delete_session(&self, token_hash: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM sessions WHERE token_hash = ?1", [token_hash])?;
        Ok(())
    }

    /// Löscht abgelaufene Sitzungen; liefert ihre Anzahl.
    pub fn cleanup_sessions(&self, now_ms: i64) -> Result<usize> {
        self.conn
            .execute("DELETE FROM sessions WHERE expires_ms <= ?1", [now_ms])
    }
}

fn tags_json(tags: &[String]) -> String {
    serde_json::to_string(tags).unwrap_or_else(|_| "[]".into())
}

fn scout_from_row(r: &Row<'_>) -> rusqlite::Result<ScoutView> {
    let address: String = r.get(1)?;
    let display_name: Option<String> = r.get(3)?;
    let hostname: Option<String> = r.get(7)?;
    let reported_name: Option<String> = r.get(8)?;
    let name = display_name
        .clone()
        .or(reported_name)
        .or_else(|| hostname.clone())
        .unwrap_or_else(|| address.clone());
    let tags: String = r.get(4)?;
    let fingerprint: Option<String> = r.get(2)?;
    let scope: Option<String> = r.get(12)?;
    Ok(ScoutView {
        id: r.get(0)?,
        address,
        fingerprint: fingerprint.and_then(|f| f.parse().ok()),
        name,
        display_name,
        hostname,
        tags: serde_json::from_str(&tags).unwrap_or_default(),
        added_ms: r.get(5)?,
        scout_uid: r.get(6)?,
        build: r.get(9)?,
        protocol: r.get(10)?,
        target: r.get(11)?,
        scope: scope.and_then(|s| s.parse().ok()),
        updates_enabled: r.get(13)?,
        sample_interval_secs: r.get(14)?,
        last_contact_ms: r.get(15)?,
        last_sample_ms: r.get(16)?,
        last_error: r.get(17)?,
        update_key: r.get(18)?,
        update: UpdateView {
            available_build: None,
            blocker: None,
            failed_build: r.get(19)?,
            state: r.get(20)?,
            target_build: r.get(21)?,
            error: r.get(22)?,
            changed_ms: r.get(23)?,
        },
        latest: None,
        disks: Vec::new(),
    })
}

/// Thread-sicherer Zugriff aus async-Code: eine Verbindung zum Schreiben, eine zum Lesen
/// (WAL erlaubt Lesen parallel zum Schreiben). Aufrufe laufen auf dem Blocking-Pool.
#[derive(Clone)]
pub struct Db {
    write: Arc<Mutex<Store>>,
    read: Arc<Mutex<Store>>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        let write = Store::open(path)?;
        let read = Store::open(path)?;
        Ok(Db {
            write: Arc::new(Mutex::new(write)),
            read: Arc::new(Mutex::new(read)),
        })
    }

    pub async fn write<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let store = self.write.clone();
        tokio::task::spawn_blocking(move || f(&mut store.lock().unwrap_or_else(|e| e.into_inner())))
            .await
            .expect("Datenbank-Task abgebrochen")
    }

    pub async fn read<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Store) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let store = self.read.clone();
        tokio::task::spawn_blocking(move || f(&store.lock().unwrap_or_else(|e| e.into_inner())))
            .await
            .expect("Datenbank-Task abgebrochen")
    }
}

#[cfg(test)]
mod tests {
    use fy_protocol::{Build, CpuStats, DiskUsage, MemoryStats, NetStats, Snapshot};

    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("b.db")).unwrap();
        (dir, store)
    }

    fn sample(seq: u64, ts_ms: i64, cpu: f32) -> Sample {
        Sample {
            seq,
            snapshot: Snapshot {
                ts_ms,
                cpu: CpuStats {
                    usage_pct: cpu,
                    cores: 4,
                },
                memory: MemoryStats {
                    total_bytes: 1000,
                    used_bytes: 250,
                    available_bytes: 750,
                    swap_total_bytes: 0,
                    swap_used_bytes: 0,
                },
                load: None,
                disks: vec![DiskUsage {
                    mount: "/".into(),
                    fs_type: "ext4".into(),
                    total_bytes: 100,
                    used_bytes: 40,
                    available_bytes: 55,
                }],
                net: vec![
                    NetStats {
                        interface: "eth0".into(),
                        rx_bytes_per_sec: 10,
                        tx_bytes_per_sec: 1,
                    },
                    NetStats {
                        interface: "eth1".into(),
                        rx_bytes_per_sec: 5,
                        tx_bytes_per_sec: 2,
                    },
                ],
            },
        }
    }

    fn info(uid: &str) -> ScoutInfo {
        ScoutInfo {
            id: uid.into(),
            hostname: "web-01".into(),
            name: None,
            build: Build(3),
            protocol: 1,
            target: "x86_64-unknown-linux-musl".into(),
            scope: Scope::ReadOnly,
            updates_enabled: true,
            sample_interval_secs: 10,
            retention_hours: 24,
            update_key: None,
            failed_update: None,
        }
    }

    fn fp(n: u8) -> Fingerprint {
        Fingerprint::from_sha256([n; 32])
    }

    #[test]
    fn add_and_view_scout() {
        let (_d, store) = store();
        let id = store
            .add_scout("10.0.0.1:7443", None, None, &["prod".into()], 5)
            .unwrap();
        let view = store.scout(id).unwrap().unwrap();
        assert_eq!(view.name, "10.0.0.1:7443", "ohne Info: Adresse als Name");
        assert_eq!(view.tags, ["prod"]);
        assert!(view.latest.is_none() && view.disks.is_empty());
        assert!(
            store
                .add_scout("10.0.0.1:7443", None, None, &[], 6)
                .is_err(),
            "Adresse eindeutig"
        );
    }

    #[test]
    fn info_pins_fingerprint_once() {
        let (_d, mut store) = store();
        let id = store.add_scout("a:1", None, None, &[], 0).unwrap();
        assert_eq!(
            store.record_info(id, &info("u1"), fp(1), 10).unwrap(),
            Some(0)
        );
        store.record_info(id, &info("u1"), fp(2), 20).unwrap();
        let view = store.scout(id).unwrap().unwrap();
        assert_eq!(
            view.fingerprint,
            Some(fp(1)),
            "bleibt beim ersten Fingerprint"
        );
        assert_eq!(view.name, "web-01");
        assert_eq!(view.last_contact_ms, Some(20));
        assert_eq!(store.record_info(99, &info("u1"), fp(1), 0).unwrap(), None);
    }

    #[test]
    fn pages_are_idempotent_and_advance_seq() {
        let (_d, mut store) = store();
        let id = store.add_scout("a:1", None, None, &[], 0).unwrap();
        let page = [sample(1, 1_000, 10.0), sample(2, 2_000, 30.0)];
        assert_eq!(store.store_page(id, &page).unwrap(), 2);
        assert_eq!(store.store_page(id, &page).unwrap(), 2, "doppelt geliefert");

        let view = store.scout(id).unwrap().unwrap();
        let latest = view.latest.unwrap();
        assert_eq!((latest.ts_ms, latest.cpu_pct), (2_000, 30.0));
        assert_eq!(
            (latest.net_rx, latest.net_tx),
            (15, 3),
            "Summe der Interfaces"
        );
        assert_eq!(view.last_sample_ms, Some(2_000));
        assert_eq!(view.disks[0].available_bytes, 55);
    }

    #[test]
    fn reinstall_resets_seq_without_losing_data() {
        let (_d, mut store) = store();
        let id = store.add_scout("a:1", None, None, &[], 0).unwrap();
        store.record_info(id, &info("old"), fp(1), 0).unwrap();
        store.store_page(id, &[sample(50, 1_000, 1.0)]).unwrap();
        assert_eq!(
            store.record_info(id, &info("old"), fp(1), 0).unwrap(),
            Some(50)
        );

        assert_eq!(
            store.record_info(id, &info("new"), fp(1), 0).unwrap(),
            Some(0)
        );
        assert_eq!(store.store_page(id, &[sample(1, 2_000, 2.0)]).unwrap(), 1);
        assert_eq!(store.series(id, 0, 10_000, 10_000).unwrap()[0].cpu, 1.5);
    }

    #[test]
    fn series_buckets() {
        let (_d, mut store) = store();
        let id = store.add_scout("a:1", None, None, &[], 0).unwrap();
        store
            .store_page(
                id,
                &[
                    sample(1, 10_000, 10.0),
                    sample(2, 15_000, 20.0),
                    sample(3, 30_000, 50.0),
                ],
            )
            .unwrap();
        let buckets = store.series(id, 10_000, 40_000, 10_000).unwrap();
        assert_eq!(buckets.len(), 2);
        assert_eq!((buckets[0].index, buckets[0].cpu), (0, 15.0));
        assert_eq!((buckets[1].index, buckets[1].cpu), (2, 50.0));
        assert_eq!(buckets[0].mem, Some(25.0));
        assert_eq!(buckets[0].swap, None, "ohne Swap kein Wert statt 0 %");

        let disks = store.disk_series(id, 10_000, 40_000, 10_000).unwrap();
        assert_eq!(disks.len(), 2, "ein Mount, zwei belegte Fenster");
        assert_eq!((disks[0].index, disks[0].mount.as_str()), (0, "/"));
        // wie df: 40 belegt / (40 belegt + 55 frei)
        let pct = disks[0].used_pct.unwrap();
        assert!((pct - 40.0 / 95.0 * 100.0).abs() < 1e-9, "{pct}");
    }

    #[test]
    fn patch_delete_and_cleanup() {
        let (_d, mut store) = store();
        let id = store.add_scout("a:1", Some(fp(1)), None, &[], 0).unwrap();
        store
            .store_page(id, &[sample(1, 1_000, 1.0), sample(2, 9_000, 1.0)])
            .unwrap();

        let patch = ScoutPatch {
            display_name: Some(Some("db".into())),
            tags: Some(vec!["x".into()]),
            fingerprint: Some(None),
            ..Default::default()
        };
        assert!(store.update_scout(id, &patch).unwrap());
        let view = store.scout(id).unwrap().unwrap();
        assert_eq!(
            (view.name.as_str(), view.fingerprint, view.tags.len()),
            ("db", None, 1)
        );
        assert!(!store.update_scout(42, &patch).unwrap());

        assert_eq!(store.cleanup(5_000).unwrap(), 0, "noch nicht verdichtet");
        crate::rollup::roll_up_all(&mut store, 0).unwrap();
        assert_eq!(store.cleanup(5_000).unwrap(), 2, "1 Sample + 1 Disk-Zeile");
        assert!(store.delete_scout(id).unwrap());
        assert_eq!(store.series(id, 0, 100_000, 1_000).unwrap(), []);
        assert!(!store.delete_scout(id).unwrap());
    }

    #[test]
    fn migrates_v1_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(&format!("{SCHEMA_V1} PRAGMA user_version = 1;"))
                .unwrap();
            conn.execute(
                "INSERT INTO scouts (address, added_ms) VALUES ('a:1', 0)",
                [],
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.scout_ids().unwrap(), [1], "Scouts bleiben erhalten");
        assert_eq!(store.user_count().unwrap(), 0);
        let version: i32 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
    }

    #[test]
    fn migration_v3_schedules_existing_samples_for_rollup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(&format!("{SCHEMA_V1} {SCHEMA_V2} PRAGMA user_version = 2;"))
                .unwrap();
            conn.execute_batch(
                "INSERT INTO scouts (address, added_ms) VALUES ('a:1', 0);
                 INSERT INTO samples (scout_id, ts_ms, cpu_pct, cores, mem_total, mem_used,
                     mem_available, swap_total, swap_used, net_rx, net_tx)
                 VALUES (1, 1000, 10.0, 4, 100, 50, 50, 0, 0, 1, 1),
                        (1, 2000, 30.0, 4, 100, 50, 50, 0, 0, 1, 1),
                        (1, 7200000, 50.0, 4, 100, 50, 50, 0, 0, 1, 1);",
            )
            .unwrap();
        }
        let mut store = Store::open(&path).unwrap();
        let pending: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM rollup_pending", [], |r| r.get(0))
            .unwrap();
        assert_eq!(pending, 2, "zwei Stunden vorgemerkt");
        assert_eq!(crate::rollup::roll_up_all(&mut store, 0).unwrap(), 2);
        let hours = crate::rollup::series(
            &store,
            crate::rollup::Source::Hour,
            1,
            0,
            3 * 3_600_000,
            3_600_000,
        )
        .unwrap();
        assert_eq!(
            hours.iter().map(|b| (b.index, b.cpu)).collect::<Vec<_>>(),
            [(0, 20.0), (2, 50.0)]
        );
    }

    #[test]
    fn update_lifecycle() {
        let (_d, mut store) = store();
        let id = store.add_scout("a:1", None, None, &[], 0).unwrap();
        store.record_info(id, &info("u"), fp(1), 0).unwrap();

        assert!(store.begin_update(id, 4, 1_000).unwrap());
        assert!(!store.begin_update(id, 4, 2_000).unwrap(), "läuft schon");
        assert!(
            store
                .begin_update(id, 4, 1_000 + UPDATE_RUNNING_STALE_MS + 1)
                .unwrap(),
            "hängengeblieben"
        );
        store.finish_update(id, Ok(()), 5_000).unwrap();
        assert!(store.restarting_for_update(id, 6_000).unwrap());
        assert!(
            !store
                .restarting_for_update(id, 5_000 + UPDATE_RESTART_GRACE_MS)
                .unwrap()
        );

        // Scout noch alt (Abruf vor dem Neustart): bleibt „sent“.
        store.record_info(id, &info("u"), fp(1), 6_000).unwrap();
        assert_eq!(
            store.scout(id).unwrap().unwrap().update.state.as_deref(),
            Some("sent")
        );

        let mut new = info("u");
        new.build = Build(4);
        new.update_key = Some("key".into());
        store.record_info(id, &new, fp(1), 20_000).unwrap();
        let view = store.scout(id).unwrap().unwrap();
        assert_eq!(
            (
                view.update.state.as_deref(),
                view.update.target_build,
                view.update.changed_ms
            ),
            (Some("done"), Some(4), Some(20_000))
        );
        assert_eq!(view.update_key.as_deref(), Some("key"));
        assert_eq!(view.build, Some(4));

        assert!(store.begin_update(id, 5, 30_000).unwrap());
        store.finish_update(id, Err("kaputt"), 31_000).unwrap();
        let update = store.scout(id).unwrap().unwrap().update;
        assert_eq!(
            (update.state.as_deref(), update.error.as_deref()),
            (Some("failed"), Some("kaputt"))
        );
    }

    #[test]
    fn rollback_and_timeout_fail_sent_updates() {
        let sent = Some("sent");
        let mut i = info("u");
        assert_eq!(settle_update(sent, Some(4), Some(0), &i, 1_000), None);
        i.failed_update = Some(Build(4));
        let (state, error) = settle_update(sent, Some(4), Some(0), &i, 1_000).unwrap();
        assert_eq!(state, "failed");
        assert!(error.unwrap().contains("zurückgerollt"));
        i.failed_update = None;
        assert_eq!(
            settle_update(sent, Some(4), Some(0), &i, UPDATE_SENT_TIMEOUT_MS + 1).map(|s| s.0),
            Some("failed")
        );
        assert_eq!(
            settle_update(Some("done"), Some(4), Some(0), &i, 1_000),
            None
        );
        i.build = Build(9);
        assert_eq!(
            settle_update(sent, Some(4), Some(0), &i, 1_000),
            Some(("done", None))
        );
    }

    #[test]
    fn users_and_sessions() {
        let (_d, mut store) = store();
        let none = SessionClient::default();
        assert_eq!(store.create_first_user("Admin", "h1", 0).unwrap(), Some(1));
        assert_eq!(
            store.create_first_user("other", "h", 0).unwrap(),
            None,
            "Einrichtung nur ohne Konten"
        );
        let err = store.create_user("admin", "h", 0).unwrap_err();
        assert_eq!(
            err.sqlite_error_code(),
            Some(rusqlite::ErrorCode::ConstraintViolation),
            "Namen ohne Rücksicht auf Groß-/Kleinschreibung eindeutig"
        );
        let admin = store.user_by_name("ADMIN").unwrap().unwrap();
        assert_eq!((admin.id, admin.name.as_str()), (1, "Admin"));

        store.create_session("s1", 1, 100, 1_000, &none).unwrap();
        store.create_session("s2", 1, 100, 1_000, &none).unwrap();
        assert_eq!(store.session("s1", 500).unwrap().unwrap().name, "Admin");
        assert_eq!(store.session("s1", 1_000).unwrap(), None, "abgelaufen");
        store.touch_session("s1", 900, 2_000).unwrap();
        assert_eq!(
            store.session("s1", 1_500).unwrap().unwrap().last_seen_ms,
            900
        );

        assert!(store.set_password(1, "h2", Some("s1"), 1_000).unwrap());
        assert!(
            store.session("s1", 1_500).unwrap().is_some(),
            "eigene Sitzung bleibt"
        );
        assert_eq!(store.session("s2", 500).unwrap(), None, "andere abgemeldet");
        assert_eq!(store.user_by_id(1).unwrap().unwrap().password_hash, "h2");

        assert_eq!(store.cleanup_sessions(2_000).unwrap(), 1);
        store.create_session("s3", 1, 0, 5_000, &none).unwrap();
        assert!(store.delete_user("admin").unwrap());
        assert_eq!(
            store.session("s3", 0).unwrap(),
            None,
            "Sitzungen mitgelöscht"
        );
        assert_eq!(store.user_count().unwrap(), 0);
    }

    #[test]
    fn session_list_and_revoke() {
        let (_d, store) = store();
        store.create_user("anna", "h", 0).unwrap();
        store.create_user("ben", "h", 0).unwrap();
        let browser = SessionClient {
            user_agent: Some("Firefox".into()),
            ip: Some("10.0.0.1".into()),
        };
        store
            .create_session("a1", 1, 100, 10_000, &browser)
            .unwrap();
        store
            .create_session("a2", 1, 200, 10_000, &SessionClient::default())
            .unwrap();
        store
            .create_session("a3", 1, 300, 10_000, &browser)
            .unwrap();
        store
            .create_session("old", 1, 0, 50, &SessionClient::default())
            .unwrap();
        store
            .create_session("b1", 2, 100, 10_000, &SessionClient::default())
            .unwrap();

        let list = store.user_sessions(1, "a2", 1_000).unwrap();
        assert_eq!(list.len(), 3, "abgelaufene und fremde Sitzungen fehlen");
        assert!(list[0].current, "aktuelle zuerst");
        assert_eq!(list[1].created_ms, 300, "dann die zuletzt aktive");
        assert_eq!(list[1].user_agent.as_deref(), Some("Firefox"));
        assert_eq!(list[1].ip.as_deref(), Some("10.0.0.1"));
        assert!(
            list.iter()
                .all(|s| s.id.len() == 16 && s.id.bytes().all(|b| b.is_ascii_hexdigit())),
            "16 Hex-Zeichen"
        );
        let ids: std::collections::HashSet<_> = list.iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids.len(), 3, "eindeutige Kennungen");

        let b1 = store.user_sessions(2, "", 1_000).unwrap()[0].id.clone();
        assert_eq!(
            store.delete_user_session(1, &b1, "a2").unwrap(),
            None,
            "fremde Sitzung"
        );
        assert!(store.session("b1", 1_000).unwrap().is_some());

        let a1 = list
            .iter()
            .find(|s| s.created_ms == 100)
            .unwrap()
            .id
            .clone();
        assert_eq!(
            store.delete_user_session(1, &a1, "a2").unwrap(),
            Some(false)
        );
        assert_eq!(store.session("a1", 1_000).unwrap(), None);
        let a2 = list[0].id.clone();
        assert_eq!(store.delete_user_session(1, &a2, "a2").unwrap(), Some(true));

        store
            .create_session("a4", 1, 400, 10_000, &SessionClient::default())
            .unwrap();
        assert_eq!(
            store.delete_other_sessions(1, "a4").unwrap(),
            2,
            "a3 und old"
        );
        assert!(store.session("a4", 1_000).unwrap().is_some());
        assert!(
            store.session("b1", 1_000).unwrap().is_some(),
            "anderes Konto bleibt"
        );
    }

    #[test]
    fn accounts_and_guarded_delete() {
        let (_d, mut store) = store();
        let anna = store.create_user("anna", "h", 10).unwrap();
        let ben = store.create_user("Ben", "h", 20).unwrap();
        store
            .create_session("a1", anna, 100, 10_000, &SessionClient::default())
            .unwrap();
        store
            .create_session("a2", anna, 100, 10_000, &SessionClient::default())
            .unwrap();
        store.touch_session("a2", 500, 10_000).unwrap();
        store
            .create_session("x", anna, 0, 50, &SessionClient::default())
            .unwrap();

        let list = store.accounts(1_000).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(
            (
                list[0].name.as_str(),
                list[0].sessions,
                list[0].last_seen_ms
            ),
            ("anna", 2, Some(500)),
            "abgelaufene Sitzung zählt nicht"
        );
        assert_eq!((list[1].sessions, list[1].last_seen_ms), (0, None));

        assert_eq!(
            store.delete_other_user("nobody", anna).unwrap(),
            DeleteUser::NotFound
        );
        assert_eq!(
            store.delete_other_user("ANNA", anna).unwrap(),
            DeleteUser::IsSelf
        );
        assert_eq!(
            store.delete_other_user("ben", anna).unwrap(),
            DeleteUser::Deleted
        );
        assert_eq!(store.user_by_id(ben).unwrap(), None);
        // Nur noch ein Konto: auch von einer fremden Sitzung aus nicht löschbar.
        assert_eq!(
            store.delete_other_user("anna", ben).unwrap(),
            DeleteUser::LastAccount
        );
    }

    #[test]
    fn migrates_v2_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(&format!("{SCHEMA_V1} {SCHEMA_V2} PRAGMA user_version = 2;"))
                .unwrap();
            conn.execute_batch(
                "INSERT INTO users (name, password_hash, created_ms, password_changed_ms)
                 VALUES ('anna', 'h', 0, 0);
                 INSERT INTO sessions (token_hash, user_id, created_ms, last_seen_ms, expires_ms)
                 VALUES ('t1', 1, 0, 0, 9999), ('t2', 1, 0, 0, 9999);",
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let list = store.user_sessions(1, "t1", 0).unwrap();
        assert_eq!(list.len(), 2, "Sitzungen bleiben gültig");
        assert!(
            list.iter()
                .all(|s| s.id.len() == 16 && s.user_agent.is_none())
        );
        assert_ne!(list[0].id, list[1].id);
    }
}
