mod collector;
mod config;
mod log;
mod server;
mod store;
mod update;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fy_protocol::{Build, Fingerprint, PROTOCOL_VERSION, Scope};
use tokio::time::MissedTickBehavior;

use crate::collector::Collector;
use crate::config::{Config, DEFAULT_CONFIG_PATH};
use crate::server::AppState;
use crate::store::Store;

/// Build-Nummer dieses Binaries, gesetzt über `FY_BUILD` beim Kompilieren.
pub const BUILD: Build = Build::parse_const(env!("FY_BUILD"));
/// Target-Triple, für das dieses Binary gebaut wurde.
pub const TARGET: &str = env!("FY_TARGET");

const CLEANUP_INTERVAL: Duration = Duration::from_secs(60);

const USAGE: &str = "\
fyscout – FyMonitoring Scout

Verwendung:
  fyscout run                               Scout starten
  fyscout trust <fingerprint> [--readonly]  Einem Basecamp vertrauen (oder Scope ändern)
  fyscout untrust <fingerprint>             Ein Basecamp entfernen
  fyscout basecamps                         Vertraute Basecamps anzeigen
  fyscout fingerprint                       Eigenen Zertifikats-Fingerprint anzeigen
  fyscout version                           Version anzeigen
  fyscout preflight                         Vor dem Start (systemd): nach einem Update die
                                            Startversuche zählen, bei Abstürzen zurückrollen

Optionen:
  --config <pfad>   Konfigurationsdatei (Default: /etc/fyscout/config.toml)
  --readonly        Basecamp darf nur lesen, keine Updates einspielen
";

struct Args {
    command: String,
    positional: Vec<String>,
    config: PathBuf,
    readonly: bool,
}

