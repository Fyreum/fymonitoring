//! Remote-Updates: signiertes Binary empfangen, per Umbenennen austauschen, von systemd neu
//! starten lassen und nach wiederholten Abstürzen automatisch zurückrollen.
//!
//! Dateien im Programmverzeichnis (`/opt/fyscout`, für den Dienst beschreibbar):
//!
//! | Datei             | Bedeutung                                                         |
//! |-------------------|-------------------------------------------------------------------|
//! | `fyscout`         | laufender Build                                                   |
//! | `fyscout.new`     | wird gerade empfangen; nur gültig signiert wird es umbenannt      |
//! | `fyscout.prev`    | der Build vor dem letzten Update (Rückfallebene)                  |
//! | `fyscout.pending` | Update noch nicht bestätigt: Build und Zahl der Startversuche     |
//! | `fyscout.failed`  | Build, der zurückgerollt wurde (wird dem Basecamp gemeldet)       |
//!
//! Ablauf: Der Scout schreibt `fyscout.pending`, verlinkt sich selbst als `fyscout.prev`,
//! benennt `fyscout.new` atomar in `fyscout` um und beendet sich; systemd (`Restart=always`)
//! startet den neuen Build. Vor jedem Start zählt `fyscout.prev preflight` (`ExecStartPre`)
//! die Versuche – bewusst mit dem *alten* Build, der nachweislich lief. Läuft der neue Build
//! [`HEALTHY_AFTER`] lang, löscht er `fyscout.pending`. Kommt er [`MAX_START_ATTEMPTS`]-mal
//! nicht so weit, benennt `preflight` `fyscout.prev` wieder in `fyscout` um.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode, header};
use fy_protocol::Build;
use fy_protocol::api::{
    HEADER_UPDATE_BUILD, HEADER_UPDATE_SIGNATURE, HEADER_UPDATE_TARGET, MAX_UPDATE_SIZE,
};
use fy_sign::{Manifest, PublicKey, Sha256, Signature};
use http_body_util::BodyExt;
use tokio::sync::Notify;

use crate::server::ApiError;
use crate::{BUILD, TARGET, log};

/// Public Key aus `FY_UPDATE_PUBKEY` beim Bauen; leer = Entwicklungs-Build ohne Updates.
const UPDATE_PUBKEY: &str = env!("FY_UPDATE_PUBKEY");

/// So oft darf ein neuer Build starten, bevor der vorherige zurückkommt.
pub const MAX_START_ATTEMPTS: u32 = 3;
/// So lange muss ein neuer Build laufen, bis das Update als gelungen gilt.
pub const HEALTHY_AFTER: Duration = Duration::from_secs(60);
/// Zeit für die Antwort an das Basecamp, bevor sich der Scout beendet.
const RESTART_DELAY: Duration = Duration::from_millis(500);
/// Höchstens so lange darf zwischen zwei Teilen des Bodys vergehen.
const BODY_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// `fyscout.new version` muss in dieser Zeit antworten.
const VERSION_TIMEOUT: Duration = Duration::from_secs(10);

const BINARY: &str = "fyscout";

/// Der einkompilierte Schlüssel, sofern vorhanden (build.rs hat das Format geprüft).
pub fn public_key() -> Option<PublicKey> {
    UPDATE_PUBKEY.parse().ok()
}

/// Dateien rund um das Scout-Binary, siehe Modul-Doku.
#[derive(Debug, Clone)]
pub struct Paths {
    pub exe: PathBuf,
    pub new: PathBuf,
    pub prev: PathBuf,
    pub pending: PathBuf,
    pub failed: PathBuf,
}

impl Paths {
    pub fn in_dir(dir: &Path) -> Paths {
        let file = |suffix: &str| dir.join(format!("{BINARY}{suffix}"));
        Paths {
            exe: file(""),
            new: file(".new"),
            prev: file(".prev"),
            pending: file(".pending"),
            failed: file(".failed"),
        }
    }

