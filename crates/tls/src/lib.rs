//! Gemeinsame TLS-Bausteine für Scout und Basecamp.
//!
//! Beide Seiten haben ein selbstsigniertes Zertifikat und pinnen den Fingerprint der
//! Gegenseite – eine CA ist daher nicht nötig.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use fy_protocol::Fingerprint;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

pub use rustls;

const CERT_FILE: &str = "cert.pem";
const KEY_FILE: &str = "key.pem";
/// So lange wartet ein Prozess, der die Erzeugung verloren hat, auf das Zertifikat.
const CREATE_WAIT: Duration = Duration::from_secs(10);

pub struct Identity {
    pub cert: CertificateDer<'static>,
    pub key: PrivateKeyDer<'static>,
    pub fingerprint: Fingerprint,
}

/// Krypto-Provider für alle TLS-Verbindungen.
///
/// `ring` ist ab rustls 0.23.48 als „ohne Post-Quanten-Schlüsselaustausch“ markiert. Bewusst
/// beibehalten: Es baut ohne cmake/nasm überall (auch beim musl-Cross-Compile).
/// Wechsel auf aws-lc-rs: siehe docs/TECHSTACK.md.
pub fn crypto_provider() -> Arc<CryptoProvider> {
    #[allow(deprecated)]
    Arc::new(rustls::crypto::ring::default_provider())
}

/// SHA-256 über die DER-Kodierung eines Zertifikats.
pub fn fingerprint_of(cert: &[u8]) -> Fingerprint {
    let digest = ring::digest::digest(&ring::digest::SHA256, cert);
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(digest.as_ref());
    Fingerprint::from_sha256(bytes)
}

/// Lädt Zertifikat und Schlüssel aus `dir` oder erzeugt sie beim ersten Aufruf.
/// `name` landet als Subject Alternative Name im Zertifikat (z. B. `fyscout`).
pub fn load_or_create(dir: &Path, name: &str) -> io::Result<Identity> {
    load_or_create_files(dir, CERT_FILE, KEY_FILE, &[name.to_owned()])
}

/// Wie [`load_or_create`], aber mit eigenen Dateinamen und beliebig vielen Namen im
/// Zertifikat (DNS-Namen oder IP-Adressen). Die Namen zählen nur beim Erzeugen.
pub fn load_or_create_files(
    dir: &Path,
    cert_file: &str,
    key_file: &str,
    names: &[String],
) -> io::Result<Identity> {
    let cert_path = dir.join(cert_file);
    let key_path = dir.join(key_file);

    if !cert_path.exists() || !key_path.exists() {
        create(dir, names, &cert_path, &key_path)?;
    }

    let cert = CertificateDer::from_pem_file(&cert_path).map_err(|e| pem_error(&cert_path, e))?;
    let key = PrivateKeyDer::from_pem_file(&key_path).map_err(|e| pem_error(&key_path, e))?;
    Ok(Identity {
        fingerprint: fingerprint_of(&cert),
        cert,
        key,
    })
}

fn pem_error(path: &Path, e: rustls::pki_types::pem::Error) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{}: {e}", path.display()),
    )
}

