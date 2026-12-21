//! Dauerhafter Speicher des Basecamps (SQLite): Scouts, Messwerte und Disk-Belegung.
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

const SCHEMA_VERSION: i32 = 1;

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
    pub latest: Option<LatestSample>,
    pub disks: Vec<DiskView>,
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

/// Ein Zeitfenster einer Serie (Mittelwerte).
#[derive(Debug, Clone, PartialEq)]
pub struct Bucket {
    pub index: i64,
    pub cpu: f64,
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
    conn: Connection,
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
        if version < 1 {
            conn.execute_batch(&format!(
                "BEGIN; {SCHEMA_V1} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"
            ))?;
        } else if version > SCHEMA_VERSION {
            return Err(Error::InvalidParameterName(format!(
                "Datenbank-Schema {version} ist neuer als dieses Basecamp ({SCHEMA_VERSION})"
            )));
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
                        last_sample_ms, last_error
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
        let Some(previous_uid) = tx
            .query_row("SELECT scout_uid FROM scouts WHERE id = ?1", [id], |r| {
                r.get::<_, Option<String>>(0)
            })
            .optional()?
        else {
            return Ok(None);
        };
        let reinstalled = previous_uid.is_some_and(|uid| uid != info.id);
        tx.execute(
            "UPDATE scouts SET
                fingerprint = COALESCE(fingerprint, ?2), scout_uid = ?3, hostname = ?4,
                reported_name = ?5, build = ?6, protocol = ?7, target = ?8, scope = ?9,
                updates_enabled = ?10, sample_interval_secs = ?11, last_contact_ms = ?12,
                last_error = NULL,
                last_seq = CASE WHEN ?13 THEN 0 ELSE last_seq END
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
                    AVG(net_tx)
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

    /// Löscht Messwerte vor `cutoff_ms`. Liefert die Anzahl gelöschter Zeilen.
    pub fn cleanup(&self, cutoff_ms: i64) -> Result<usize> {
        let mut deleted = 0;
        for id in self.scout_ids()? {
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

        assert_eq!(store.cleanup(5_000).unwrap(), 2, "1 Sample + 1 Disk-Zeile");
        assert!(store.delete_scout(id).unwrap());
        assert_eq!(store.series(id, 0, 100_000, 1_000).unwrap(), []);
        assert!(!store.delete_scout(id).unwrap());
    }
}
