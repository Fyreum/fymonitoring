//! Rollups: verdichtete Messwerte je Minute, zehn Minuten und Stunde für lange Zeiträume.
//!
//! Jeder neu gespeicherte Rohwert merkt seine Stunde per Trigger in `rollup_pending` vor (Schema
//! in `store.rs`). Ein Hintergrund-Task rechnet jede vorgemerkte Stunde komplett neu: die Minuten
//! aus den Rohwerten, zehn Minuten und die Stunde aus den Minuten. Da immer ganze Fenster per
//! `INSERT OR REPLACE` überschrieben werden, ist das idempotent und erfasst auch Werte, die ein
//! Scout nach einem Ausfall Stunden später nachliefert. Die laufende Stunde wird bei jedem
//! Durchlauf neu gerechnet, die Rollups hinken also höchstens einen Durchlauf hinterher. Rohwerte
//! werden erst gelöscht, wenn ihre Stunde verdichtet ist (`Store::cleanup`).
//!
//! `GET /api/v1/series` wählt mit [`plan`] die günstigste Quelle, die die verlangte Auflösung
//! noch liefert, und liest sie mit [`series`] bzw. [`disk_series`].

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use rusqlite::{OptionalExtension, Transaction, params};

use crate::store::{Bucket, Db, DiskBucket, Result, Store};
use crate::{log, now_ms};

pub const MINUTE_MS: i64 = 60_000;
pub const TEN_MINUTES_MS: i64 = 600_000;
pub const HOUR_MS: i64 = 3_600_000;
pub const DAY_MS: i64 = 86_400_000;

/// Abstand zwischen zwei Durchläufen des Rollup-Tasks.
const INTERVAL: Duration = Duration::from_secs(30);
/// Höchstens so viele Stunden und so viel Zeit je Transaktion: hält die Schreibsperre kurz,
/// damit die Poller beim Nachtragen großer Bestände nicht warten.
const BATCH: usize = 100;
const BATCH_TIME: Duration = Duration::from_millis(200);
/// Stunden, die jünger sind, kommen vor dem Rückstand dran – sonst wären die Rollups der
/// laufenden Stunde beim Nachtragen nach einem Update minutenlang veraltet.
const RECENT_MS: i64 = 2 * HOUR_MS;

/// Woraus eine Zeitreihe gelesen wird; geordnet von fein nach grob.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// Rohwerte (`samples`, `disk_samples`)
    Raw,
    /// Minuten-Rollups (`samples_1m`, `disk_samples_1m`)
    Minute,
    /// Zehn-Minuten-Rollups (`samples_10m`, `disk_samples_10m`)
    TenMinutes,
    /// Stunden-Rollups (`samples_1h`, `disk_samples_1h`)
    Hour,
}

impl Source {
    /// Von fein nach grob.
    const ALL: [Source; 4] = [
        Source::Raw,
        Source::Minute,
        Source::TenMinutes,
        Source::Hour,
    ];

    /// Kennung in der API-Antwort.
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Raw => "raw",
            Source::Minute => "1m",
            Source::TenMinutes => "10m",
            Source::Hour => "1h",
        }
    }

    /// Breite einer Rollup-Zeile.
    pub fn resolution_ms(self) -> i64 {
        match self {
            Source::Raw => 1,
            Source::Minute => MINUTE_MS,
            Source::TenMinutes => TEN_MINUTES_MS,
            Source::Hour => HOUR_MS,
        }
    }

    /// Tabellen für Messwerte und Disks; `None` für Rohwerte.
    fn tables(self) -> Option<(&'static str, &'static str)> {
        match self {
            Source::Raw => None,
            Source::Minute => Some(("samples_1m", "disk_samples_1m")),
            Source::TenMinutes => Some(("samples_10m", "disk_samples_10m")),
            Source::Hour => Some(("samples_1h", "disk_samples_1h")),
        }
    }
}

/// Aufbewahrung je Auflösung in Millisekunden. Zehn-Minuten-Rollups gelten als Minuten-Rollups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    pub raw_ms: i64,
    pub minute_ms: i64,
    pub hour_ms: i64,
}

