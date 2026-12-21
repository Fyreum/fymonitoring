//! Ed25519-Signaturen für Scout-Updates.
//!
//! Signiert wird nicht das Binary allein, sondern eine kurze Nachricht, die es an Target und
//! Build-Nummer bindet ([`Manifest::message`]):
//!
//! ```text
//! fymonitoring/scout-update/v1
//! target=x86_64-unknown-linux-musl
//! build=57
//! sha256=<64 Hex-Zeichen über das Binary>
//! ```
//!
//! Eine Signatur lässt sich so weder für ein anderes Target noch für eine andere (z. B. ältere)
//! Build-Nummer wiederverwenden. Der Scout prüft zusätzlich, dass der Build neuer ist als er selbst.
//!
//! Formate (alles Text, Schlüssel und Signaturen in Base64):
//! - **Public Key:** 32 Bytes, wird über `FY_UPDATE_PUBKEY` in den Scout einkompiliert.
//! - **Schlüsseldatei** ([`SecretKey`]): Public Key und PKCS#8-Dokument, geheim zu halten.
//! - **Signaturdatei** `fyscout.sig` ([`SigFile`]): TOML mit Target, Build, Größe, SHA-256,
//!   Public Key und Signatur; liegt neben jedem Scout-Binary.

use std::fmt;
use std::io::Read;
use std::path::Path;
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use fy_protocol::Build;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Erste Zeile der signierten Nachricht; ändert sich nur bei einem neuen Format.
const MESSAGE_HEADER: &str = "fymonitoring/scout-update/v1";
/// Endung der Signaturdatei neben dem Binary (`fyscout` → `fyscout.sig`).
pub const SIG_EXTENSION: &str = "sig";

/// Fehler mit einer Meldung für Menschen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

impl Error {
    fn new(message: impl Into<String>) -> Self {
        Error(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

fn decode_fixed<const N: usize>(what: &str, s: &str) -> Result<[u8; N]> {
    let bytes = BASE64
        .decode(s.trim())
        .map_err(|_| Error::new(format!("{what}: kein gültiges Base64")))?;
    bytes
        .try_into()
        .map_err(|_| Error::new(format!("{what}: erwartet {N} Bytes")))
}

/// Öffentlicher Ed25519-Schlüssel (32 Bytes, Base64).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PublicKey([u8; 32]);

impl PublicKey {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Prüft die Signatur eines Binaries mit Target, Build und SHA-256 aus `manifest`.
    pub fn verify(&self, manifest: &Manifest, signature: &Signature) -> Result<()> {
        UnparsedPublicKey::new(&ED25519, &self.0)
            .verify(&manifest.message(), &signature.0)
            .map_err(|_| {
                Error::new(format!(
                    "Signatur ungültig für {} {} (sha256 {})",
                    manifest.target,
                    manifest.build,
                    hex(&manifest.sha256)
                ))
            })
    }
}

impl FromStr for PublicKey {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        decode_fixed("Public Key", s).map(PublicKey)
    }
}

impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&BASE64.encode(self.0))
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({self})")
    }
}

impl Serialize for PublicKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for PublicKey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// Ed25519-Signatur (64 Bytes, Base64).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Signature([u8; 64]);

impl FromStr for Signature {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        decode_fixed("Signatur", s).map(Signature)
    }
}

impl fmt::Display for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&BASE64.encode(self.0))
    }
}

impl fmt::Debug for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Signature({self})")
    }
}

/// Was signiert wird: ein Binary für ein Target und eine Build-Nummer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub target: String,
    pub build: Build,
    pub sha256: [u8; 32],
}

impl Manifest {
    pub fn new(target: &str, build: Build, sha256: [u8; 32]) -> Result<Manifest> {
        validate_target(target)?;
        Ok(Manifest {
            target: target.to_owned(),
            build,
            sha256,
        })
    }

