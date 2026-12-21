//! Lokaler Puffer des Scouts (SQLite): Messwerte, vertraute Basecamps und deren
//! Abruf-Stand. Messwerte werden gelöscht, sobald jedes Basecamp sie bestätigt hat
//! oder sie älter als die Aufbewahrungsdauer sind.

use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use fy_protocol::{Fingerprint, Scope, Snapshot};
use rusqlite::{Connection, OptionalExtension, params};

pub use rusqlite::Error;
pub type Result<T> = std::result::Result<T, Error>;

const SCHEMA_VERSION: i32 = 1;

const SCHEMA_V1: &str = "
CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;

-- AUTOINCREMENT: seq wird nie wiederverwendet, auch wenn alle Zeilen gelöscht wurden.
CREATE TABLE samples (
    seq   INTEGER PRIMARY KEY AUTOINCREMENT,
    ts_ms INTEGER NOT NULL,
    body  TEXT NOT NULL
) STRICT;
CREATE INDEX samples_ts ON samples (ts_ms);

CREATE TABLE basecamps (
    fingerprint TEXT PRIMARY KEY,
    scope       TEXT NOT NULL CHECK (scope IN ('read_only', 'update')),
    acked_seq   INTEGER NOT NULL DEFAULT 0,
    added_ms    INTEGER NOT NULL,
    last_ack_ms INTEGER
) STRICT;
";