impl Retention {
    /// Aus Tagen. Gröbere Auflösungen bleiben mindestens so lange wie feinere, sonst fehlten
    /// Stunden-Rollups für Zeiträume, für die es noch Minuten gibt.
    pub fn from_days(raw: u32, minute: u32, hour: u32) -> Retention {
        let minute = minute.max(raw);
        let hour = hour.max(minute);
        Retention {
            raw_ms: i64::from(raw) * DAY_MS,
            minute_ms: i64::from(minute) * DAY_MS,
            hour_ms: i64::from(hour) * DAY_MS,
        }
    }

    fn of(&self, source: Source) -> i64 {
        match source {
            Source::Raw => self.raw_ms,
            Source::Minute | Source::TenMinutes => self.minute_ms,
            Source::Hour => self.hour_ms,
        }
    }
}

/// Gewählte Quelle und die dafür angepasste Fensterbreite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub source: Source,
    pub step_ms: i64,
}

/// Glatte Fensterbreiten ab einer Minute: Teiler einer Stunde bzw. eines Tages, damit Fenster
/// an Stunden- und Tagesgrenzen (UTC) ausgerichtet bleiben; darüber ganze Tage.
const NICE_STEPS_MIN: [i64; 16] = [
    1,
    2,
    3,
    4,
    5,
    6,
    10,
    20,
    30,
    60,
    2 * 60,
    3 * 60,
    4 * 60,
    6 * 60,
    8 * 60,
    12 * 60,
];

/// Rundet `step` ab einer Minute auf die nächste glatte Fensterbreite auf. Ein Fenster umfasst so
/// immer gleich viele Rollup-Zeilen – sonst enthielten benachbarte Fenster mal zwei, mal drei
/// und die Kurve würde zackig.
fn nice_step(step_ms: i64) -> i64 {
    if step_ms < MINUTE_MS {
        return step_ms;
    }
    NICE_STEPS_MIN
        .iter()
        .map(|m| m * MINUTE_MS)
        .find(|&s| s >= step_ms)
        .unwrap_or_else(|| (step_ms + DAY_MS - 1) / DAY_MS * DAY_MS)
}

/// Gröbste Quelle, deren Zeilen glatt in Fenster der Breite `step_ms` passen.
fn coarsest_fitting(step_ms: i64) -> Source {
    Source::ALL
        .into_iter()
        .rev()
        .find(|s| step_ms >= s.resolution_ms() && step_ms % s.resolution_ms() == 0)
        .unwrap_or(Source::Raw)
}

/// Wählt die günstigste Quelle für Fenster der Breite `step_ms`: unter einer Minute Rohwerte,
/// sonst die gröbste Rollup-Stufe, deren Zeilen glatt in die (auf eine glatte Breite
/// aufgerundeten) Fenster passen. Reicht die Aufbewahrung der Quelle nicht bis `from_ms`
/// zurück, wird die nächstgröbere genommen und die Fensterbreite angepasst.
pub fn plan(step_ms: i64, from_ms: i64, now_ms: i64, retention: &Retention) -> Plan {
    let mut step = nice_step(step_ms);
    let mut source = coarsest_fitting(step);
    while from_ms < now_ms - retention.of(source) {
        let Some(coarser) = Source::ALL.into_iter().find(|s| *s > source) else {
            break;
        };
        step = nice_step(step.max(coarser.resolution_ms()));
        source = coarsest_fitting(step);
    }
    Plan {
        source,
        step_ms: step,
    }
}

/// Minuten einer Stunde aus den Rohwerten. Prozent in Zehnteln, Load in Hundertsteln.
const MINUTES_FROM_RAW: &str = "
INSERT OR REPLACE INTO samples_1m (scout_id, ts_ms, n, cpu_avg, cpu_min, cpu_max,
    mem_avg, mem_min, mem_max, swap_avg, swap_max, load1_avg, load1_max,
    net_rx_avg, net_rx_max, net_tx_avg, net_tx_max)