/// Erzeugt Schlüssel und Zertifikat genau einmal, auch wenn mehrere Prozesse gleichzeitig
/// starten (z. B. der Dienst und `fyscout fingerprint` direkt nach der Installation). Sonst
/// könnten Schlüssel und Zertifikat aus verschiedenen Prozessen stammen und TLS wäre dauerhaft
/// kaputt. Wer `key.pem` als Erster anlegt, schreibt das Paar – ein Hardlink schlägt fehl, wenn
/// es die Datei schon gibt; die anderen warten auf das Zertifikat des Gewinners.
fn create(dir: &Path, names: &[String], cert_path: &Path, key_path: &Path) -> io::Result<()> {
    if key_path.exists() {
        // Ein anderer Prozess schreibt gerade das Zertifikat – oder ist dabei abgebrochen.
        if wait_for(cert_path) {
            return Ok(());
        }
        match fs::remove_file(key_path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    let generated = rcgen::generate_simple_self_signed(names).map_err(io::Error::other)?;
    let key_file = key_path
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or(KEY_FILE);
    let tmp_key = temp_path(dir, key_file);
    write_synced(
        &tmp_key,
        generated.signing_key.serialize_pem().as_bytes(),
        true,
    )?;
    let claimed = fs::hard_link(&tmp_key, key_path);
    let _ = fs::remove_file(&tmp_key);
    match claimed {
        Ok(()) => write_atomic(cert_path, generated.cert.pem().as_bytes(), false),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            if wait_for(cert_path) {
                Ok(())
            } else {
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("{} erscheint nicht", cert_path.display()),
                ))
            }
        }
        Err(e) => Err(e),
    }
}

fn wait_for(path: &Path) -> bool {
    let end = Instant::now() + CREATE_WAIT;
    while Instant::now() < end {
        if path.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    path.exists()
}

/// Eindeutig je Prozess und Aufruf, damit sich gleichzeitige Schreiber nicht in die Quere kommen.
fn temp_path(dir: &Path, file: &str) -> std::path::PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".{file}.{}.{n}.tmp", std::process::id()))
}

/// Schreibt erst in eine temporäre Datei und benennt dann um – nie halb geschriebene Dateien.
fn write_atomic(path: &Path, contents: &[u8], private: bool) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let file = path.file_name().and_then(|f| f.to_str()).unwrap_or("file");
    let tmp = temp_path(dir, file);
    write_synced(&tmp, contents, private)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

fn write_synced(path: &Path, contents: &[u8], private: bool) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if private { 0o600 } else { 0o644 });
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut file = options.open(path)?;
    file.write_all(contents)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn created_once_then_reused() {
        let dir = tempfile::tempdir().unwrap();
        let first = load_or_create(dir.path(), "test").unwrap();
        let second = load_or_create(dir.path(), "test").unwrap();
        assert_eq!(first.fingerprint, second.fingerprint);
        assert_eq!(first.fingerprint, fingerprint_of(&second.cert));
        assert_no_temp_files(dir.path());
    }

    fn assert_no_temp_files(dir: &Path) {
        let leftovers: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    /// Mehrere gleichzeitige Aufrufe müssen dasselbe, zusammenpassende Paar liefern.
    #[test]
    fn concurrent_creation_yields_one_matching_pair() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_owned();
        let barrier = Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let (path, barrier) = (path.clone(), barrier.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    load_or_create(&path, "test").unwrap().fingerprint
                })
            })
            .collect();
        let fingerprints: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert!(fingerprints.iter().all(|f| *f == fingerprints[0]));

        let identity = load_or_create(dir.path(), "test").unwrap();
        assert_eq!(identity.fingerprint, fingerprints[0]);
        let certified = rustls::sign::CertifiedKey::from_der(
            vec![identity.cert],
            identity.key,
            &crypto_provider(),
        )
        .unwrap();
        certified
            .keys_match()
            .expect("Schlüssel passt zum Zertifikat");
        assert_no_temp_files(dir.path());
    }

    #[test]
    fn missing_key_creates_new_pair() {
        let dir = tempfile::tempdir().unwrap();
        let first = load_or_create(dir.path(), "test").unwrap();
        fs::remove_file(dir.path().join(KEY_FILE)).unwrap();
        let second = load_or_create(dir.path(), "test").unwrap();
        assert_ne!(first.fingerprint, second.fingerprint, "neues Paar");
        let certified =
            rustls::sign::CertifiedKey::from_der(vec![second.cert], second.key, &crypto_provider())
                .unwrap();
        certified.keys_match().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn key_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        load_or_create(dir.path(), "test").unwrap();
        let mode = fs::metadata(dir.path().join(KEY_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