    /// Die signierte Nachricht (siehe Modul-Doku).
    pub fn message(&self) -> Vec<u8> {
        format!(
            "{MESSAGE_HEADER}\ntarget={}\nbuild={}\nsha256={}\n",
            self.target,
            self.build.0,
            hex(&self.sha256)
        )
        .into_bytes()
    }
}

/// Target-Triples bestehen nur aus `[a-z0-9_.-]`; alles andere könnte die Nachricht verfälschen.
pub fn validate_target(target: &str) -> Result<()> {
    let valid = !target.is_empty()
        && target.len() <= 64
        && target
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b));
    if valid {
        Ok(())
    } else {
        Err(Error::new(format!("ungültiges Target: {target:?}")))
    }
}

/// SHA-256 in Stücken, z. B. während ein Binary empfangen wird.
pub struct Sha256(ring::digest::Context);

impl Default for Sha256 {
    fn default() -> Self {
        Sha256(ring::digest::Context::new(&ring::digest::SHA256))
    }
}

impl Sha256 {
    pub fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    pub fn finish(self) -> [u8; 32] {
        let mut out = [0u8; 32];
        out.copy_from_slice(self.0.finish().as_ref());
        out
    }

    pub fn digest(data: &[u8]) -> [u8; 32] {
        let mut h = Sha256::default();
        h.update(data);
        h.finish()
    }

    /// Größe und SHA-256 einer Datei, gelesen in kleinen Stücken.
    pub fn file(path: &Path) -> std::io::Result<(u64, [u8; 32])> {
        let mut file = std::fs::File::open(path)?;
        let mut hasher = Sha256::default();
        let mut buf = [0u8; 16 * 1024];
        let mut size = 0u64;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            size += n as u64;
            hasher.update(&buf[..n]);
        }
        Ok((size, hasher.finish()))
    }
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn parse_hex32(s: &str) -> Result<[u8; 32]> {
    let s = s.trim();
    let invalid = || Error::new("sha256: erwartet 64 Hex-Zeichen");
    if s.len() != 64 || !s.is_ascii() {
        return Err(invalid());
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).map_err(|_| invalid())?;
    }
    Ok(out)
}

/// Geheimer Signaturschlüssel. Dateiformat (Text):
///
/// ```text
/// # FyMonitoring Signaturschlüssel (Ed25519) – geheim halten, nie einchecken.
/// public-key: <Base64, 32 Bytes>
/// secret-key: <Base64, PKCS#8 v2>
/// ```
///
/// Die Zeile `public-key` lässt sich ohne Werkzeug auslesen (z. B. von
/// `scripts/build-release.sh`); beim Laden wird sie gegen den geheimen Schlüssel geprüft.
pub struct SecretKey {
    pair: Ed25519KeyPair,
    pkcs8: Vec<u8>,
}

impl SecretKey {
    pub fn generate() -> Result<SecretKey> {
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng)
            .map_err(|_| Error::new("Schlüssel konnte nicht erzeugt werden"))?;
        Self::from_pkcs8(pkcs8.as_ref())
    }

    fn from_pkcs8(pkcs8: &[u8]) -> Result<SecretKey> {
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8)
            .map_err(|_| Error::new("secret-key: kein gültiger Ed25519-Schlüssel (PKCS#8 v2)"))?;
        Ok(SecretKey {
            pair,
            pkcs8: pkcs8.to_vec(),
        })
    }

    pub fn parse(text: &str) -> Result<SecretKey> {
        let mut public = None;
        let mut secret = None;
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            match line.split_once(':') {
                Some(("public-key", v)) => public = Some(v.trim().parse::<PublicKey>()?),
                Some(("secret-key", v)) => {
                    secret = Some(
                        BASE64
                            .decode(v.trim())
                            .map_err(|_| Error::new("secret-key: kein gültiges Base64"))?,
                    )
                }
                _ => return Err(Error::new(format!("unbekannte Zeile: {line:?}"))),
            }
        }
        let key = Self::from_pkcs8(&secret.ok_or_else(|| Error::new("secret-key fehlt"))?)?;
        match public {
            Some(p) if p != key.public_key() => Err(Error::new(
                "public-key passt nicht zum geheimen Schlüssel – Datei beschädigt?",
            )),
            _ => Ok(key),
        }
    }

    pub fn to_file_text(&self) -> String {
        format!(
            "# FyMonitoring Signaturschlüssel (Ed25519) – geheim halten, nie einchecken.\n\
             public-key: {}\nsecret-key: {}\n",
            self.public_key(),
            BASE64.encode(&self.pkcs8)
        )
    }

    pub fn public_key(&self) -> PublicKey {
        let mut out = [0u8; 32];
        out.copy_from_slice(self.pair.public_key().as_ref());
        PublicKey(out)
    }

    pub fn sign(&self, manifest: &Manifest) -> Signature {
        let mut out = [0u8; 64];
        out.copy_from_slice(self.pair.sign(&manifest.message()).as_ref());
        Signature(out)
    }
}