SELECT ?1, minute, COUNT(*),
       CAST(ROUND(AVG(cpu) * 10) AS INTEGER),
       CAST(ROUND(MIN(cpu) * 10) AS INTEGER),
       CAST(ROUND(MAX(cpu) * 10) AS INTEGER),
       CAST(ROUND(AVG(mem) * 10) AS INTEGER),
       CAST(ROUND(MIN(mem) * 10) AS INTEGER),
       CAST(ROUND(MAX(mem) * 10) AS INTEGER),
       CAST(ROUND(AVG(swap) * 10) AS INTEGER),
       CAST(ROUND(MAX(swap) * 10) AS INTEGER),
       CAST(ROUND(AVG(load1) * 100) AS INTEGER),
       CAST(ROUND(MAX(load1) * 100) AS INTEGER),
       CAST(ROUND(AVG(net_rx)) AS INTEGER),
       MAX(net_rx),
       CAST(ROUND(AVG(net_tx)) AS INTEGER),
       MAX(net_tx)
FROM (
    SELECT ts_ms - ts_ms % 60000 AS minute,
           cpu_pct AS cpu,
           CASE WHEN mem_total > 0 THEN mem_used * 100.0 / mem_total END AS mem,
           CASE WHEN swap_total > 0 THEN swap_used * 100.0 / swap_total END AS swap,
           load1, net_rx, net_tx
    FROM samples
    WHERE scout_id = ?1 AND ts_ms >= ?2 AND ts_ms < ?2 + 3600000
)
GROUP BY minute";

const DISK_MINUTES_FROM_RAW: &str = "
INSERT OR REPLACE INTO disk_samples_1m (scout_id, ts_ms, mount, n, used_avg, used_max)
SELECT ?1, minute, mount, COUNT(pct),
       CAST(ROUND(AVG(pct) * 10) AS INTEGER),
       CAST(ROUND(MAX(pct) * 10) AS INTEGER)
FROM (
    SELECT ts_ms - ts_ms % 60000 AS minute, mount,
           CASE WHEN used + available > 0 THEN used * 100.0 / (used + available) END AS pct
    FROM disk_samples
    WHERE scout_id = ?1 AND ts_ms >= ?2 AND ts_ms < ?2 + 3600000
)
GROUP BY minute, mount";

/// Gröbere Fenster einer Stunde aus ihren Minuten; Mittelwerte nach Anzahl Rohwerte gewichtet.
fn from_minutes(table: &str, window_ms: i64) -> String {
    format!(
        "INSERT OR REPLACE INTO {table} (scout_id, ts_ms, n, cpu_avg, cpu_min, cpu_max,
             mem_avg, mem_min, mem_max, swap_avg, swap_max, load1_avg, load1_max,
             net_rx_avg, net_rx_max, net_tx_avg, net_tx_max)
         SELECT ?1, ts_ms - ts_ms % {window_ms} AS window, SUM(n),
                {cpu}, MIN(cpu_min), MAX(cpu_max),
                {mem}, MIN(mem_min), MAX(mem_max),
                {swap}, MAX(swap_max),
                {load1}, MAX(load1_max),
                {net_rx}, MAX(net_rx_max),
                {net_tx}, MAX(net_tx_max)
         FROM samples_1m
         WHERE scout_id = ?1 AND ts_ms >= ?2 AND ts_ms < ?2 + 3600000
         GROUP BY window",
        cpu = weighted("cpu_avg"),
        mem = weighted("mem_avg"),
        swap = weighted("swap_avg"),
        load1 = weighted("load1_avg"),
        net_rx = weighted("net_rx_avg"),
        net_tx = weighted("net_tx_avg"),
    )
}

fn disk_from_minutes(table: &str, window_ms: i64) -> String {
    format!(
        "INSERT OR REPLACE INTO {table} (scout_id, ts_ms, mount, n, used_avg, used_max)
         SELECT ?1, ts_ms - ts_ms % {window_ms} AS window, mount, SUM(n), {used},
                MAX(used_max)
         FROM disk_samples_1m
         WHERE scout_id = ?1 AND ts_ms >= ?2 AND ts_ms < ?2 + 3600000
         GROUP BY window, mount",
        used = weighted("used_avg"),
    )
}

