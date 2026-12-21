use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// SHA-256-Fingerprint eines Zertifikats (über dessen DER-Kodierung).
///
/// Kanonische Form: `sha256:` + 64 Hex-Zeichen in Kleinbuchstaben.
/// Beim Parsen sind Großbuchstaben, Doppelpunkte zwischen den Bytes (wie bei
/// `openssl x509 -fingerprint`) und ein fehlendes `sha256:`-Präfix erlaubt.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    /// Aus einem bereits berechneten SHA-256-Digest.
    pub const fn from_sha256(digest: [u8; 32]) -> Self {
        Fingerprint(digest)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseFingerprintError;

impl fmt::Display for ParseFingerprintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ungültiger Fingerprint, erwartet: sha256:<64 Hex-Zeichen>")
    }
}

impl std::error::Error for ParseFingerprintError {}

impl FromStr for Fingerprint {
    type Err = ParseFingerprintError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        let hex = match s.get(..7) {
            Some(prefix) if prefix.eq_ignore_ascii_case("sha256:") => &s[7..],
            _ => s,
        };
        let mut out = [0u8; 32];
        let mut nibbles = hex.bytes().filter(|&b| b != b':');
        for byte in &mut out {
            let hi = nibbles
                .next()
                .and_then(hex_value)
                .ok_or(ParseFingerprintError)?;
            let lo = nibbles
                .next()
                .and_then(hex_value)
                .ok_or(ParseFingerprintError)?;
            *byte = (hi << 4) | lo;
        }
        if nibbles.next().is_some() {
            return Err(ParseFingerprintError);
        }
        Ok(Fingerprint(out))
    }
}

fn hex_value(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("sha256:")?;
        for b in self.0 {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({self})")
    }
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Fingerprint {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEX: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn canonical_roundtrip() {
        let fp: Fingerprint = format!("sha256:{HEX}").parse().unwrap();
        assert_eq!(fp.to_string(), format!("sha256:{HEX}"));
        assert_eq!(fp.as_bytes()[1], 0x11);
    }

    #[test]
    fn accepts_openssl_style() {
        let colon = HEX
            .as_bytes()
            .chunks(2)
            .map(|c| std::str::from_utf8(c).unwrap().to_uppercase())
            .collect::<Vec<_>>()
            .join(":");
        let fp: Fingerprint = colon.parse().unwrap();
        assert_eq!(fp.to_string(), format!("sha256:{HEX}"));
        let prefixed: Fingerprint = format!("SHA256:{colon}").parse().unwrap();
        assert_eq!(prefixed, fp);
    }

    #[test]
    fn rejects_garbage() {
        for bad in [
            "",
            "sha256:",
            "sha256:abc",
            &format!("{HEX}00"),
            &HEX.replace('a', "g"),
        ] {
            assert!(bad.parse::<Fingerprint>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn serde_as_string() {
        let fp: Fingerprint = HEX.parse().unwrap();
        let json = serde_json::to_string(&fp).unwrap();
        assert_eq!(json, format!("\"sha256:{HEX}\""));
        assert_eq!(serde_json::from_str::<Fingerprint>(&json).unwrap(), fp);
    }
}
