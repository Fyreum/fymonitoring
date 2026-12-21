//! Remote-Updates der Scouts. Das Basecamp verteilt die Scout-Binaries aus `scout_dir`
//! (`<target>/fyscout` mit Signatur `<target>/fyscout.sig`, erzeugt von `fysign`). Prüfen muss
//! der Scout selbst – gegen seinen einkompilierten Public Key; das Basecamp prüft nur vorab,
//! damit Fehler früh und verständlich auffallen.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use fy_protocol::{Build, Scope};
use fy_sign::{Sha256, SigFile};
use fy_tls::Identity;
use serde::Serialize;
use tokio::sync::Semaphore;

use crate::client::ScoutConnection;
use crate::install::SCOUT_TARGETS;
use crate::store::{Db, ScoutView, UpdateView};
use crate::{log, now_ms};

/// Höchstens so viele Scouts gleichzeitig aktualisieren (Bandbreite des Basecamps).
const MAX_PARALLEL_UPDATES: usize = 4;
/// Fehlgeschlagene automatische Updates (außer Rollbacks) frühestens nach dieser Zeit erneut.
const AUTO_RETRY_AFTER_MS: i64 = 60 * 60_000;

/// Ein signierter Scout-Build im Scout-Verzeichnis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub target: &'static str,
    pub sig: SigFile,
    pub binary: PathBuf,
}

impl Release {
    pub fn build(&self) -> Build {
        self.sig.manifest.build
    }
}

/// Für `GET /api/v1/basecamp`.
#[derive(Debug, Clone, Serialize)]
pub struct ReleaseInfo {
    pub target: &'static str,
    pub build: Build,
}

/// Warum ein verfügbares Update nicht eingespielt werden kann.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocker {
    /// Basecamp wurde beim Einrichten nur Lesen erlaubt (`--readonly`).
    ReadOnly,
    /// `allow_updates = false` in der Konfiguration des Scouts.
    Disabled,
    /// Scout wurde ohne Update-Schlüssel gebaut.
    NoKey,
    /// Scout prüft gegen einen anderen Schlüssel als den, mit dem die Binaries signiert sind.
    KeyMismatch,
}

impl Blocker {
    pub fn code(self) -> &'static str {
        match self {
            Blocker::ReadOnly => "read_only",
            Blocker::Disabled => "disabled",
            Blocker::NoKey => "no_key",
            Blocker::KeyMismatch => "key_mismatch",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Blocker::ReadOnly => {
                "Dieses Basecamp darf den Scout nur lesen (beim Einrichten mit --readonly verbunden)"
            }
            Blocker::Disabled => {
                "Remote-Updates sind am Scout abgeschaltet (allow_updates = false)"
            }
            Blocker::NoKey => {
                "Der Scout wurde ohne Update-Schlüssel gebaut und nimmt keine Updates an – \
                 bitte mit dem Installer neu installieren"
            }
            Blocker::KeyMismatch => {
                "Der Scout prüft Updates gegen einen anderen Schlüssel, als die Scout-Binaries \
                 dieses Basecamps signiert sind – bitte mit dem Installer neu installieren"
            }
        }
    }
}

/// Ob und auf welchen Build ein Scout aktualisiert werden kann.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Check<'a> {
    pub release: Option<&'a Release>,
    pub blocker: Option<Blocker>,
}

/// Neuerer Build für das Target des Scouts und was dagegen spricht. Ohne Kontakt (Build oder
/// Target unbekannt) gibt es kein Update.
pub fn check<'a>(view: &ScoutView, releases: &'a [Release]) -> Check<'a> {
    let release = match (view.build, view.target.as_deref()) {
        (Some(build), Some(target)) => releases
            .iter()
            .find(|r| r.target == target && r.build().is_newer_than(Build(build))),
        _ => None,
    };
    let blocker = release.and_then(|release| {
        if view.scope != Some(Scope::Update) {
            Some(Blocker::ReadOnly)
        } else if view.updates_enabled == Some(false) {
            Some(Blocker::Disabled)
        } else {
            match view.update_key.as_deref() {
                None => Some(Blocker::NoKey),
                Some(key) if key != release.sig.key.to_string() => Some(Blocker::KeyMismatch),
                Some(_) => None,
            }
        }
    });
    Check { release, blocker }
}