/// Nach `n` gewichtetes, wieder ganzzahliges Mittel; Zeilen ohne Wert zählen nicht mit.
fn weighted(column: &str) -> String {
    format!(
        "CAST(ROUND(SUM({column} * n) * 1.0 \
         / SUM(CASE WHEN {column} IS NOT NULL THEN n END)) AS INTEGER)"
    )
}

static ROLL_UP_HOUR: LazyLock<[String; 6]> = LazyLock::new(|| {
    [
        MINUTES_FROM_RAW.to_owned(),
        DISK_MINUTES_FROM_RAW.to_owned(),
        from_minutes("samples_10m", TEN_MINUTES_MS),
        disk_from_minutes("disk_samples_10m", TEN_MINUTES_MS),
        from_minutes("samples_1h", HOUR_MS),
        disk_from_minutes("disk_samples_1h", HOUR_MS),
    ]
});

fn roll_up_hour(tx: &Transaction<'_>, scout_id: i64, hour_ms: i64) -> Result<()> {
    for sql in ROLL_UP_HOUR.iter() {
        tx.prepare_cached(sql)?
            .execute(params![scout_id, hour_ms])?;
    }
    Ok(())
}

/// Ergebnis eines [`roll_up`]-Aufrufs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Bearbeitete Stunden
    pub hours: usize,
    /// Ob noch vorgemerkte Stunden warten
    pub more: bool,
}

/// Verdichtet vorgemerkte Stunden in einer Transaktion, höchstens `limit` Stunden bzw. bis
/// `budget` verbraucht ist: zuerst die der letzten zwei Stunden, dann den Rückstand je Scout am
/// Stück (liest die Rohwerte eines Scouts zusammenhängend).
///
/// Stunden vor `minute_cutoff_ms` haben ihre Minuten womöglich schon verloren; eine Neuberechnung
/// aus den verbliebenen Minuten würde eine vollständige Stunde durch eine unvollständige ersetzen.
/// Gibt es die Stunde schon, bleibt sie deshalb unverändert (so alte Nachlieferungen gehen
/// verloren); fehlt sie, wird sie wie üblich berechnet – z. B. beim Nachtragen des Bestands.
pub fn roll_up(
    store: &mut Store,
    limit: usize,
    budget: Duration,
    now_ms: i64,
    minute_cutoff_ms: i64,
) -> Result<Progress> {
    let started = Instant::now();
    let tx = store.conn.transaction()?;
    let pending = tx
        .prepare_cached(
            "SELECT scout_id, hour_ms FROM rollup_pending
             ORDER BY hour_ms < ?1, scout_id, hour_ms DESC LIMIT ?2",
        )?
        .query_map(
            params![now_ms - RECENT_MS, i64::try_from(limit).unwrap_or(i64::MAX)],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )?
        .collect::<Result<Vec<_>>>()?;
    let mut hours = 0;
    for &(scout_id, hour_ms) in &pending {
        let expired = hour_ms + HOUR_MS <= minute_cutoff_ms
            && tx
                .prepare_cached("SELECT 1 FROM samples_1h WHERE scout_id = ?1 AND ts_ms = ?2")?
                .query_row(params![scout_id, hour_ms], |_| Ok(()))
                .optional()?
                .is_some();
        if !expired {
            roll_up_hour(&tx, scout_id, hour_ms)?;
        }
        tx.prepare_cached("DELETE FROM rollup_pending WHERE scout_id = ?1 AND hour_ms = ?2")?
            .execute(params![scout_id, hour_ms])?;
        hours += 1;
        if started.elapsed() >= budget {
            break;
        }
    }
    tx.commit()?;
    Ok(Progress {
        hours,
        more: hours < pending.len() || pending.len() == limit,
    })
}

/// Verdichtet alles Vorgemerkte (für Tests und Messungen).
#[cfg(test)]
pub fn roll_up_all(store: &mut Store, minute_cutoff_ms: i64) -> Result<usize> {
    let mut total = 0;
    loop {
        let progress = roll_up(store, BATCH, BATCH_TIME, now_ms(), minute_cutoff_ms)?;
        total += progress.hours;
        if !progress.more {
            return Ok(total);
        }
    }
}