    /// Verzeichnis des laufenden Binaries. Auch `fyscout.prev preflight` findet so die
    /// Dateien, denn beide liegen nebeneinander.
    pub fn of_current_exe() -> io::Result<Paths> {
        let exe = std::env::current_exe()?;
        let dir = exe
            .parent()
            .ok_or_else(|| io::Error::other("Programmverzeichnis unbekannt"))?;
        Ok(Paths::in_dir(dir))
    }

    /// Für Updates muss das laufende Binary `<dir>/fyscout` sein – sonst würde eine andere
    /// Datei ersetzt als die, die systemd startet.
    fn of_running_scout() -> Result<Paths, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let paths = Paths::of_current_exe().map_err(|e| e.to_string())?;
        if exe.file_name() == paths.exe.file_name() {
            Ok(paths)
        } else {
            Err(format!(
                "{} heißt nicht {BINARY} – Updates nur für installierte Scouts",
                exe.display()
            ))
        }
    }
}

/// Inhalt von `fyscout.pending`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pending {
    pub build: Build,
    pub attempts: u32,
}

/// Liest `key=value`-Zeilen; fehlende Datei = `None`.
fn read_value(path: &Path, key: &str) -> io::Result<Option<u32>> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    Ok(text
        .lines()
        .filter_map(|l| l.split_once('='))
        .find(|(k, _)| k.trim() == key)
        .and_then(|(_, v)| v.trim().parse().ok()))
}

/// Schreibt über eine temporäre Datei und Umbenennen, damit nie eine halbe Datei liegt.
fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Macht Umbenennungen im Verzeichnis dauerhaft (nur Unix; unter Windows nicht nötig).
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

pub fn read_pending(paths: &Paths) -> io::Result<Option<Pending>> {
    let build = read_value(&paths.pending, "build")?;
    let attempts = read_value(&paths.pending, "attempts")?;
    Ok(build.map(|b| Pending {
        build: Build(b),
        attempts: attempts.unwrap_or(0),
    }))
}

fn write_pending(paths: &Paths, pending: Pending) -> io::Result<()> {
    write_atomic(
        &paths.pending,
        &format!(
            "# Update auf {} noch nicht bestätigt (fyscout preflight)\nbuild={}\nattempts={}\n",
            pending.build, pending.build.0, pending.attempts
        ),
    )
}

pub fn read_failed(paths: &Paths) -> io::Result<Option<Build>> {
    Ok(read_value(&paths.failed, "build")?.map(Build))
}

/// Ergebnis von `fyscout preflight`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preflight {
    /// Kein unbestätigtes Update.
    Idle,
    /// Neuer Build startet zum `attempt`-ten Mal.
    Attempt { build: Build, attempt: u32 },
    /// Neuer Build kam nicht hoch, `fyscout.prev` ist wieder `fyscout`.
    RolledBack { build: Build },
    /// Neuer Build kam nicht hoch, aber es gibt kein `fyscout.prev`.
    NoPrevious { build: Build },
}

/// Vor jedem Start (`ExecStartPre`): zählt Startversuche eines unbestätigten Updates und
/// stellt nach [`MAX_START_ATTEMPTS`] den vorherigen Build wieder her.
pub fn preflight(paths: &Paths) -> io::Result<Preflight> {
    let Some(pending) = read_pending(paths)? else {
        return Ok(Preflight::Idle);
    };
    if pending.attempts < MAX_START_ATTEMPTS {
        let attempt = pending.attempts + 1;
        write_pending(
            paths,
            Pending {
                attempts: attempt,
                ..pending
            },
        )?;
        return Ok(Preflight::Attempt {
            build: pending.build,
            attempt,
        });
    }
    // Erst den gescheiterten Build vermerken, dann zurückrollen: Bricht etwas ab, wiederholt
    // der nächste Start einfach diesen Schritt.
    write_atomic(
        &paths.failed,
        &format!(
            "# Update auf {} wurde nach {} Startversuchen zurückgerollt\nbuild={}\n",
            pending.build, pending.attempts, pending.build.0
        ),
    )?;
    let outcome = if paths.prev.is_file() {
        std::fs::rename(&paths.prev, &paths.exe)?;
        Preflight::RolledBack {
            build: pending.build,
        }
    } else {
        Preflight::NoPrevious {
            build: pending.build,
        }
    };
    remove_if_exists(&paths.pending)?;
    if let Some(dir) = paths.exe.parent() {
        sync_dir(dir);
    }
    Ok(outcome)
}