/// Darf der Poller dieses Update von sich aus einspielen? Nicht, solange eines läuft, nicht
/// erneut nach einem Rollback dieses Builds und erst nach einer Pause nach anderen Fehlern.
pub fn auto_allowed(update: &UpdateView, build: Build, now_ms: i64) -> bool {
    if update.failed_build == Some(build.0) {
        return false;
    }
    match update.state.as_deref() {
        Some("running" | "sent") => false,
        Some("failed") if update.target_build == Some(build.0) => {
            now_ms - update.changed_ms.unwrap_or(0) > AUTO_RETRY_AFTER_MS
        }
        _ => true,
    }
}

/// Fehler beim Anstoßen eines Updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    NotFound,
    /// Nicht möglich oder schon unterwegs (HTTP 409).
    Conflict(String),
    /// Übertragung oder Prüfung beim Scout gescheitert (HTTP 502).
    Failed(String),
}

/// Stempel der Dateien im Scout-Verzeichnis; ändert er sich, werden die Signaturen neu gelesen.
type Stamp = Vec<Option<(SystemTime, u64)>>;

pub struct Updater {
    db: Db,
    identity: Arc<Identity>,
    scout_dir: PathBuf,
    pub auto: bool,
    slots: Semaphore,
    cache: Mutex<Option<(Stamp, Arc<Vec<Release>>)>>,
}

fn sig_path(scout_dir: &Path, target: &str) -> PathBuf {
    scout_dir
        .join(target)
        .join(format!("fyscout.{}", fy_sign::SIG_EXTENSION))
}

fn stamp(scout_dir: &Path) -> Stamp {
    SCOUT_TARGETS
        .iter()
        .flat_map(|t| [sig_path(scout_dir, t), scout_dir.join(t).join("fyscout")])
        .map(|p| {
            let meta = std::fs::metadata(p).ok()?;
            Some((meta.modified().ok()?, meta.len()))
        })
        .collect()
}

/// Liest alle Signaturen; ungültige landen mit Begründung im Log und fehlen im Ergebnis.
fn load_releases(scout_dir: &Path) -> Vec<Release> {
    let mut out = Vec::new();
    for &target in SCOUT_TARGETS {
        let path = sig_path(scout_dir, target);
        let binary = scout_dir.join(target).join("fyscout");
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if binary.is_file() {
                    log::info(format_args!(
                        "{}: keine Signatur – Scouts für {target} lassen sich installieren, \
                         aber nicht remote aktualisieren",
                        path.display()
                    ));
                }
                continue;
            }
            Err(e) => {
                log::warn(format_args!("{}: {e}", path.display()));
                continue;
            }
        };
        let sig = match SigFile::parse(&text).and_then(|s| s.verify_self().map(|()| s)) {
            Ok(sig) => sig,
            Err(e) => {
                log::warn(format_args!("{}: {e}", path.display()));
                continue;
            }
        };
        if sig.manifest.target != target {
            log::warn(format_args!(
                "{}: signiert für {}, liegt aber unter {target}",
                path.display(),
                sig.manifest.target
            ));
            continue;
        }
        if !binary.is_file() {
            log::warn(format_args!("{}: Binary fehlt", binary.display()));
            continue;
        }
        out.push(Release {
            target,
            sig,
            binary,
        });
    }
    out
}

impl Updater {
    pub fn new(db: Db, identity: Arc<Identity>, scout_dir: PathBuf, auto: bool) -> Arc<Updater> {
        Arc::new(Updater {
            db,
            identity,
            scout_dir,
            auto,
            slots: Semaphore::new(MAX_PARALLEL_UPDATES),
            cache: Mutex::new(None),
        })
    }

    /// Signierte Scout-Builds im Scout-Verzeichnis; neu gelesen, sobald sich Dateien ändern.
    pub async fn releases(&self) -> Arc<Vec<Release>> {
        let dir = self.scout_dir.clone();
        let current = tokio::task::spawn_blocking(move || stamp(&dir))
            .await
            .unwrap_or_default();
        if let Some((cached, releases)) = &*self.cache.lock().unwrap_or_else(|e| e.into_inner()) {
            if *cached == current {
                return releases.clone();
            }
        }
        let dir = self.scout_dir.clone();
        let releases = Arc::new(
            tokio::task::spawn_blocking(move || load_releases(&dir))
                .await
                .unwrap_or_default(),
        );
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let previous = cache.as_ref().map(|(_, r)| r.clone()).unwrap_or_default();
        for r in releases.iter().filter(|r| !previous.contains(r)) {
            log::info(format_args!(
                "Scout-Build {} für {} verfügbar (signiert mit {})",
                r.build(),
                r.target,
                r.sig.key
            ));
        }
        *cache = Some((current, releases.clone()));
        releases
    }

