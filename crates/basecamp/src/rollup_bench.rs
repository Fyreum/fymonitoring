//! Messung der Zeitreihen-Abfragen mit und ohne Rollups auf synthetischen Daten.
//!
//! ```sh
//! cargo test --release -p fybasecamp rollup_bench -- --ignored --nocapture
//! ```
//! Umgebungsvariablen: `FY_BENCH_SCOUTS` (Default 40), `FY_BENCH_DAYS` (30),
//! `FY_BENCH_DB` (Pfad der Datenbank; Default: temporär, wird danach gelöscht).

use std::time::Instant;

use fy_protocol::{CpuStats, DiskUsage, LoadAvg, MemoryStats, NetStats, Sample, Snapshot};

use crate::rollup::{self, DAY_MS, Retention, Source};
use crate::store::Store;

fn env(name: &str, default: i64) -> i64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Einfacher, reproduzierbarer Zufall (xorshift).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn sample(ts_ms: i64, cpu: f64, mem: f64, disk: f64) -> Sample {
    let gb = 1_000_000_000u64;
    let mem_used = (mem / 100.0 * 16.0 * gb as f64) as u64;
    let root_used = (disk / 100.0 * 80.0 * gb as f64) as u64;
    Sample {
        seq: 0,
        snapshot: Snapshot {
            ts_ms,
            cpu: CpuStats {
                usage_pct: cpu as f32,
                cores: 8,
            },
            memory: MemoryStats {
                total_bytes: 16 * gb,
                used_bytes: mem_used,
                available_bytes: 16 * gb - mem_used,
                swap_total_bytes: 4 * gb,
                swap_used_bytes: gb / 10,
            },
            load: Some(LoadAvg {
                one: (cpu / 100.0 * 8.0) as f32,
                five: 1.0,
                fifteen: 1.0,
            }),
            disks: vec![
                DiskUsage {
                    mount: "/".into(),
                    fs_type: "ext4".into(),
                    total_bytes: 80 * gb,
                    used_bytes: root_used,
                    available_bytes: 76 * gb - root_used,
                },
                DiskUsage {
                    mount: "/var/lib/data".into(),
                    fs_type: "xfs".into(),
                    total_bytes: 500 * gb,
                    used_bytes: 300 * gb,
                    available_bytes: 200 * gb,
                },
            ],
            net: vec![NetStats {
                interface: "eth0".into(),
                rx_bytes_per_sec: (cpu * 20_000.0) as u64,
                tx_bytes_per_sec: (cpu * 5_000.0) as u64,
            }],
        },
    }
}

fn table_sizes(store: &Store) -> Vec<(String, f64)> {
    let mut stmt = store
        .conn
        .prepare("SELECT name, SUM(pgsize) FROM dbstat GROUP BY name ORDER BY 2 DESC")
        .unwrap();
    stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as f64 / 1e6))
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn print_sizes(store: &Store, label: &str) {
    let sizes = table_sizes(store);
    let total: f64 = sizes.iter().map(|(_, mb)| mb).sum();
    println!("\nGröße {label}: {total:.0} MB");
    for (name, mb) in sizes.iter().filter(|(_, mb)| *mb >= 0.1) {
        println!("  {name:<24} {mb:>8.1} MB");
    }
}

/// Wie die Web-UI: höchstens 600 Punkte, mindestens 15 s (1,5 × Messintervall).
fn client_step(range_ms: i64) -> i64 {
    15_000.max((range_ms / 600 + 999) / 1000 * 1000)
}