/// Ein vertrautes Basecamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Basecamp {
    pub fingerprint: Fingerprint,
    pub scope: Scope,
    pub acked_seq: u64,
    pub added_ms: i64,
    pub last_ack_ms: Option<i64>,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        Self::init(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Store> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Store> {
        conn.busy_timeout(Duration::from_secs(5))?;
        // journal_mode liefert eine Ergebniszeile, daher query_row statt execute.
        conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
        // Kleiner Page-Cache (256 KiB) – der Scout soll wenig RAM brauchen.
        conn.execute_batch("PRAGMA synchronous = NORMAL; PRAGMA cache_size = -256;")?;

        let version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < 1 {
            conn.execute_batch(&format!(
                "BEGIN; {SCHEMA_V1} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"
            ))?;
        } else if version > SCHEMA_VERSION {
            return Err(Error::InvalidParameterName(format!(
                "Datenbank-Schema {version} ist neuer als dieser Scout ({SCHEMA_VERSION})"
            )));
        }
        Ok(Store { conn })
    }

    /// Stabile ID des Scouts; wird beim ersten Aufruf erzeugt.
    pub fn scout_id(&self) -> Result<String> {
        if let Some(id) = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'scout_id'", [], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
        {
            return Ok(id);
        }
        let id = random_id();
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES ('scout_id', ?1)",
            params![id],
        )?;
        Ok(id)
    }

    /// Speichert einen Messwert und liefert seine Sequenznummer.
    pub fn insert(&self, snapshot: &Snapshot) -> Result<u64> {
        let body = serde_json::to_string(snapshot)
            .map_err(|e| Error::ToSqlConversionFailure(Box::new(e)))?;
        self.conn
            .prepare_cached("INSERT INTO samples (ts_ms, body) VALUES (?1, ?2)")?
            .execute(params![snapshot.ts_ms, body])?;
        Ok(self.conn.last_insert_rowid() as u64)
    }

    /// Messwerte mit `seq > after`, aufsteigend, höchstens `limit` Stück – bereits als
    /// JSON-Antwort für `GET /v1/samples`.
    ///
    /// Die JSON-Antwort wird direkt aus den gespeicherten Texten zusammengesetzt, ohne sie
    /// erst zu parsen – das spart Speicher und CPU. `body` ist ein JSON-Objekt (`{…}`), in
    /// das vorne `"seq"` eingefügt wird; das Ergebnis entspricht `fy_protocol::api::SamplesPage`.
    pub fn page(&self, after: u64, limit: u32) -> Result<String> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT seq, body FROM samples WHERE seq > ?1 ORDER BY seq LIMIT ?2")?;
        let after = i64::try_from(after).unwrap_or(i64::MAX);
        let mut rows = stmt.query(params![after, i64::from(limit) + 1])?;

        let mut json = String::from("{\"samples\":[");
        let mut count = 0;
        let mut has_more = false;
        while let Some(row) = rows.next()? {
            if count == limit as usize {
                has_more = true;
                break;
            }
            let seq: i64 = row.get(0)?;
            let body = row.get_ref(1)?.as_str()?;
            if count > 0 {
                json.push(',');
            }
            let _ = write!(json, "{{\"seq\":{seq}");
            match body.strip_prefix('{') {
                Some(rest) if rest.trim_start() != "}" => {
                    json.push(',');
                    json.push_str(rest);
                }
                _ => json.push('}'),
            }
            count += 1;
        }
        let _ = write!(json, "],\"has_more\":{has_more}}}");
        Ok(json)
    }

    /// Scope eines Basecamps, oder `None`, wenn es nicht vertraut ist.
    pub fn basecamp_scope(&self, fingerprint: &Fingerprint) -> Result<Option<Scope>> {
        self.conn
            .prepare_cached("SELECT scope FROM basecamps WHERE fingerprint = ?1")?
            .query_row(params![fingerprint.to_string()], |r| {
                let scope: String = r.get(0)?;
                scope.parse().map_err(|e: String| {
                    Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, e.into())
                })
            })
            .optional()
    }

    /// Vertraut einem Basecamp bzw. ändert dessen Scope. `true`, wenn es neu ist.
    /// Ein bestehender Abruf-Stand bleibt erhalten.
    pub fn trust(&self, fingerprint: &Fingerprint, scope: Scope, now_ms: i64) -> Result<bool> {
        let existed = self.basecamp_scope(fingerprint)?.is_some();
        self.conn.execute(
            "INSERT INTO basecamps (fingerprint, scope, added_ms) VALUES (?1, ?2, ?3)
             ON CONFLICT (fingerprint) DO UPDATE SET scope = excluded.scope",
            params![fingerprint.to_string(), scope.as_str(), now_ms],
        )?;
        Ok(!existed)
    }

    /// Entfernt ein Basecamp. `true`, wenn es vertraut war.
    pub fn untrust(&self, fingerprint: &Fingerprint) -> Result<bool> {
        let n = self.conn.execute(
            "DELETE FROM basecamps WHERE fingerprint = ?1",
            params![fingerprint.to_string()],
        )?;
        Ok(n > 0)
    }

    pub fn basecamps(&self) -> Result<Vec<Basecamp>> {
        let mut stmt = self.conn.prepare(
            "SELECT fingerprint, scope, acked_seq, added_ms, last_ack_ms
             FROM basecamps ORDER BY added_ms",
        )?;
        let rows = stmt.query_map([], |r| {
            let text_err = |i, e: Box<dyn std::error::Error + Send + Sync>| {
                Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, e)
            };
            Ok(Basecamp {
                fingerprint: r
                    .get::<_, String>(0)?
                    .parse()
                    .map_err(|e| text_err(0, Box::new(e)))?,
                scope: r
                    .get::<_, String>(1)?
                    .parse()
                    .map_err(|e: String| text_err(1, e.into()))?,
                acked_seq: r.get::<_, i64>(2)? as u64,
                added_ms: r.get(3)?,
                last_ack_ms: r.get(4)?,
            })
        })?;
        rows.collect()
    }

    /// Bestätigt den Empfang bis einschließlich `seq`. Der Stand kann nur wachsen und nie
    /// über die zuletzt vergebene Sequenznummer hinaus. Liefert den neuen Stand, oder
    /// `None`, wenn das Basecamp nicht vertraut ist.
    pub fn ack(&self, fingerprint: &Fingerprint, seq: u64, now_ms: i64) -> Result<Option<u64>> {
        let seq = i64::try_from(seq).unwrap_or(i64::MAX);
        self.conn
            .prepare_cached(
                "UPDATE basecamps
                 SET acked_seq = MAX(acked_seq, MIN(?2, COALESCE(
                         (SELECT seq FROM sqlite_sequence WHERE name = 'samples'), 0))),
                     last_ack_ms = ?3
                 WHERE fingerprint = ?1
                 RETURNING acked_seq",
            )?
            .query_row(params![fingerprint.to_string(), seq, now_ms], |r| {
                r.get::<_, i64>(0).map(|v| v as u64)
            })
            .optional()
    }

    /// Löscht Messwerte, die alle Basecamps bestätigt haben oder die zu alt sind.
    /// Ohne vertraute Basecamps greift nur das Zeitlimit.
    pub fn cleanup(&self, now_ms: i64, retention_ms: i64) -> Result<usize> {
        self.conn
            .prepare_cached(
                "DELETE FROM samples
                 WHERE seq <= (SELECT MIN(acked_seq) FROM basecamps) OR ts_ms < ?1",
            )?
            .execute(params![now_ms.saturating_sub(retention_ms)])
    }

    /// Anzahl gepufferter Messwerte.
    pub fn sample_count(&self) -> Result<u64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM samples", [], |r| r.get::<_, i64>(0))
            .map(|n| n as u64)
    }
}