fn parse_args(raw: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut args = Args {
        command: String::new(),
        positional: Vec::new(),
        config: PathBuf::from(DEFAULT_CONFIG_PATH),
        readonly: false,
    };
    let mut raw = raw.into_iter();
    while let Some(arg) = raw.next() {
        match arg.as_str() {
            "--config" => args.config = raw.next().ok_or("--config braucht einen Pfad")?.into(),
            "--readonly" => args.readonly = true,
            "-h" | "--help" => args.command = "help".into(),
            "-V" | "--version" => args.command = "version".into(),
            _ if arg.starts_with("--config=") => args.config = arg["--config=".len()..].into(),
            _ if arg.starts_with('-') => return Err(format!("unbekannte Option: {arg}")),
            _ if args.command.is_empty() => args.command = arg,
            _ => args.positional.push(arg),
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            eprint!("fehler: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let result = match args.command.as_str() {
        "run" => run(&args),
        "trust" => trust(&args),
        "untrust" => untrust(&args),
        "basecamps" => list_basecamps(&args),
        "fingerprint" => fingerprint(&args),
        "version" => {
            // Die erste Zeile prüft auch ein laufender Scout vor dem Update (`update.rs`).
            println!("fyscout {BUILD} (protocol {PROTOCOL_VERSION}, {TARGET})");
            match update::public_key() {
                Some(key) => println!("Updates: signiert mit {key}"),
                None => println!("Updates: keine (ohne Schlüssel gebaut)"),
            }
            Ok(())
        }
        "preflight" => preflight(),
        "help" => {
            print!("{USAGE}");
            Ok(())
        }
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log::error(format_args!("{e}"));
            ExitCode::FAILURE
        }
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn load_config(args: &Args) -> Result<Config, String> {
    let config = Config::load(&args.config)?;
    std::fs::create_dir_all(&config.data_dir)
        .map_err(|e| format!("{}: {e}", config.data_dir.display()))?;
    Ok(config)
}

fn open_store(config: &Config) -> Result<Store, String> {
    let path = config.db_path();
    Store::open(&path).map_err(|e| format!("{}: {e}", path.display()))
}

fn fingerprint_arg(args: &Args) -> Result<Fingerprint, String> {
    match args.positional.as_slice() {
        [fp] => fp.parse().map_err(|e| format!("{e}")),
        _ => Err("genau ein Fingerprint erwartet".into()),
    }
}

/// Läuft eine CLI-Aktion als root (z. B. `sudo fyscout trust` statt `sudo -u fyscout …`),
/// gehören neu angelegte Dateien root – der Dienst-Benutzer könnte sie dann nicht schreiben.
/// Daher werden sie dem Besitzer des Datenverzeichnisses übergeben. Ohne root-Rechte ist das
/// ein No-op. `lchown`: Das Verzeichnis gehört dem Dienst; einem dort abgelegten Symlink
/// folgt root nicht.
fn fix_ownership(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(meta) = std::fs::metadata(dir) else {
            return;
        };
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let _ = std::os::unix::fs::lchown(entry.path(), Some(meta.uid()), Some(meta.gid()));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}

fn trust(args: &Args) -> Result<(), String> {
    let fingerprint = fingerprint_arg(args)?;
    let scope = if args.readonly {
        Scope::ReadOnly
    } else {
        Scope::Update
    };
    let config = load_config(args)?;
    let store = open_store(&config)?;
    let added = store
        .trust(&fingerprint, scope, now_ms())
        .map_err(|e| e.to_string())?;
    drop(store);
    fix_ownership(&config.data_dir);
    if added {
        println!("Basecamp {fingerprint} wird vertraut (Scope: {scope}).");
    } else {
        println!("Scope von Basecamp {fingerprint} ist jetzt {scope}.");
    }
    if scope.allows_update() && !config.allow_updates {
        println!("Hinweis: allow_updates = false in der Konfiguration, Updates bleiben gesperrt.");
    }
    Ok(())
}

fn untrust(args: &Args) -> Result<(), String> {
    let fingerprint = fingerprint_arg(args)?;
    let config = load_config(args)?;
    let removed = open_store(&config)?
        .untrust(&fingerprint)
        .map_err(|e| e.to_string())?;
    if removed {
        println!("Basecamp {fingerprint} entfernt.");
        Ok(())
    } else {
        Err(format!("Basecamp {fingerprint} war nicht vertraut"))
    }
}

fn list_basecamps(args: &Args) -> Result<(), String> {
    let config = load_config(args)?;
    let store = open_store(&config)?;
    let basecamps = store.basecamps().map_err(|e| e.to_string())?;
    if basecamps.is_empty() {
        println!("Keine vertrauten Basecamps.");
        return Ok(());
    }
    let now = now_ms();
    for b in basecamps {
        let last = b.last_ack_ms.map_or("nie abgerufen".to_owned(), |ms| {
            format!("zuletzt vor {}", human_duration(now.saturating_sub(ms)))
        });
        println!(
            "{}  {:<9}  bestätigt bis {}, {last}",
            b.fingerprint, b.scope, b.acked_seq
        );
    }
    let buffered = store.sample_count().map_err(|e| e.to_string())?;
    println!("\n{buffered} Messwerte gepuffert.");
    Ok(())
}

fn human_duration(ms: i64) -> String {
    let s = ms / 1000;
    match s {
        ..60 => format!("{s} s"),
        60..3600 => format!("{} min", s / 60),
        3600..86_400 => format!("{} h", s / 3600),
        _ => format!("{} d", s / 86_400),
    }
}

fn fingerprint(args: &Args) -> Result<(), String> {
    let config = load_config(args)?;
    let identity =
        fy_tls::load_or_create(&config.data_dir, "fyscout").map_err(|e| e.to_string())?;
    fix_ownership(&config.data_dir);
    println!("{}", identity.fingerprint);
    Ok(())
}

/// `ExecStartPre` der systemd-Unit; läuft als `fyscout.prev preflight`, also mit dem Build vor
/// dem letzten Update. Scheitert nie, damit der Start nicht daran hängt.
fn preflight() -> Result<(), String> {
    let result = update::Paths::of_current_exe().and_then(|paths| update::preflight(&paths));
    match result {
        Ok(update::Preflight::Idle) => {}
        Ok(update::Preflight::Attempt { build, attempt }) => log::info(format_args!(
            "Update auf {build}: Startversuch {attempt} von {}",
            update::MAX_START_ATTEMPTS
        )),
        Ok(update::Preflight::RolledBack { build }) => log::error(format_args!(
            "Update auf {build} ist {}-mal nicht hochgekommen – vorheriger Build wiederhergestellt",
            update::MAX_START_ATTEMPTS
        )),
        Ok(update::Preflight::NoPrevious { build }) => log::error(format_args!(
            "Update auf {build} ist {}-mal nicht hochgekommen, aber fyscout.prev fehlt",
            update::MAX_START_ATTEMPTS
        )),
        Err(e) => log::error(format_args!("preflight: {e}")),
    }
    Ok(())
}

fn run(args: &Args) -> Result<(), String> {
    if !cfg!(target_os = "linux") {
        return Err("fyscout run wird bisher nur unter Linux unterstützt".into());
    }
    let config = load_config(args)?;
    let identity =
        fy_tls::load_or_create(&config.data_dir, "fyscout").map_err(|e| e.to_string())?;
    let tls = server::tls_config(&identity).map_err(|e| format!("TLS: {e}"))?;
    let store = open_store(&config)?;
    let scout_id = store.scout_id().map_err(|e| e.to_string())?;

    let state = Arc::new(AppState {
        store: Mutex::new(store),
        scout_id,
        hostname: collector::hostname(),
        name: config.name.clone(),
        sample_interval_secs: config.sample_interval_secs,
        retention_hours: config.retention_hours,
        allow_updates: config.allow_updates,
        updater: update::Updater::new(),
    });
    if state.updater.key.is_none() && config.allow_updates {
        log::info(format_args!(
            "ohne Update-Schlüssel gebaut – Remote-Updates sind nicht möglich"
        ));
    }

    // Ein Thread genügt: Last ist gering, und jeder weitere Worker kostet Speicher.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;

    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind(config.listen)
            .await
            .map_err(|e| format!("{}: {e}", config.listen))?;
        log::info(format_args!(
            "fyscout {BUILD} lauscht auf {}, Fingerprint {}",
            config.listen, identity.fingerprint
        ));
        match state.store().basecamps() {
            Ok(b) if b.is_empty() => log::warn(format_args!(
                "noch kein Basecamp vertraut – siehe `fyscout trust`"
            )),
            _ => {}
        }

        let app = server::router(state.clone());
        let restart = state.updater.restart.clone();
        tokio::select! {
            _ = server::serve(listener, tls, app) => {}
            _ = sample_loop(&state, Duration::from_secs(config.sample_interval_secs.into())) => {}
            _ = cleanup_loop(&state, config.retention_ms()) => {}
            // Endet nie; bestätigt nach einer Weile ein frisch eingespieltes Update.
            _ = async {
                state.updater.confirm_when_healthy().await;
                std::future::pending::<()>().await
            } => {}
            _ = restart.notified() => log::info(format_args!("beende für das Update, systemd startet neu")),
            _ = server::shutdown_signal() => log::info(format_args!("beende")),
        }
        Ok(())
    })
}

async fn sample_loop(state: &AppState, every: Duration) {
    let mut collector = Collector::new();
    // Erste Messung nur als Basis für Raten (CPU, Netzwerk); sie wird nicht gespeichert.
    if let Err(e) = collector.sample(now_ms()) {
        log::error(format_args!("Messung fehlgeschlagen: {e}"));
    }
    let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        match collector.sample(now_ms()) {
            Ok(snapshot) => {
                if let Err(e) = state.store().insert(&snapshot) {
                    log::error(format_args!("Messwert nicht gespeichert: {e}"));
                }
            }
            Err(e) => log::error(format_args!("Messung fehlgeschlagen: {e}")),
        }
    }
}