/// Wie `GET /api/v1/series`: alle Scouts (oder einer samt Disks); Median aus fünf Läufen in ms.
fn time_series(
    store: &Store,
    ids: &[i64],
    one: bool,
    source: Source,
    range: i64,
    step: i64,
    now: i64,
) -> (f64, usize) {
    let from = (now - range).div_euclid(step) * step;
    let mut times = Vec::new();
    let mut rows = 0;
    for _ in 0..5 {
        let started = Instant::now();
        rows = 0;
        for &id in if one { &ids[..1] } else { ids } {
            rows += rollup::series(store, source, id, from, now, step)
                .unwrap()
                .len();
            if one {
                rows += rollup::disk_series(store, source, id, from, now, step)
                    .unwrap()
                    .len();
            }
        }
        times.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    (times[2], rows)
}

#[test]
#[ignore = "Messung, dauert Minuten"]
fn rollup_bench() {
    let scouts = env("FY_BENCH_SCOUTS", 40);
    let days = env("FY_BENCH_DAYS", 30);
    let dir = tempfile::tempdir().unwrap();
    let path = std::env::var("FY_BENCH_DB")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| dir.path().join("bench.db"));
    let _ = std::fs::remove_file(&path);
    let mut store = Store::open(&path).unwrap();

    let now = crate::now_ms() / 10_000 * 10_000;
    let start = now - days * DAY_MS;
    let started = Instant::now();
    let mut ids = Vec::new();
    for s in 0..scouts {
        let id = store
            .add_scout(&format!("scout-{s}:7443"), None, None, &[], 0)
            .unwrap();
        ids.push(id);
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ (s as u64 + 1));
        let (mut cpu, mut mem) = (30.0, 50.0);
        let mut page = Vec::with_capacity(1000);
        let mut ts = start;
        while ts < now {
            cpu = (cpu + (rng.next() - 0.5) * 8.0 + (30.0 - cpu) * 0.05).clamp(0.0, 100.0);
            mem = (mem + (rng.next() - 0.5) * 1.0 + (50.0 - mem) * 0.01).clamp(0.0, 100.0);
            let spike = if rng.next() < 0.01 { 40.0 } else { 0.0 };
            let disk = 40.0 + 20.0 * (ts - start) as f64 / (now - start) as f64;
            page.push(sample(ts, (cpu + spike).min(100.0), mem, disk));
            if page.len() == 1000 {
                store.store_page(id, &page).unwrap();
                page.clear();
            }
            ts += 10_000;
        }
        store.store_page(id, &page).unwrap();
    }
    let samples: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM samples", [], |r| r.get(0))
        .unwrap();
    println!(
        "\n{scouts} Scouts × {days} Tage = {samples} Rohwerte erzeugt ({:.0} s)",
        started.elapsed().as_secs_f64()
    );

    // Vormerken wie bei der Migration
    let started = Instant::now();
    store
        .conn
        .execute_batch(
            "DELETE FROM rollup_pending;
             INSERT OR IGNORE INTO rollup_pending (scout_id, hour_ms)
             SELECT DISTINCT scout_id, ts_ms - ts_ms % 3600000 FROM samples;",
        )
        .unwrap();
    println!(
        "Migration: Stunden vormerken {:.1} s",
        started.elapsed().as_secs_f64()
    );
    print_sizes(&store, "nur Rohwerte");

    let ranges = [
        ("24 h", DAY_MS),
        ("7 Tage", 7 * DAY_MS),
        ("30 Tage", 30 * DAY_MS),
    ];
    println!("\nVorher (Rohwerte, Fensterbreite wie bisher):");
    for (label, range) in ranges {
        let step = client_step(range);
        let (all, rows_all) = time_series(&store, &ids, false, Source::Raw, range, step, now);
        let (one, _) = time_series(&store, &ids, true, Source::Raw, range, step, now);
        println!(
            "  {label:<8} step {:>5} s  alle Scouts {all:>8.1} ms ({rows_all} Fenster)  ein Scout + Disks {one:>7.1} ms",
            step / 1000
        );
    }

    let started = Instant::now();
    let hours = rollup::roll_up_all(&mut store, 0).unwrap();
    println!(
        "\nNachtragen: {hours} Stunden verdichtet in {:.1} s",
        started.elapsed().as_secs_f64()
    );

    // Laufender Betrieb: je Scout eine neue Seite in der aktuellen Stunde, dann ein Durchlauf.
    for &id in &ids {
        store
            .store_page(id, &[sample(now, 10.0, 50.0, 50.0)])
            .unwrap();
    }
    let started = Instant::now();
    rollup::roll_up_all(&mut store, 0).unwrap();
    println!(
        "Ein Durchlauf im Betrieb ({scouts} laufende Stunden): {:.0} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );

    // Für die Jahresansicht Stunden-Rollups für ein ganzes Jahr ergänzen.
    store
        .conn
        .execute(
            "INSERT OR IGNORE INTO samples_1h
             SELECT h.scout_id, h.ts_ms - k.d * 86400000 * ?1, h.n, h.cpu_avg, h.cpu_min,
                    h.cpu_max, h.mem_avg, h.mem_min, h.mem_max, h.swap_avg, h.swap_max,
                    h.load1_avg, h.load1_max, h.net_rx_avg, h.net_rx_max, h.net_tx_avg,
                    h.net_tx_max
             FROM samples_1h h,
                  (WITH RECURSIVE k(d) AS (SELECT 1 UNION ALL SELECT d + 1 FROM k
                                            WHERE d < 365 / ?1) SELECT d FROM k) k",
            [days],
        )
        .unwrap();
    store
        .conn
        .execute(
            "INSERT OR IGNORE INTO disk_samples_1h
             SELECT h.scout_id, h.ts_ms - k.d * 86400000 * ?1, h.mount, h.n, h.used_avg,
                    h.used_max
             FROM disk_samples_1h h,
                  (WITH RECURSIVE k(d) AS (SELECT 1 UNION ALL SELECT d + 1 FROM k
                                            WHERE d < 365 / ?1) SELECT d FROM k) k",
            [days],
        )
        .unwrap();
    print_sizes(&store, "mit Rollups (Stunden für 1 Jahr)");

    let retention = Retention::from_days(30, 30, 730);
    println!("\nNachher (günstigste Quelle):");
    for (label, range) in [
        ("24 h", DAY_MS),
        ("7 Tage", 7 * DAY_MS),
        ("30 Tage", 30 * DAY_MS),
        ("90 Tage", 90 * DAY_MS),
        ("1 Jahr", 365 * DAY_MS),
    ] {
        let plan = rollup::plan(client_step(range), now - range, now, &retention);
        let (all, rows_all) =
            time_series(&store, &ids, false, plan.source, range, plan.step_ms, now);
        let (one, _) = time_series(&store, &ids, true, plan.source, range, plan.step_ms, now);
        println!(
            "  {label:<8} {:<3} step {:>6} s  alle Scouts {all:>8.1} ms ({rows_all} Fenster)  ein Scout + Disks {one:>7.1} ms",
            plan.source.as_str(),
            plan.step_ms / 1000
        );
    }
}