/// Löscht Rollups, die älter sind als ihre Aufbewahrung. Liefert die Anzahl gelöschter Zeilen.
pub fn cleanup(store: &Store, now_ms: i64, retention: &Retention) -> Result<usize> {
    let mut deleted = 0;
    for id in store.scout_ids()? {
        for source in Source::ALL {
            let Some((samples, disks)) = source.tables() else {
                continue;
            };
            for table in [samples, disks] {
                deleted += store
                    .conn
                    .prepare_cached(&format!(
                        "DELETE FROM {table} WHERE scout_id = ?1 AND ts_ms < ?2"
                    ))?
                    .execute(params![id, now_ms - retention.of(source)])?;
            }
        }
    }
    Ok(deleted)
}

/// Wie `Store::series`, aber aus der gewählten Quelle. Bei Rollups muss `from_ms` ein
/// Vielfaches der Auflösung und `step_ms` ein Vielfaches davon sein (siehe [`plan`]).
pub fn series(
    store: &Store,
    source: Source,
    id: i64,
    from_ms: i64,
    to_ms: i64,
    step_ms: i64,
) -> Result<Vec<Bucket>> {
    let Some((table, _)) = source.tables() else {
        return store.series(id, from_ms, to_ms, step_ms);
    };
    let mut stmt = store.conn.prepare_cached(&format!(
        "SELECT (ts_ms - ?2) / ?4 AS bucket,
                SUM(cpu_avg * n) / (SUM(n) * 10.0),
                SUM(mem_avg * n) / (SUM(CASE WHEN mem_avg IS NOT NULL THEN n END) * 10.0),
                SUM(swap_avg * n) / (SUM(CASE WHEN swap_avg IS NOT NULL THEN n END) * 10.0),
                SUM(load1_avg * n) / (SUM(CASE WHEN load1_avg IS NOT NULL THEN n END) * 100.0),
                SUM(net_rx_avg * n) * 1.0 / SUM(n),
                SUM(net_tx_avg * n) * 1.0 / SUM(n),
                MAX(cpu_max) / 10.0,
                MAX(mem_max) / 10.0
         FROM {table}
         WHERE scout_id = ?1 AND ts_ms >= ?2 AND ts_ms < ?3
         GROUP BY bucket ORDER BY bucket"
    ))?;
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

/// Wie `Store::disk_series`, aber aus der gewählten Quelle.
pub fn disk_series(
    store: &Store,
    source: Source,
    id: i64,
    from_ms: i64,
    to_ms: i64,
    step_ms: i64,
) -> Result<Vec<DiskBucket>> {
    let Some((_, table)) = source.tables() else {
        return store.disk_series(id, from_ms, to_ms, step_ms);
    };
    let mut stmt = store.conn.prepare_cached(&format!(
        "SELECT (ts_ms - ?2) / ?4 AS bucket, mount, SUM(used_avg * n) / (SUM(n) * 10.0)
         FROM {table}
         WHERE scout_id = ?1 AND ts_ms >= ?2 AND ts_ms < ?3
         GROUP BY bucket, mount ORDER BY mount, bucket"
    ))?;
    let rows = stmt.query_map(params![id, from_ms, to_ms, step_ms.max(1)], |r| {
        Ok(DiskBucket {
            index: r.get(0)?,
            mount: r.get(1)?,
            used_pct: r.get(2)?,
        })
    })?;
    rows.collect()
}

/// Hintergrund-Task: verdichtet alle 30 s die vorgemerkten Stunden, beim ersten Lauf nach
/// dem Update auch den Bestand an Rohwerten.
pub async fn run(db: Db, retention: Retention) {
    let mut ticker = tokio::time::interval(INTERVAL);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        let started = Instant::now();
        let mut hours = 0;
        loop {
            let now = now_ms();
            let cutoff = now - retention.minute_ms;
            match db
                .write(move |s| roll_up(s, BATCH, BATCH_TIME, now, cutoff))
                .await
            {
                Ok(progress) => {
                    hours += progress.hours;
                    if !progress.more {
                        break;
                    }
                }
                Err(e) => {
                    log::error(format_args!("Rollups fehlgeschlagen: {e}"));
                    break;
                }
            }
        }
        if hours > BATCH {
            log::info(format_args!(
                "{hours} Stunden Messwerte verdichtet ({:.1} s)",
                started.elapsed().as_secs_f64()
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use fy_protocol::{CpuStats, DiskUsage, LoadAvg, MemoryStats, NetStats, Sample, Snapshot};

    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("b.db")).unwrap();
        (dir, store)
    }

    fn sample(ts_ms: i64, cpu: f32, disk_used: u64) -> Sample {
        Sample {
            seq: 0,
            snapshot: Snapshot {
                ts_ms,
                cpu: CpuStats {
                    usage_pct: cpu,
                    cores: 4,
                },
                memory: MemoryStats {
                    total_bytes: 1000,
                    used_bytes: (cpu as u64) * 10,
                    available_bytes: 1000 - (cpu as u64) * 10,
                    swap_total_bytes: 0,
                    swap_used_bytes: 0,
                },
                load: Some(LoadAvg {
                    one: cpu / 100.0,
                    five: 0.0,
                    fifteen: 0.0,
                }),
                disks: vec![DiskUsage {
                    mount: "/".into(),
                    fs_type: "ext4".into(),
                    total_bytes: 100,
                    used_bytes: disk_used,
                    available_bytes: 100 - disk_used,
                }],
                net: vec![NetStats {
                    interface: "eth0".into(),
                    rx_bytes_per_sec: (cpu as u64) * 100,
                    tx_bytes_per_sec: 1,
                }],
            },
        }
    }

    fn pending(store: &Store) -> Vec<(i64, i64)> {
        let mut stmt = store
            .conn
            .prepare("SELECT scout_id, hour_ms FROM rollup_pending ORDER BY scout_id, hour_ms")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn count(store: &Store, table: &str) -> i64 {
        store
            .conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn plan_picks_cheapest_source() {
        let r = Retention::from_days(7, 30, 730);
        let now = 1_000 * DAY_MS;
        let p = |step, range| plan(step, now - range, now, &r);
        let plan = |source, step_ms| Plan { source, step_ms };
        // Schritte wie von der Web-UI (~600 Punkte):
        // 6 h: 36 s → Rohwerte
        assert_eq!(p(36_000, 6 * HOUR_MS), plan(Source::Raw, 36_000));
        // 24 h: 144 s → 3 min aus Minuten
        assert_eq!(p(144_000, DAY_MS), plan(Source::Minute, 3 * MINUTE_MS));
        // 7 Tage: 1008 s → 20 min aus zehn Minuten
        assert_eq!(
            p(1_008_000, 7 * DAY_MS),
            plan(Source::TenMinutes, 20 * MINUTE_MS)
        );
        // 30 Tage: 4320 s → 2 h aus Stunden
        assert_eq!(p(4_320_000, 30 * DAY_MS), plan(Source::Hour, 2 * HOUR_MS));
        // 1 Jahr: 52 560 s → 1 Tag
        assert_eq!(p(52_560_000, 365 * DAY_MS), plan(Source::Hour, DAY_MS));
        assert_eq!(p(3 * DAY_MS + 1, 1_000 * DAY_MS).step_ms, 4 * DAY_MS);
        // 7 min passen nicht in Zehn-Minuten-Zeilen, 10 min schon.
        assert_eq!(
            p(7 * MINUTE_MS, DAY_MS),
            plan(Source::TenMinutes, 10 * MINUTE_MS)
        );

        // Reicht die Aufbewahrung nicht, wird die nächstgröbere Quelle genommen.
        assert_eq!(p(30_000, 8 * DAY_MS), plan(Source::Minute, MINUTE_MS));
        assert_eq!(p(5 * MINUTE_MS, 31 * DAY_MS), plan(Source::Hour, HOUR_MS));
        assert_eq!(p(HOUR_MS, 5_000 * DAY_MS).source, Source::Hour);
    }

    #[test]
    fn retention_never_shrinks_with_coarser_resolution() {
        let r = Retention::from_days(60, 30, 10);
        assert_eq!(r.minute_ms, 60 * DAY_MS);
        assert_eq!(r.hour_ms, 60 * DAY_MS);
    }

    #[test]
    fn rolls_up_minutes_and_hours() {
        let (_d, mut store) = store();
        let id = store.add_scout("a:1", None, None, &[], 0).unwrap();
        let h = 10 * HOUR_MS;
        // Minute 0: 10 % und 30 %, Minute 1: 50 %; Disk 40 → 60 belegt.
        store
            .store_page(
                id,
                &[
                    sample(h, 10.0, 40),
                    sample(h + 30_000, 30.0, 40),
                    sample(h + MINUTE_MS, 50.0, 60),
                ],
            )
            .unwrap();
        assert_eq!(pending(&store), [(id, h)]);
        assert_eq!(roll_up_all(&mut store, 0).unwrap(), 1);
        assert!(pending(&store).is_empty());

        let minutes = series(&store, Source::Minute, id, h, h + HOUR_MS, MINUTE_MS).unwrap();
        assert_eq!(minutes.len(), 2);
        assert_eq!(
            (minutes[0].cpu, minutes[0].cpu_max, minutes[1].cpu),
            (20.0, 30.0, 50.0)
        );
        assert_eq!(minutes[0].mem, Some(20.0));
        assert_eq!(minutes[0].swap, None, "ohne Swap kein Wert");
        assert_eq!(minutes[0].load1, Some(0.2));
        assert_eq!(minutes[0].net_rx, 2_000.0);

        let ten = series(
            &store,
            Source::TenMinutes,
            id,
            h,
            h + HOUR_MS,
            10 * MINUTE_MS,
        )
        .unwrap();
        assert_eq!((ten.len(), ten[0].cpu, ten[0].cpu_max), (1, 30.0, 50.0));

        let hour = series(&store, Source::Hour, id, h, h + HOUR_MS, HOUR_MS).unwrap();
        assert_eq!(hour.len(), 1);
        // gewichtet nach Rohwerten: (10 + 30 + 50) / 3
        assert_eq!((hour[0].cpu, hour[0].cpu_max), (30.0, 50.0));
        assert_eq!(hour[0].mem_max, Some(50.0));

        // Raw und Rollups liefern dasselbe Mittel.
        let raw = series(&store, Source::Raw, id, h, h + HOUR_MS, HOUR_MS).unwrap();
        assert_eq!(raw[0].cpu, hour[0].cpu);

        let disks = disk_series(&store, Source::Hour, id, h, h + HOUR_MS, HOUR_MS).unwrap();
        assert_eq!(disks.len(), 1);
        let pct = disks[0].used_pct.unwrap();
        assert!((pct - (40.0 + 40.0 + 60.0) / 3.0).abs() < 0.05, "{pct}");
        let minute_disks =
            disk_series(&store, Source::Minute, id, h, h + HOUR_MS, MINUTE_MS).unwrap();
        assert_eq!(minute_disks[1].used_pct, Some(60.0));
    }

    #[test]
    fn late_samples_update_old_windows_idempotently() {
        let (_d, mut store) = store();
        let id = store.add_scout("a:1", None, None, &[], 0).unwrap();
        let h = 100 * HOUR_MS;
        store.store_page(id, &[sample(h, 10.0, 50)]).unwrap();
        store
            .store_page(id, &[sample(h + 5 * HOUR_MS, 90.0, 50)])
            .unwrap();
        roll_up_all(&mut store, 0).unwrap();
        let first = series(&store, Source::Hour, id, h, h + 6 * HOUR_MS, HOUR_MS).unwrap();
        assert_eq!(first[0].cpu, 10.0);

        // Ein Scout liefert nach einem Ausfall Werte für eine Stunde von vor fünf Stunden nach.
        store
            .store_page(id, &[sample(h + 10 * MINUTE_MS, 30.0, 50)])
            .unwrap();
        assert_eq!(pending(&store), [(id, h)], "nur die betroffene Stunde");
        // Doppelt gelieferte Werte merken nichts vor.
        store
            .store_page(id, &[sample(h + 5 * HOUR_MS, 90.0, 50)])
            .unwrap();
        assert_eq!(pending(&store).len(), 1);
        roll_up_all(&mut store, 0).unwrap();
        let second = series(&store, Source::Hour, id, h, h + 6 * HOUR_MS, HOUR_MS).unwrap();
        assert_eq!((second[0].cpu, second[0].cpu_max), (20.0, 30.0));
        assert_eq!(second[1].cpu, 90.0, "andere Stunden unverändert");

        // Erneutes Verdichten ändert nichts.
        store
            .conn
            .execute("INSERT INTO rollup_pending VALUES (?1, ?2)", params![id, h])
            .unwrap();
        roll_up_all(&mut store, 0).unwrap();
        assert_eq!(
            series(&store, Source::Hour, id, h, h + 6 * HOUR_MS, HOUR_MS).unwrap(),
            second
        );
        assert_eq!(count(&store, "samples_1m"), 3);
        assert_eq!(count(&store, "samples_10m"), 3);
        assert_eq!(count(&store, "samples_1h"), 2);
    }

    #[test]
    fn raw_cleanup_waits_for_rollup_and_rollups_expire() {
        let (_d, mut store) = store();
        let id = store.add_scout("a:1", None, None, &[], 0).unwrap();
        let day = 50 * DAY_MS;
        store
            .store_page(id, &[sample(day, 10.0, 50), sample(day + DAY_MS, 20.0, 50)])
            .unwrap();
        assert_eq!(
            store.cleanup(day + DAY_MS).unwrap(),
            0,
            "noch nicht verdichtet"
        );
        roll_up_all(&mut store, 0).unwrap();
        assert_eq!(store.cleanup(day + DAY_MS).unwrap(), 2, "1 Sample + 1 Disk");

        let retention = Retention::from_days(1, 30, 365);
        // Grenze der Minuten-Aufbewahrung zwischen den beiden Werten
        let now = day + 30 * DAY_MS + DAY_MS / 2;
        let deleted = cleanup(&store, now, &retention).unwrap();
        assert_eq!(
            deleted, 4,
            "Minuten und zehn Minuten des ersten Tages, je mit Disk"
        );
        assert_eq!(count(&store, "samples_1m"), 1);
        assert_eq!(count(&store, "samples_1h"), 2);

        // Verspätete Werte vor der Minuten-Aufbewahrung ändern eine vorhandene Stunde nicht mehr …
        store
            .store_page(id, &[sample(day + 1_000, 99.0, 50)])
            .unwrap();
        roll_up_all(&mut store, day + DAY_MS).unwrap();
        assert!(pending(&store).is_empty());
        let hour = series(&store, Source::Hour, id, day, day + HOUR_MS, HOUR_MS).unwrap();
        assert_eq!(hour[0].cpu, 10.0);
        // … fehlt die Stunde aber (Bestand beim Update), wird sie berechnet.
        store
            .store_page(id, &[sample(day - DAY_MS, 42.0, 50)])
            .unwrap();
        roll_up_all(&mut store, day + DAY_MS).unwrap();
        let old = series(&store, Source::Hour, id, day - DAY_MS, day, HOUR_MS).unwrap();
        assert_eq!(old[0].cpu, 42.0);
    }

    #[test]
    fn deleting_scout_removes_rollups() {
        let (_d, mut store) = store();
        let id = store.add_scout("a:1", None, None, &[], 0).unwrap();
        store.store_page(id, &[sample(HOUR_MS, 10.0, 50)]).unwrap();
        roll_up_all(&mut store, 0).unwrap();
        store
            .store_page(id, &[sample(2 * HOUR_MS, 10.0, 50)])
            .unwrap();
        assert!(store.delete_scout(id).unwrap());
        for table in [
            "samples_1m",
            "samples_10m",
            "samples_1h",
            "disk_samples_1m",
            "disk_samples_10m",
            "disk_samples_1h",
            "rollup_pending",
        ] {
            assert_eq!(count(&store, table), 0, "{table}");
        }
    }
}