    /// Ergänzt `available_build` und `blocker` für die API.
    pub async fn annotate(&self, views: &mut [ScoutView]) {
        let releases = self.releases().await;
        for view in views {
            let c = check(view, &releases);
            view.update.available_build = c.release.map(|r| r.build().0);
            view.update.blocker = c.blocker.map(Blocker::code);
        }
    }

    /// Spielt den neuesten Build ein und wartet auf die Antwort des Scouts. Der Scout startet
    /// danach neu; ob der neue Build läuft, zeigt erst der nächste Abruf.
    pub async fn update(&self, id: i64) -> Result<Build, UpdateError> {
        let view = self
            .db
            .read(move |s| s.scout(id))
            .await
            .map_err(|e| UpdateError::Failed(e.to_string()))?
            .ok_or(UpdateError::NotFound)?;
        let releases = self.releases().await;
        let c = check(&view, &releases);
        let release = c.release.ok_or_else(|| {
            UpdateError::Conflict(match view.target.as_deref() {
                Some(target) => format!("Kein neuerer Scout-Build für {target} im Basecamp"),
                None => "Scout wurde noch nie erreicht – Build und Architektur unbekannt".into(),
            })
        })?;
        if let Some(blocker) = c.blocker {
            return Err(UpdateError::Conflict(blocker.message().into()));
        }
        let build = release.build();

        let _slot = self.slots.acquire().await;
        let started = self
            .db
            .write(move |s| s.begin_update(id, build.0, now_ms()))
            .await
            .map_err(|e| UpdateError::Failed(e.to_string()))?;
        if !started {
            return Err(UpdateError::Conflict(
                "Für diesen Scout läuft bereits ein Update".into(),
            ));
        }
        log::info(format_args!(
            "Scout {id}: Update {} → {build} ({})",
            view.build.map_or("?".into(), |b| format!("b{b}")),
            release.target
        ));
        let result = self.send(&view, release).await;
        let stored = result.clone();
        self.db
            .write(move |s| {
                s.finish_update(
                    id,
                    stored.as_ref().map_err(String::as_str).copied(),
                    now_ms(),
                )
            })
            .await
            .map_err(|e| UpdateError::Failed(e.to_string()))?;
        match result {
            Ok(()) => {
                log::info(format_args!(
                    "Scout {id}: {build} installiert, Scout startet neu"
                ));
                Ok(build)
            }
            Err(message) => {
                log::warn(format_args!(
                    "Scout {id}: Update auf {build} fehlgeschlagen: {message}"
                ));
                Err(UpdateError::Failed(message))
            }
        }
    }

