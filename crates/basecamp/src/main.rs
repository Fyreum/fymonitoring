mod api;
mod auth;
mod client;
mod config;
mod install;
mod log;
mod poller;
mod store;
mod users;
mod web;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fy_protocol::{Build, PROTOCOL_VERSION};

use crate::api::ApiState;
use crate::auth::Auth;
use crate::config::{Config, DEFAULT_CONFIG_PATH};
use crate::poller::Pollers;
use crate::store::Db;

/// Build-Nummer dieses Binaries, gesetzt über `FY_BUILD` beim Kompilieren.
pub const BUILD: Build = Build::parse_const(env!("FY_BUILD"));

const CLEANUP_INTERVAL: Duration = Duration::from_secs(3600);

const USAGE: &str = "\
fybasecamp – FyMonitoring Basecamp

Verwendung:
  fybasecamp serve                Basecamp mit Web-UI starten
  fybasecamp fingerprint          Eigenen Zertifikats-Fingerprint anzeigen (für `fyscout trust`)
  fybasecamp user add <name>      Konto für die Web-UI anlegen
  fybasecamp user passwd <name>   Neues Passwort setzen und alle Sitzungen des Kontos beenden
  fybasecamp user remove <name>   Konto löschen
  fybasecamp user list            Konten anzeigen
  fybasecamp version              Version anzeigen

Passwörter werden im Terminal abgefragt oder, ohne Terminal, als erste Zeile von stdin gelesen.

Optionen:
  --config <pfad>   Konfigurationsdatei (Default: ./basecamp.toml, fehlt sie: Defaults)
";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut positional: Vec<String> = Vec::new();
    let mut config_path = PathBuf::from(DEFAULT_CONFIG_PATH);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => match args.next() {
                Some(path) => config_path = path.into(),
                None => return usage_error("--config braucht einen Pfad"),
            },
            _ if arg.starts_with("--config=") => config_path = arg["--config=".len()..].into(),
            "-h" | "--help" => positional.insert(0, "help".to_owned()),
            "-V" | "--version" => positional.insert(0, "version".to_owned()),
            _ if arg.starts_with('-') => return usage_error(&format!("unbekannte Option: {arg}")),
            _ => positional.push(arg),
        }
    }

    let (command, rest) = match positional.split_first() {
        Some((command, rest)) => (command.as_str(), rest),
        None => ("", &[][..]),
    };
    if command != "user" && command != "help" && command != "version" {
        if let Some(extra) = rest.first() {
            return usage_error(&format!("unerwartetes Argument: {extra}"));
        }
    }
    let result = match command {
        "serve" => serve(&config_path),
        "fingerprint" => fingerprint(&config_path),
        "user" => match users::parse(rest) {
            Ok(command) => users::run(&config_path, command),
            Err(message) => return usage_error(&message),
        },
        "version" => {
            println!("fybasecamp {BUILD} (protocol {PROTOCOL_VERSION})");
            Ok(())
        }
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

fn usage_error(message: &str) -> ExitCode {
    eprint!("fehler: {message}\n\n{USAGE}");
    ExitCode::from(2)
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn load(config_path: &Path) -> Result<(Config, fy_tls::Identity), String> {
    let config = Config::load(config_path)?;
    std::fs::create_dir_all(&config.data_dir)
        .map_err(|e| format!("{}: {e}", config.data_dir.display()))?;
    let identity =
        fy_tls::load_or_create(&config.data_dir, "fybasecamp").map_err(|e| e.to_string())?;
    Ok((config, identity))
}

fn fingerprint(config_path: &Path) -> Result<(), String> {
    let (_, identity) = load(config_path)?;
    println!("{}", identity.fingerprint);
    Ok(())
}

fn serve(config_path: &Path) -> Result<(), String> {
    let (config, identity) = load(config_path)?;
    let db_path = config.db_path();
    let db = Db::open(&db_path).map_err(|e| format!("{}: {e}", db_path.display()))?;
    let fingerprint = identity.fingerprint;
    let auth = Auth::new()?;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;

    runtime.block_on(async move {
        let pollers = Pollers::new(
            db.clone(),
            Arc::new(identity),
            Duration::from_secs(config.poll_interval_secs.into()),
        );
        let ids = db.read(|s| s.scout_ids()).await.map_err(|e| e.to_string())?;
        for &id in &ids {
            pollers.start(id);
        }
        let users = db.read(|s| s.user_count()).await.map_err(|e| e.to_string())?;

        let state = Arc::new(ApiState {
            db: db.clone(),
            pollers,
            fingerprint,
            poll_interval_secs: config.poll_interval_secs,
            scout_dir: config.scout_dir(),
            auth,
        });
        let app = api::router(state.clone())
            .merge(install::router(config.scout_dir()))
            .fallback(web::static_files)
            .layer(axum::middleware::map_response(web::security_headers));

        let listener = tokio::net::TcpListener::bind(config.listen)
            .await
            .map_err(|e| format!("{}: {e}", config.listen))?;
        log::info(format_args!(
            "fybasecamp {BUILD} auf http://{}, {} Scouts, {users} Konten, Fingerprint {fingerprint}",
            config.listen,
            ids.len()
        ));
        if users == 0 {
            state.auth.setup_code();
        }
        if !config.listen.ip().is_loopback() {
            log::warn(format_args!(
                "Web-UI ist ohne HTTPS von außen erreichbar – Passwörter gingen unverschlüsselt \
                 übers Netz. Einen Reverse-Proxy mit HTTPS vorschalten (siehe README)."
            ));
        }

        tokio::spawn(cleanup_loop(db, config.retention_ms()));
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(shutdown_signal())
            .await
            .map_err(|e| e.to_string())?;
        log::info(format_args!("beende"));
        Ok(())
    })
}

async fn cleanup_loop(db: Db, retention_ms: i64) {
    let mut ticker = tokio::time::interval(CLEANUP_INTERVAL);
    loop {
        ticker.tick().await;
        let now = now_ms();
        let cutoff = now - retention_ms;
        match db.write(move |s| s.cleanup(cutoff)).await {
            Ok(0) => {}
            Ok(n) => log::info(format_args!("{n} alte Messwerte gelöscht")),
            Err(e) => log::error(format_args!("Aufräumen fehlgeschlagen: {e}")),
        }
        if let Err(e) = db.write(move |s| s.cleanup_sessions(now)).await {
            log::error(format_args!(
                "Abgelaufene Sitzungen löschen fehlgeschlagen: {e}"
            ));
        }
    }
}

/// Wartet auf SIGTERM (systemd/Docker) oder Strg+C.
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("SIGTERM-Handler");
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
