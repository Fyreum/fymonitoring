mod accounts;
mod alerts;
mod api;
mod auth;
mod client;
mod config;
mod install;
mod log;
mod poller;
mod rollup;
#[cfg(test)]
mod rollup_bench;
mod store;
mod tls;
mod updates;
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
use crate::config::Config;
use crate::poller::Pollers;
use crate::rollup::Retention;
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
  fybasecamp healthcheck          Prüfen, ob das laufende Basecamp antwortet (Exit-Code 0/1)
  fybasecamp version              Version anzeigen

Passwörter werden im Terminal abgefragt oder, ohne Terminal, als erste Zeile von stdin gelesen.

Optionen:
  --config <pfad>   Konfigurationsdatei. Ohne Angabe: $FYBASECAMP_CONFIG, sonst
                    ./basecamp.toml, sonst /etc/fybasecamp/basecamp.toml; fehlt alles: Defaults
";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut positional: Vec<String> = Vec::new();
    let mut config_path: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => match args.next() {
                Some(path) => config_path = Some(path.into()),
                None => return usage_error("--config braucht einen Pfad"),
            },
            _ if arg.starts_with("--config=") => {
                config_path = Some(arg["--config=".len()..].into());
            }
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
    let config_path = config_path.unwrap_or_else(config::default_path);
    let result = match command {
        "serve" => serve(&config_path),
        "fingerprint" => fingerprint(&config_path),
        "healthcheck" => healthcheck(&config_path),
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
    let (config, identity) = load(config_path)?;
    align_ownership(&config.data_dir);
    println!("{}", identity.fingerprint);
    Ok(())
}