    async fn send(&self, view: &ScoutView, release: &Release) -> Result<(), String> {
        let bytes = tokio::fs::read(&release.binary)
            .await
            .map_err(|e| format!("{}: {e}", release.binary.display()))?;
        let sha256 = Sha256::digest(&bytes);
        release
            .sig
            .verify_binary(bytes.len() as u64, &sha256)
            .map_err(|e| format!("{}: {e}", release.binary.display()))?;
        // Nur mit gepinntem Zertifikat: das Binary geht an genau den bekannten Scout.
        let fingerprint = view
            .fingerprint
            .ok_or("Zertifikat des Scouts ist noch nicht bekannt")?;
        let mut conn =
            ScoutConnection::connect(&view.address, Some(fingerprint), &self.identity).await?;
        let accepted = conn.post_update(&release.sig, bytes.into()).await?;
        if accepted.build != release.build() {
            return Err(format!(
                "Scout bestätigt {} statt {}",
                accepted.build,
                release.build()
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use fy_sign::SecretKey;

    use super::*;

    const T: &str = "x86_64-unknown-linux-musl";

    fn write_release(dir: &Path, key: &SecretKey, target: &str, build: u32, data: &[u8]) {
        let d = dir.join(target);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("fyscout"), data).unwrap();
        let sig = SigFile::sign(
            key,
            target,
            Build(build),
            data.len() as u64,
            Sha256::digest(data),
        )
        .unwrap();
        std::fs::write(d.join("fyscout.sig"), sig.to_toml()).unwrap();
    }

    fn view(build: u32, key: Option<&SecretKey>) -> ScoutView {
        ScoutView {
            id: 1,
            address: "a:1".into(),
            fingerprint: None,
            name: "a".into(),
            display_name: None,
            hostname: None,
            tags: vec![],
            added_ms: 0,
            scout_uid: None,
            build: Some(build),
            protocol: Some(1),
            target: Some(T.into()),
            scope: Some(Scope::Update),
            updates_enabled: Some(true),
            sample_interval_secs: None,
            last_contact_ms: None,
            last_sample_ms: None,
            last_error: None,
            update_key: key.map(|k| k.public_key().to_string()),
            update: UpdateView::default(),
            latest: None,
            disks: vec![],
        }
    }

    #[test]
    fn loads_only_valid_signed_releases() {
        let dir = tempfile::tempdir().unwrap();
        let key = SecretKey::generate().unwrap();
        write_release(dir.path(), &key, T, 58, b"x86");
        // aarch64: Binary passt zur Signatur, liegt aber im falschen Verzeichnis
        write_release(
            dir.path(),
            &key,
            "armv7-unknown-linux-musleabihf",
            58,
            b"arm",
        );
        std::fs::rename(
            dir.path().join("armv7-unknown-linux-musleabihf"),
            dir.path().join("aarch64-unknown-linux-musl"),
        )
        .unwrap();
        let releases = load_releases(dir.path());
        assert_eq!(releases.len(), 1);
        assert_eq!((releases[0].target, releases[0].build()), (T, Build(58)));

        // Manipulierte Signaturdatei (Build erhöht) wird ignoriert.
        let sig = dir.path().join(T).join("fyscout.sig");
        let text = std::fs::read_to_string(&sig)
            .unwrap()
            .replace("build = 58", "build = 59");
        std::fs::write(&sig, text).unwrap();
        assert!(load_releases(dir.path()).is_empty());
    }

    #[test]
    fn check_finds_newer_build_and_blockers() {
        let dir = tempfile::tempdir().unwrap();
        let key = SecretKey::generate().unwrap();
        write_release(dir.path(), &key, T, 58, b"x86");
        let releases = load_releases(dir.path());

        let ok = check(&view(57, Some(&key)), &releases);
        assert_eq!(
            (ok.release.map(Release::build), ok.blocker),
            (Some(Build(58)), None)
        );
        assert!(
            check(&view(58, Some(&key)), &releases).release.is_none(),
            "aktuell"
        );
        assert!(
            check(&view(60, Some(&key)), &releases).release.is_none(),
            "neuer"
        );

        let mut v = view(57, Some(&key));
        v.target = Some("aarch64-unknown-linux-musl".into());
        assert!(check(&v, &releases).release.is_none(), "anderes Target");

        let blocker = |v: &ScoutView| check(v, &releases).blocker;
        let mut v = view(57, Some(&key));
        v.scope = Some(Scope::ReadOnly);
        assert_eq!(blocker(&v), Some(Blocker::ReadOnly));
        let mut v = view(57, Some(&key));
        v.updates_enabled = Some(false);
        assert_eq!(blocker(&v), Some(Blocker::Disabled));
        assert_eq!(blocker(&view(57, None)), Some(Blocker::NoKey));
        let other = SecretKey::generate().unwrap();
        assert_eq!(blocker(&view(57, Some(&other))), Some(Blocker::KeyMismatch));

        let mut unknown = view(57, Some(&key));
        unknown.build = None;
        assert!(check(&unknown, &releases).release.is_none());
    }

    #[test]
    fn auto_update_skips_rollbacks_and_running() {
        let b = Build(58);
        assert!(auto_allowed(&UpdateView::default(), b, 0));
        let rolled_back = UpdateView {
            failed_build: Some(58),
            ..Default::default()
        };
        assert!(!auto_allowed(&rolled_back, b, i64::MAX));
        assert!(
            auto_allowed(&rolled_back, Build(59), 0),
            "neuerer Build darf"
        );
        for state in ["running", "sent"] {
            let v = UpdateView {
                state: Some(state.into()),
                ..Default::default()
            };
            assert!(!auto_allowed(&v, b, 0));
        }
        let failed = UpdateView {
            state: Some("failed".into()),
            target_build: Some(58),
            changed_ms: Some(1_000),
            ..Default::default()
        };
        assert!(!auto_allowed(&failed, b, 2_000));
        assert!(auto_allowed(&failed, b, 1_000 + AUTO_RETRY_AFTER_MS + 1));
    }
}