/// Beim Start: Reste eines abgebrochenen Empfangs löschen, und einen gescheiterten Build
/// vergessen, sobald ein mindestens so neuer läuft. Liefert den weiterhin gescheiterten Build.
pub fn startup_cleanup(paths: &Paths, running: Build) -> io::Result<Option<Build>> {
    remove_if_exists(&paths.new)?;
    match read_failed(paths)? {
        Some(failed) if failed > running => Ok(Some(failed)),
        Some(_) => {
            remove_if_exists(&paths.failed)?;
            Ok(None)
        }
        None => Ok(None),
    }
}

/// Nach [`HEALTHY_AFTER`] im laufenden Build: Update bestätigen. Ein `fyscout.pending` für einen
/// anderen Build ist ein Rest (z. B. Absturz zwischen Vorbereiten und Umbenennen) und geht auch.
pub fn confirm(paths: &Paths, running: Build) -> io::Result<Option<Pending>> {
    let pending = read_pending(paths)?;
    if pending.is_some() {
        remove_if_exists(&paths.pending)?;
    }
    if pending.is_some_and(|p| p.build == running) {
        log::info(format_args!("Update auf {running} bestätigt"));
    }
    Ok(pending)
}

/// Tauscht das Binary: `fyscout` → `fyscout.prev` (Hardlink, sonst Kopie), Update vormerken,
/// dann `fyscout.new` atomar in `fyscout` umbenennen. Es gibt keinen Moment ohne `fyscout`.
///
/// Das Vormerken muss vor dem Umbenennen liegen: Stürzt der Scout dazwischen ab, startet sonst
/// ein unbestätigter Build ohne Rückfallebene. Scheitert dagegen das Umbenennen (oder schon das
/// Vormerken), läuft der bisherige Build weiter – dann darf `fyscout.pending` nicht liegen
/// bleiben, denn bestätigt wird nur beim Start, und bis dahin lehnte der Scout jedes weitere
/// Update ab. `fyscout.prev` ist danach eine Kopie des laufenden Builds und bleibt: Ohne
/// `fyscout.pending` liest es niemand, und das nächste Update ersetzt es ohnehin.
pub fn install(paths: &Paths, build: Build) -> io::Result<()> {
    let mut tmp = paths.prev.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    remove_if_exists(&tmp)?;
    if std::fs::hard_link(&paths.exe, &tmp).is_err() {
        std::fs::copy(&paths.exe, &tmp)?;
    }
    std::fs::rename(&tmp, &paths.prev)?;
    let swapped = write_pending(paths, Pending { build, attempts: 0 })
        .and_then(|()| std::fs::rename(&paths.new, &paths.exe));
    if let Err(e) = swapped {
        if let Err(cleanup) = remove_if_exists(&paths.pending) {
            log::error(format_args!(
                "{} nicht entfernt: {cleanup} – weitere Updates erst nach einem Neustart",
                paths.pending.display()
            ));
        }
        return Err(e);
    }
    if let Some(dir) = paths.exe.parent() {
        sync_dir(dir);
    }
    Ok(())
}

/// Metadaten eines Updates aus den Headern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    pub build: Build,
    pub signature: Signature,
    pub size: u64,
}