/// Gehört das Datenverzeichnis dem Dienst-Benutzer, bekommen von root angelegte Dateien
/// (Datenbank, Zertifikat, Schlüssel) denselben Besitzer – sonst könnte der Dienst sie nach
/// `sudo fybasecamp user add …` nicht mehr schreiben. Ohne root-Rechte ändert sich nichts.
/// `lchown`: Das Verzeichnis gehört dem Dienst; ein zwischen Prüfung und Änderung abgelegter
/// Symlink lenkt root nicht auf eine fremde Datei.
pub fn align_ownership(data_dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(dir) = std::fs::metadata(data_dir) else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(data_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_file() && (meta.uid() != dir.uid() || meta.gid() != dir.gid()) {
                let _ = std::os::unix::fs::lchown(entry.path(), Some(dir.uid()), Some(dir.gid()));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = data_dir;
}

/// Für Docker-`HEALTHCHECK` und Monitoring: fragt `GET /api/v1/auth/session` beim laufenden
/// Basecamp ab. Kommt ohne HTTP-Client aus, damit das Image keine Shell und kein curl braucht.
/// Mit eingebautem HTTPS per TLS, ohne das Zertifikat zu prüfen (siehe [`tls::healthcheck_stream`]).
fn healthcheck(config_path: &Path) -> Result<(), String> {
    use std::io::{Read, Write};
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpStream};

    let config = Config::load(config_path)?;
    let mut addr = config.listen;
    if addr.ip().is_unspecified() {
        addr.set_ip(match addr.ip() {
            IpAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
            IpAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
        });
    }
    let timeout = Duration::from_secs(5);
    let mut stream =
        TcpStream::connect_timeout(&addr, timeout).map_err(|e| format!("{addr}: {e}"))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    fn exchange(stream: &mut (impl Read + Write)) -> std::io::Result<[u8; 12]> {
        stream.write_all(b"GET /api/v1/auth/session HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
        let mut head = [0u8; 12];
        stream.read_exact(&mut head)?;
        Ok(head)
    }
    let head = if config.tls().is_some() {
        exchange(&mut tls::healthcheck_stream(stream, addr.ip())?)
    } else {
        exchange(&mut stream)
    }
    .map_err(|e| format!("{addr}: {e}"))?;
    // "HTTP/1.x 200"
    if head.starts_with(b"HTTP/1.") && &head[9..12] == b"200" {
        println!("ok");
        Ok(())
    } else {
        Err(format!(
            "{addr}: unerwartete Antwort {:?}",
            String::from_utf8_lossy(&head)
        ))
    }
}

fn serve(config_path: &Path) -> Result<(), String> {
    let (config, identity) = load(config_path)?;
    let web_tls = match config.tls() {
        Some(source) => Some(tls::WebTls::load(&source, &config.data_dir, config.listen)?),
        None => None,
    };
    let db_path = config.db_path();
    let db = Db::open(&db_path).map_err(|e| format!("{}: {e}", db_path.display()))?;
    let fingerprint = identity.fingerprint;
    let auth = Auth::new()?.with_native_tls(web_tls.is_some());

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;

    runtime.block_on(async move {
        let identity = Arc::new(identity);
        let updater = updates::Updater::new(
            db.clone(),
            identity.clone(),
            config.scout_dir(),
            config.auto_update_scouts,
        );
        if config.auto_update_scouts {
            log::info(format_args!(
                "Scouts werden automatisch aktualisiert (auto_update_scouts)"
            ));
        }
        let pollers = Pollers::new(
            db.clone(),
            identity,
            updater.clone(),
            Duration::from_secs(config.poll_interval_secs.into()),
        );
        let ids = db.read(|s| s.scout_ids()).await.map_err(|e| e.to_string())?;
        for &id in &ids {
            pollers.start(id);
        }
        let users = db.read(|s| s.user_count()).await.map_err(|e| e.to_string())?;
        let alerts = alerts::Alerts::new(
            db.clone(),
            Duration::from_secs(config.poll_interval_secs.into()),
        )?;
        tokio::spawn(alerts.clone().run());

        let state = Arc::new(ApiState {
            db: db.clone(),
            pollers,
            updater,
            fingerprint,
            poll_interval_secs: config.poll_interval_secs,
            scout_dir: config.scout_dir(),
            auth,
            retention: config.retention(),
            config: config.clone(),
            config_path: config_path.to_path_buf(),
            alerts,
        });
        let app = api::router(state.clone())
            .merge(install::router(config.scout_dir()))
            .fallback(web::static_files)
            .layer(axum::middleware::map_response(web::security_headers));
        let app = match web_tls {
            Some(_) => app.layer(axum::middleware::map_response(
                tls::strict_transport_security,
            )),
            None => app,
        };

        let listener = tokio::net::TcpListener::bind(config.listen)
            .await
            .map_err(|e| format!("{}: {e}", config.listen))?;
        let scheme = if web_tls.is_some() { "https" } else { "http" };
        log::info(format_args!(
            "fybasecamp {BUILD} auf {scheme}://{}, {} Scouts, {users} Konten, Fingerprint {fingerprint}",
            config.listen,
            ids.len()
        ));
        if users == 0 {
            state.auth.setup_code();
        }
        match &web_tls {
            Some(web_tls) if web_tls.self_signed => log::info(format_args!(
                "HTTPS mit selbstsigniertem Zertifikat ({}); Browser warnen beim ersten \
                 Aufruf. Fingerprint zum Abgleich: {}",
                config.data_dir.join(tls::WEB_CERT_FILE).display(),
                web_tls.fingerprint
            )),
            Some(web_tls) => log::info(format_args!(
                "HTTPS-Zertifikat {}, Fingerprint {}",
                config.tls_cert.as_deref().unwrap_or(Path::new("")).display(),
                web_tls.fingerprint
            )),
            None if !config.listen.ip().is_loopback() => log::warn(format_args!(
                "Web-UI lauscht auf {} ohne HTTPS – eingebautes HTTPS (tls_cert/tls_key oder \
                 tls_self_signed) einschalten oder einen Reverse-Proxy mit HTTPS vorschalten, \
                 sonst gehen Passwörter unverschlüsselt übers Netz",
                config.listen
            )),
            None => {}
        }

        tokio::spawn(rollup::run(db.clone(), config.retention()));
        tokio::spawn(cleanup_loop(db, config.retention()));
        let app = app.into_make_service_with_connect_info::<SocketAddr>();
        match web_tls {
            Some(web_tls) => {
                use axum::serve::ListenerExt;
                // tap_io: liefert die `Connected`-Implementierung für `ConnectInfo<SocketAddr>`.
                let listener = tls::TlsListener::new(listener, web_tls.acceptor())
                    .map_err(|e| e.to_string())?
                    .tap_io(|_| {});
                tokio::spawn(web_tls.watch());
                axum::serve(listener, app)
                    .with_graceful_shutdown(shutdown_signal())
                    .await
            }
            None => {
                axum::serve(listener, app)
                    .with_graceful_shutdown(shutdown_signal())
                    .await
            }
        }
        .map_err(|e| e.to_string())?;
        log::info(format_args!("beende"));
        Ok(())
    })
}

async fn cleanup_loop(db: Db, retention: Retention) {
    let mut ticker = tokio::time::interval(CLEANUP_INTERVAL);
    loop {
        ticker.tick().await;
        let now = now_ms();
        let cutoff = now - retention.raw_ms;
        match db.write(move |s| s.cleanup(cutoff)).await {
            Ok(0) => {}
            Ok(n) => log::info(format_args!("{n} alte Messwerte gelöscht")),
            Err(e) => log::error(format_args!("Aufräumen fehlgeschlagen: {e}")),
        }
        match db.write(move |s| rollup::cleanup(s, now, &retention)).await {
            Ok(0) => {}
            Ok(n) => log::info(format_args!("{n} alte Rollups gelöscht")),
            Err(e) => log::error(format_args!("Aufräumen der Rollups fehlgeschlagen: {e}")),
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
