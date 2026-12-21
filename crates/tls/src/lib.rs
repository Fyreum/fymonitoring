//! Gemeinsame TLS-Bausteine für Scout und Basecamp.
//!
//! Beide Seiten haben ein selbstsigniertes Zertifikat und pinnen den Fingerprint der
//! Gegenseite – eine CA ist daher nicht nötig.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fy_protocol::Fingerprint;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

pub use rustls;

const CERT_FILE: &str = "cert.pem";
const KEY_FILE: &str = "key.pem";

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
    let cert_path = dir.join(CERT_FILE);
    let key_path = dir.join(KEY_FILE);

    if !cert_path.exists() || !key_path.exists() {
        let generated =
            rcgen::generate_simple_self_signed(vec![name.to_owned()]).map_err(io::Error::other)?;
        write_atomic(
            &key_path,
            generated.signing_key.serialize_pem().as_bytes(),
            true,
        )?;
        write_atomic(&cert_path, generated.cert.pem().as_bytes(), false)?;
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

/// Schreibt erst in eine temporäre Datei und benennt dann um – nie halb geschriebene Schlüssel.
fn write_atomic(path: &Path, contents: &[u8], private: bool) -> io::Result<()> {
    let tmp: PathBuf = path.with_extension("tmp");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if private { 0o600 } else { 0o644 });
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut file = options.open(&tmp)?;
    file.write_all(contents)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path)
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
        assert!(!dir.path().join("key.tmp").exists());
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