fn random_id() -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0u8; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("Zufallszahlengenerator des Systems nicht verfügbar");
    bytes.iter().fold(String::with_capacity(32), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

#[cfg(test)]
mod tests {
    use fy_protocol::api::SamplesPage;
    use fy_protocol::{CpuStats, MemoryStats};

    use super::*;

    fn snapshot(ts_ms: i64) -> Snapshot {
        Snapshot {
            ts_ms,
            cpu: CpuStats {
                usage_pct: 1.5,
                cores: 2,
            },
            memory: MemoryStats {
                total_bytes: 100,
                used_bytes: 40,
                available_bytes: 60,
                swap_total_bytes: 0,
                swap_used_bytes: 0,
            },
            load: None,
            disks: vec![],
            net: vec![],
        }
    }

    fn fp(n: u8) -> Fingerprint {
        Fingerprint::from_sha256([n; 32])
    }

    fn parse(json: &str) -> SamplesPage {
        serde_json::from_str(json).expect("gültiges SamplesPage-JSON")
    }

    #[test]
    fn scout_id_is_stable() {
        let store = Store::open_in_memory().unwrap();
        let id = store.scout_id().unwrap();
        assert_eq!(id.len(), 32);
        assert_eq!(store.scout_id().unwrap(), id);
    }

    #[test]
    fn page_json_matches_protocol() {
        let store = Store::open_in_memory().unwrap();
        for ts in 1..=5 {
            store.insert(&snapshot(ts)).unwrap();
        }

        let parsed = parse(&store.page(0, 2).unwrap());
        assert_eq!(parsed.samples.len(), 2);
        assert_eq!(parsed.samples[0].seq, 1);
        assert_eq!(parsed.samples[1].snapshot, snapshot(2));
        assert!(parsed.has_more);

        let rest = parse(&store.page(2, 10).unwrap());
        assert_eq!(
            rest.samples.iter().map(|s| s.seq).collect::<Vec<_>>(),
            [3, 4, 5]
        );
        assert!(!rest.has_more);

        let empty = store.page(5, 10).unwrap();
        assert_eq!(empty, r#"{"samples":[],"has_more":false}"#);
    }

    #[test]
    fn trust_untrust_and_scope() {
        let store = Store::open_in_memory().unwrap();
        assert!(store.trust(&fp(1), Scope::ReadOnly, 10).unwrap());
        assert_eq!(store.basecamp_scope(&fp(1)).unwrap(), Some(Scope::ReadOnly));
        assert!(!store.trust(&fp(1), Scope::Update, 20).unwrap());
        assert_eq!(store.basecamp_scope(&fp(1)).unwrap(), Some(Scope::Update));
        assert_eq!(store.basecamps().unwrap()[0].added_ms, 10);
        assert_eq!(store.basecamp_scope(&fp(2)).unwrap(), None);
        assert!(store.untrust(&fp(1)).unwrap());
        assert!(!store.untrust(&fp(1)).unwrap());
    }

    #[test]
    fn ack_is_monotonic_and_clamped() {
        let store = Store::open_in_memory().unwrap();
        store.trust(&fp(1), Scope::ReadOnly, 0).unwrap();
        for ts in 1..=3 {
            store.insert(&snapshot(ts)).unwrap();
        }
        assert_eq!(store.ack(&fp(1), 2, 100).unwrap(), Some(2));
        assert_eq!(store.ack(&fp(1), 1, 100).unwrap(), Some(2), "nie rückwärts");
        assert_eq!(
            store.ack(&fp(1), 99, 100).unwrap(),
            Some(3),
            "nie über das Ende"
        );
        assert_eq!(
            store.ack(&fp(9), 1, 100).unwrap(),
            None,
            "unbekanntes Basecamp"
        );
        assert_eq!(store.basecamps().unwrap()[0].last_ack_ms, Some(100));
    }

    #[test]
    fn cleanup_waits_for_every_basecamp() {
        let store = Store::open_in_memory().unwrap();
        store.trust(&fp(1), Scope::ReadOnly, 0).unwrap();
        store.trust(&fp(2), Scope::ReadOnly, 0).unwrap();
        for ts in 1..=4 {
            store.insert(&snapshot(1_000 + ts)).unwrap();
        }
        let retention = 1_000_000;

        store.ack(&fp(1), 4, 0).unwrap();
        assert_eq!(
            store.cleanup(2_000, retention).unwrap(),
            0,
            "fp(2) fehlt noch"
        );

        store.ack(&fp(2), 2, 0).unwrap();
        assert_eq!(store.cleanup(2_000, retention).unwrap(), 2);
        assert_eq!(store.sample_count().unwrap(), 2);
        assert_eq!(parse(&store.page(0, 10).unwrap()).samples[0].seq, 3);
    }

    #[test]
    fn cleanup_by_age_without_basecamps() {
        let store = Store::open_in_memory().unwrap();
        store.insert(&snapshot(1_000)).unwrap();
        store.insert(&snapshot(5_000)).unwrap();
        assert_eq!(store.cleanup(6_000, 2_000).unwrap(), 1);
        assert_eq!(store.sample_count().unwrap(), 1);
    }

    #[test]
    fn seq_is_never_reused() {
        let store = Store::open_in_memory().unwrap();
        store.insert(&snapshot(1)).unwrap();
        store.insert(&snapshot(2)).unwrap();
        store.cleanup(i64::MAX, 0).unwrap();
        assert_eq!(store.sample_count().unwrap(), 0);
        assert_eq!(store.insert(&snapshot(3)).unwrap(), 3);
    }

    #[test]
    fn reopening_keeps_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scout.db");
        let id = {
            let store = Store::open(&path).unwrap();
            store.insert(&snapshot(1)).unwrap();
            store.scout_id().unwrap()
        };
        let store = Store::open(&path).unwrap();
        assert_eq!(store.scout_id().unwrap(), id);
        assert_eq!(store.sample_count().unwrap(), 1);
    }
}