async fn cleanup_loop(state: &AppState, retention_ms: i64) {
    let mut ticker = tokio::time::interval(CLEANUP_INTERVAL);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        if let Err(e) = state.store().cleanup(now_ms(), retention_ms) {
            log::error(format_args!("Aufräumen fehlgeschlagen: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args, String> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_commands_and_options() {
        let a = args(&[
            "trust",
            "sha256:ab",
            "--readonly",
            "--config",
            "/tmp/c.toml",
        ])
        .unwrap();
        assert_eq!(a.command, "trust");
        assert_eq!(a.positional, ["sha256:ab"]);
        assert!(a.readonly);
        assert_eq!(a.config, PathBuf::from("/tmp/c.toml"));

        let b = args(&["--config=/x.toml", "run"]).unwrap();
        assert_eq!(
            (b.command.as_str(), b.config),
            ("run", PathBuf::from("/x.toml"))
        );
    }

    #[test]
    fn rejects_unknown_options() {
        assert!(args(&["run", "--verbose"]).is_err());
        assert!(args(&["run", "--config"]).is_err());
    }

    #[test]
    fn durations() {
        assert_eq!(human_duration(5_000), "5 s");
        assert_eq!(human_duration(125_000), "2 min");
        assert_eq!(human_duration(7_200_000), "2 h");
    }
}