/// Prüft die Header, bevor ein Byte des Bodys gelesen wird.
pub fn check_headers(
    headers: &HeaderMap,
    own_target: &str,
    own_build: Build,
) -> Result<Incoming, ApiError> {
    let get = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, format!("Header {name} fehlt")))
    };
    let build = get(HEADER_UPDATE_BUILD)?
        .parse::<u32>()
        .map(Build)
        .map_err(|_| {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                format!("{HEADER_UPDATE_BUILD}: keine Build-Nummer"),
            )
        })?;
    let target = get(HEADER_UPDATE_TARGET)?;
    let signature: Signature = get(HEADER_UPDATE_SIGNATURE)?.parse().map_err(|e| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            format!("{HEADER_UPDATE_SIGNATURE}: {e}"),
        )
    })?;
    if target != own_target {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("Binary ist für {target}, dieser Scout läuft auf {own_target}"),
        ));
    }
    if !build.is_newer_than(own_build) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!(
                "Scout läuft bereits {own_build}; nur neuere Builds werden angenommen, nicht {build}"
            ),
        ));
    }
    let size = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .ok_or_else(|| ApiError::new(StatusCode::LENGTH_REQUIRED, "Content-Length fehlt"))?;
    if size == 0 || size > MAX_UPDATE_SIZE {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("Binary mit {size} Bytes abgelehnt (höchstens {MAX_UPDATE_SIZE})"),
        ));
    }
    Ok(Incoming {
        build,
        signature,
        size,
    })
}

/// Zustand für Updates im laufenden Scout.
pub struct Updater {
    /// `None`: Entwicklungs-Build ohne Schlüssel.
    pub key: Option<PublicKey>,
    /// Gescheiterter Build für `GET /v1/info`.
    pub failed: Option<Build>,
    paths: Result<Paths, String>,
    busy: AtomicBool,
    /// Wird ausgelöst, sobald ein Update installiert ist; `run` beendet sich dann.
    pub restart: Arc<Notify>,
}

impl Updater {
    pub fn new() -> Updater {
        let paths = Paths::of_running_scout();
        let failed = match &paths {
            Ok(p) => startup_cleanup(p, BUILD).unwrap_or_else(|e| {
                log::warn(format_args!("Update-Status nicht lesbar: {e}"));
                None
            }),
            Err(_) => None,
        };
        if let Some(build) = failed {
            log::warn(format_args!(
                "Update auf {build} war zurückgerollt worden; es läuft weiter {BUILD}"
            ));
        }
        Updater {
            key: public_key(),
            failed,
            paths,
            busy: AtomicBool::new(false),
            restart: Arc::new(Notify::new()),
        }
    }

    /// Bestätigt ein frisches Update, sobald dieser Build [`HEALTHY_AFTER`] lang läuft.
    pub async fn confirm_when_healthy(&self) {
        let Ok(paths) = &self.paths else { return };
        if !paths.pending.exists() {
            return;
        }
        tokio::time::sleep(HEALTHY_AFTER).await;
        if let Err(e) = confirm(paths, BUILD) {
            log::error(format_args!("Update nicht bestätigt: {e}"));
        }
    }

    /// `POST /v1/update` nach Prüfung von Scope und `allow_updates`.
    pub async fn receive(&self, headers: &HeaderMap, body: Body) -> Result<Build, ApiError> {
        let key = self.key.ok_or_else(|| {
            ApiError::new(
                StatusCode::FORBIDDEN,
                "Dieser Scout wurde ohne Update-Schlüssel gebaut (Entwicklungs-Build) und nimmt \
                 keine Updates an – bitte neu installieren",
            )
        })?;
        let paths = self
            .paths
            .as_ref()
            .map_err(|e| ApiError::new(StatusCode::CONFLICT, e.clone()))?;
        let incoming = check_headers(headers, TARGET, BUILD)?;
        if read_pending(paths).ok().flatten().is_some() {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                format!(
                    "Das letzte Update wird noch geprüft – bitte in {} s erneut versuchen",
                    HEALTHY_AFTER.as_secs()
                ),
            ));
        }
        let _busy = BusyGuard::acquire(&self.busy, &paths.new)
            .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "Es läuft bereits ein Update"))?;

        log::info(format_args!(
            "Empfange Update auf {} ({} Bytes)",
            incoming.build, incoming.size
        ));
        let sha256 = receive_body(&paths.new, body, incoming.size).await?;
        let manifest = Manifest::new(TARGET, incoming.build, sha256)
            .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        key.verify(&manifest, &incoming.signature).map_err(|_| {
            ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "Signatur ungültig: Binary ist nicht mit dem Schlüssel dieses Scouts für \
                     {TARGET} {} signiert",
                    incoming.build
                ),
            )
        })?;
        check_version(&paths.new, incoming.build).await?;
        install(paths, incoming.build).map_err(|e| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Binary nicht installiert: {e}"),
            )
        })?;
        log::info(format_args!(
            "Update auf {} installiert, starte neu",
            incoming.build
        ));
        Ok(incoming.build)
    }

    /// Beendet den Scout kurz nach der Antwort; systemd startet ihn mit dem neuen Build.
    pub fn schedule_restart(&self) {
        let restart = self.restart.clone();
        tokio::spawn(async move {
            tokio::time::sleep(RESTART_DELAY).await;
            restart.notify_one();
        });
    }
}