/// Inhalt von `fyscout.sig` neben einem Scout-Binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SigFile {
    pub manifest: Manifest,
    pub size: u64,
    pub key: PublicKey,
    pub signature: Signature,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SigFileToml {
    format: u32,
    target: String,
    build: u32,
    size: u64,
    sha256: String,
    key: PublicKey,
    signature: String,
}

impl SigFile {
    /// Signiert ein Binary, dessen Größe und SHA-256 bekannt sind.
    pub fn sign(
        key: &SecretKey,
        target: &str,
        build: Build,
        size: u64,
        sha256: [u8; 32],
    ) -> Result<SigFile> {
        let manifest = Manifest::new(target, build, sha256)?;
        Ok(SigFile {
            signature: key.sign(&manifest),
            key: key.public_key(),
            manifest,
            size,
        })
    }

    pub fn parse(text: &str) -> Result<SigFile> {
        let raw: SigFileToml = toml::from_str(text).map_err(|e| Error::new(e.to_string()))?;
        if raw.format != 1 {
            return Err(Error::new(format!(
                "Signaturformat {} wird nicht unterstützt",
                raw.format
            )));
        }
        Ok(SigFile {
            manifest: Manifest::new(&raw.target, Build(raw.build), parse_hex32(&raw.sha256)?)?,
            size: raw.size,
            key: raw.key,
            signature: raw.signature.parse()?,
        })
    }

    pub fn to_toml(&self) -> String {
        format!(
            "# Signatur eines FyMonitoring-Scout-Binaries (fysign)\n\
             format = 1\n\
             target = \"{}\"\n\
             build = {}\n\
             size = {}\n\
             sha256 = \"{}\"\n\
             key = \"{}\"\n\
             signature = \"{}\"\n",
            self.manifest.target,
            self.manifest.build.0,
            self.size,
            hex(&self.manifest.sha256),
            self.key,
            self.signature
        )
    }

    /// Prüft die Signatur gegen den in der Datei genannten Schlüssel. Ob dieser Schlüssel
    /// vertrauenswürdig ist, entscheidet der Aufrufer (der Scout kennt seinen eigenen).
    pub fn verify_self(&self) -> Result<()> {
        self.key.verify(&self.manifest, &self.signature)
    }