/// Erlaubt nur ein Update gleichzeitig; räumt `fyscout.new` auf, falls der Empfang abbricht
/// (Fehler oder abgebrochene Verbindung). Nach erfolgreicher Installation existiert sie nicht mehr.
struct BusyGuard<'a> {
    flag: &'a AtomicBool,
    new: &'a Path,
}

impl<'a> BusyGuard<'a> {
    fn acquire(flag: &'a AtomicBool, new: &'a Path) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| BusyGuard { flag, new })
    }
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        let _ = remove_if_exists(self.new);
        self.flag.store(false, Ordering::Release);
    }
}

/// Schreibt den Body stückweise nach `path` (nie ganz im Speicher) und liefert den SHA-256.
async fn receive_body(path: &Path, body: Body, expected: u64) -> Result<[u8; 32], ApiError> {
    let io_error = |e: io::Error| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("{}: {e}", path.display()),
        )
    };
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o755);
    let mut file = options.open(path).map_err(io_error)?;

    let mut body = body;
    let mut hasher = Sha256::default();
    let mut received = 0u64;
    loop {
        let frame = tokio::time::timeout(BODY_IDLE_TIMEOUT, body.frame())
            .await
            .map_err(|_| ApiError::new(StatusCode::REQUEST_TIMEOUT, "Übertragung stockt"))?;
        let Some(frame) = frame else { break };
        let frame = frame.map_err(|e| {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                format!("Übertragung abgebrochen: {e}"),
            )
        })?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        received += data.len() as u64;
        if received > expected {
            return Err(ApiError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "mehr Daten als angekündigt",
            ));
        }
        hasher.update(&data);
        // Synchron: wenige KB je Teil auf die lokale Platte, der Scout hat nur einen Thread.
        file.write_all(&data).map_err(io_error)?;
    }
    if received != expected {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            format!("unvollständig: {received} von {expected} Bytes"),
        ));
    }
    // Schließen vor dem Ausführen, sonst meldet Linux „Text file busy“.
    file.sync_all().map_err(io_error)?;
    drop(file);
    Ok(hasher.finish())
}