    /// Prüft zusätzlich, dass Größe und SHA-256 zum Binary passen.
    pub fn verify_binary(&self, size: u64, sha256: &[u8; 32]) -> Result<()> {
        if size != self.size || *sha256 != self.manifest.sha256 {
            return Err(Error::new(format!(
                "Binary passt nicht zur Signatur: {size} Bytes, sha256 {} (signiert: {} Bytes, sha256 {})",
                hex(sha256),
                self.size,
                hex(&self.manifest.sha256)
            )));
        }
        self.verify_self()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: &str = "x86_64-unknown-linux-musl";

    #[test]
    fn sign_and_verify() {
        let key = SecretKey::generate().unwrap();
        let sha = Sha256::digest(b"binary");
        let manifest = Manifest::new(TARGET, Build(58), sha).unwrap();
        let sig = key.sign(&manifest);
        key.public_key().verify(&manifest, &sig).unwrap();

        // Gebunden an Target, Build und Inhalt
        for other in [
            Manifest::new("aarch64-unknown-linux-musl", Build(58), sha).unwrap(),
            Manifest::new(TARGET, Build(57), sha).unwrap(),
            Manifest::new(TARGET, Build(58), Sha256::digest(b"binarY")).unwrap(),
        ] {
            assert!(key.public_key().verify(&other, &sig).is_err(), "{other:?}");
        }
        // Und an den Schlüssel
        let stranger = SecretKey::generate().unwrap();
        assert!(stranger.public_key().verify(&manifest, &sig).is_err());
    }

    #[test]
    fn message_format_is_stable() {
        let m = Manifest::new(TARGET, Build(7), [0xab; 32]).unwrap();
        let text = String::from_utf8(m.message()).unwrap();
        assert_eq!(
            text,
            format!(
                "fymonitoring/scout-update/v1\ntarget={TARGET}\nbuild=7\nsha256={}\n",
                "ab".repeat(32)
            )
        );
    }

    #[test]
    fn rejects_odd_targets() {
        for bad in ["", "x86\nbuild=99", "X86_64", "a b", &"a".repeat(65)] {
            assert!(validate_target(bad).is_err(), "{bad:?}");
        }
        validate_target("armv7-unknown-linux-musleabihf").unwrap();
    }

    #[test]
    fn key_file_roundtrip() {
        let key = SecretKey::generate().unwrap();
        let text = key.to_file_text();
        let again = SecretKey::parse(&text).unwrap();
        assert_eq!(again.public_key(), key.public_key());

        // Der Public Key steht lesbar in der Datei, z. B. für build-release.sh.
        let line = text
            .lines()
            .find(|l| l.starts_with("public-key: "))
            .unwrap();
        assert_eq!(line["public-key: ".len()..], key.public_key().to_string());

        // Ein fremder Public Key fällt auf.
        let other = SecretKey::generate().unwrap().public_key().to_string();
        let tampered = text.replace(&key.public_key().to_string(), &other);
        assert!(SecretKey::parse(&tampered).is_err());
        assert!(SecretKey::parse("secret-key: AAAA").is_err());
    }

    #[test]
    fn sig_file_roundtrip_and_checks() {
        let key = SecretKey::generate().unwrap();
        let data = b"\x7fELF...";
        let sha = Sha256::digest(data);
        let sig = SigFile::sign(&key, TARGET, Build(58), data.len() as u64, sha).unwrap();
        let parsed = SigFile::parse(&sig.to_toml()).unwrap();
        assert_eq!(parsed, sig);
        parsed.verify_binary(data.len() as u64, &sha).unwrap();
        assert!(parsed.verify_binary(1, &sha).is_err(), "Größe");
        assert!(
            parsed
                .verify_binary(data.len() as u64, &Sha256::digest(b"x"))
                .is_err(),
            "Inhalt"
        );

        // Build in der Datei erhöht → Signatur passt nicht mehr (kein „Hochstufen“).
        let forged = sig.to_toml().replace("build = 58", "build = 99");
        assert!(SigFile::parse(&forged).unwrap().verify_self().is_err());
        assert!(SigFile::parse(&sig.to_toml().replace("format = 1", "format = 2")).is_err());
    }

    #[test]
    fn hashes_files_in_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        let data = vec![7u8; 40_000];
        std::fs::write(&path, &data).unwrap();
        assert_eq!(
            Sha256::file(&path).unwrap(),
            (40_000, Sha256::digest(&data))
        );
        assert_eq!(
            hex(&Sha256::digest(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