/// Startet `fyscout.new version` und erwartet genau den signierten Build für dieses Target –
/// fängt z. B. Binaries ab, die auf dieser CPU gar nicht laufen.
async fn check_version(path: &Path, build: Build) -> Result<(), ApiError> {
    let fail = |message: String| {
        ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("Neuer Build startet nicht: {message}"),
        )
    };
    let mut child = Command::new(path)
        .arg("version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| fail(e.to_string()))?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| fail(e.to_string()))? {
            break status;
        }
        if started.elapsed() > VERSION_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(fail("`version` antwortet nicht".into()));
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let mut output = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut output);
    }
    let expected = format!("fyscout {build} (");
    if status.success() && output.starts_with(&expected) && output.contains(TARGET) {
        Ok(())
    } else {
        Err(fail(format!(
            "`version` meldet {:?} ({status}), erwartet {expected}…{TARGET})",
            output.lines().next().unwrap_or("")
        )))
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn dir_with(files: &[(&str, &str)]) -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        for (name, content) in files {
            std::fs::write(dir.path().join(name), content).unwrap();
        }
        let paths = Paths::in_dir(dir.path());
        (dir, paths)
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn install_keeps_previous_and_marks_pending() {
        let (_d, paths) = dir_with(&[("fyscout", "b57"), ("fyscout.new", "b58")]);
        install(&paths, Build(58)).unwrap();
        assert_eq!(read(&paths.exe), "b58");
        assert_eq!(read(&paths.prev), "b57");
        assert!(!paths.new.exists());
        assert_eq!(
            read_pending(&paths).unwrap(),
            Some(Pending {
                build: Build(58),
                attempts: 0
            })
        );
    }

    #[test]
    fn failed_install_leaves_no_pending() {
        // Ohne `fyscout.new` scheitert das Umbenennen nach dem Vormerken.
        let (_d, paths) = dir_with(&[("fyscout", "b57")]);
        assert!(install(&paths, Build(58)).is_err());
        assert_eq!(read(&paths.exe), "b57", "alter Build läuft weiter");
        assert!(!paths.pending.exists(), "sonst wären Updates blockiert");
        assert_eq!(read_pending(&paths).unwrap(), None);
        assert_eq!(preflight(&paths).unwrap(), Preflight::Idle);

        // Der nächste Versuch gelingt.
        std::fs::write(&paths.new, "b58").unwrap();
        install(&paths, Build(58)).unwrap();
        assert_eq!(read(&paths.exe), "b58");
        assert_eq!(read(&paths.prev), "b57");
        assert!(paths.pending.exists());
    }

    #[test]
    fn crash_loop_rolls_back_after_max_attempts() {
        let (_d, paths) = dir_with(&[("fyscout", "b57"), ("fyscout.new", "b58")]);
        install(&paths, Build(58)).unwrap();

        for attempt in 1..=MAX_START_ATTEMPTS {
            assert_eq!(
                preflight(&paths).unwrap(),
                Preflight::Attempt {
                    build: Build(58),
                    attempt
                }
            );
            assert_eq!(read(&paths.exe), "b58", "neuer Build darf es versuchen");
        }
        assert_eq!(
            preflight(&paths).unwrap(),
            Preflight::RolledBack { build: Build(58) }
        );
        assert_eq!(read(&paths.exe), "b57", "alter Build zurück");
        assert!(!paths.prev.exists() && !paths.pending.exists());
        assert_eq!(read_failed(&paths).unwrap(), Some(Build(58)));
        assert_eq!(preflight(&paths).unwrap(), Preflight::Idle, "danach Ruhe");

        // Der alte Build meldet den Fehlschlag weiter …
        assert_eq!(startup_cleanup(&paths, Build(57)).unwrap(), Some(Build(58)));
        // … bis ein mindestens so neuer Build läuft.
        assert_eq!(startup_cleanup(&paths, Build(58)).unwrap(), None);
        assert!(!paths.failed.exists());
    }

    #[test]
    fn healthy_build_confirms_update() {
        let (_d, paths) = dir_with(&[("fyscout", "b57"), ("fyscout.new", "b58")]);
        install(&paths, Build(58)).unwrap();
        preflight(&paths).unwrap();
        assert_eq!(
            confirm(&paths, Build(58)).unwrap().map(|p| p.attempts),
            Some(1)
        );
        assert!(!paths.pending.exists());
        assert_eq!(preflight(&paths).unwrap(), Preflight::Idle);
        assert_eq!(read(&paths.prev), "b57", "Rückfallebene bleibt");
        assert_eq!(confirm(&paths, Build(58)).unwrap(), None);
    }

    #[test]
    fn rollback_without_previous_still_clears_pending() {
        let (_d, paths) = dir_with(&[
            ("fyscout", "b58"),
            ("fyscout.pending", "build=58\nattempts=3\n"),
        ]);
        assert_eq!(
            preflight(&paths).unwrap(),
            Preflight::NoPrevious { build: Build(58) }
        );
        assert!(!paths.pending.exists());
        assert_eq!(read(&paths.exe), "b58");
    }

    #[test]
    fn startup_removes_leftovers() {
        let (_d, paths) = dir_with(&[("fyscout", "x"), ("fyscout.new", "halb")]);
        assert_eq!(startup_cleanup(&paths, Build(1)).unwrap(), None);
        assert!(!paths.new.exists());
    }

    fn headers(build: &str, target: &str, len: &str) -> HeaderMap {
        let sig = fy_sign::SecretKey::generate()
            .unwrap()
            .sign(&Manifest::new(target, Build(1), [0; 32]).unwrap())
            .to_string();
        let mut h = HeaderMap::new();
        for (name, value) in [
            (HEADER_UPDATE_BUILD, build),
            (HEADER_UPDATE_TARGET, target),
            (HEADER_UPDATE_SIGNATURE, sig.as_str()),
            ("content-length", len),
        ] {
            h.insert(name, HeaderValue::from_str(value).unwrap());
        }
        h
    }

    const T: &str = "x86_64-unknown-linux-musl";

    #[test]
    fn headers_reject_wrong_target_downgrade_and_size() {
        let status = |h: HeaderMap| {
            check_headers(&h, T, Build(57))
                .map(|i| i.build)
                .map_err(|e| e.status)
        };
        assert_eq!(status(headers("58", T, "1000")), Ok(Build(58)));
        assert_eq!(
            status(headers("58", "aarch64-unknown-linux-musl", "1000")),
            Err(StatusCode::UNPROCESSABLE_ENTITY)
        );
        assert_eq!(
            status(headers("57", T, "1000")),
            Err(StatusCode::CONFLICT),
            "gleicher Build"
        );
        assert_eq!(
            status(headers("12", T, "1000")),
            Err(StatusCode::CONFLICT),
            "Downgrade"
        );
        assert_eq!(
            status(headers("x", T, "1000")),
            Err(StatusCode::BAD_REQUEST)
        );
        assert_eq!(
            status(headers("58", T, &(MAX_UPDATE_SIZE + 1).to_string())),
            Err(StatusCode::PAYLOAD_TOO_LARGE)
        );
        let mut h = headers("58", T, "1");
        h.remove("content-length");
        assert_eq!(status(h), Err(StatusCode::LENGTH_REQUIRED));
        let mut h = headers("58", T, "1");
        h.insert(HEADER_UPDATE_SIGNATURE, HeaderValue::from_static("abc"));
        assert_eq!(status(h), Err(StatusCode::BAD_REQUEST));
    }

    #[tokio::test]
    async fn body_is_streamed_and_hashed() {
        let (_d, paths) = dir_with(&[]);
        let data = vec![42u8; 100_000];
        let sha = receive_body(&paths.new, Body::from(data.clone()), data.len() as u64)
            .await
            .unwrap();
        assert_eq!(sha, Sha256::digest(&data));
        assert_eq!(std::fs::read(&paths.new).unwrap(), data);

        let short = receive_body(&paths.new, Body::from(vec![1u8; 10]), 11).await;
        assert_eq!(short.unwrap_err().status, StatusCode::BAD_REQUEST);
        let long = receive_body(&paths.new, Body::from(vec![1u8; 12]), 11).await;
        assert_eq!(long.unwrap_err().status, StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[test]
    fn busy_guard_allows_one_update_and_cleans_up() {
        let (_d, paths) = dir_with(&[("fyscout.new", "halb")]);
        let flag = AtomicBool::new(false);
        let guard = BusyGuard::acquire(&flag, &paths.new).unwrap();
        assert!(BusyGuard::acquire(&flag, &paths.new).is_none());
        drop(guard);
        assert!(
            !paths.new.exists(),
            "abgebrochener Empfang hinterlässt nichts"
        );
        assert!(BusyGuard::acquire(&flag, &paths.new).is_some());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn version_check_runs_the_new_binary() {
        use std::os::unix::fs::PermissionsExt;
        let (_d, paths) = dir_with(&[]);
        let script = format!("#!/bin/sh\necho 'fyscout b58 (protocol 1, {TARGET})'\n");
        std::fs::write(&paths.new, script).unwrap();
        std::fs::set_permissions(&paths.new, std::fs::Permissions::from_mode(0o755)).unwrap();
        check_version(&paths.new, Build(58)).await.unwrap();
        assert!(check_version(&paths.new, Build(59)).await.is_err());
    }
}
