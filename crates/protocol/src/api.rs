//! HTTP-API des Scouts. Aufrufer ist immer ein Basecamp (HTTPS mit mTLS);
//! das Basecamp wird über den Fingerprint seines Client-Zertifikats erkannt.

use serde::{Deserialize, Serialize};

use crate::Sample;

/// `GET` → [`crate::ScoutInfo`]
pub const PATH_INFO: &str = "/v1/info";
/// `GET` mit [`SamplesQuery`] → [`SamplesPage`]
pub const PATH_SAMPLES: &str = "/v1/samples";
/// `POST` mit [`AckRequest`] → `204 No Content`
pub const PATH_ACK: &str = "/v1/ack";
/// `POST`, Body = rohes Scout-Binary, Metadaten in den `HEADER_UPDATE_*`-Headern,
/// `Content-Length` ist Pflicht → [`UpdateAccepted`]; danach startet der Scout neu.
/// Nur erlaubt mit [`crate::Scope::Update`] und `allow_updates = true` am Scout.
///
/// Pfad und Header bleiben über Protokollversionen hinweg gleich, damit auch Scouts mit
/// veraltetem Protokoll noch aktualisiert werden können.
pub const PATH_UPDATE: &str = "/v1/update";

/// Seitengröße, wenn [`SamplesQuery::limit`] fehlt.
pub const DEFAULT_PAGE_SIZE: u32 = 500;
/// Obergrenze für [`SamplesQuery::limit`]; hält den Speicherbedarf des Scouts klein.
pub const MAX_PAGE_SIZE: u32 = 2_000;

/// Build-Nummer des gesendeten Binaries; muss größer sein als die laufende.
pub const HEADER_UPDATE_BUILD: &str = "x-fy-build";
/// Target-Triple des gesendeten Binaries; muss zum Scout passen.
pub const HEADER_UPDATE_TARGET: &str = "x-fy-target";
/// Ed25519-Signatur (Base64) über Target, Build und SHA-256 des Binaries, wie `fysign` sie
/// erzeugt (Format: `fy_sign::Manifest`).
pub const HEADER_UPDATE_SIGNATURE: &str = "x-fy-signature";
/// Obergrenze für ein Scout-Binary (aktuell ≈ 3 MB).
pub const MAX_UPDATE_SIZE: u64 = 32 * 1024 * 1024;

/// Query-Parameter für `GET /v1/samples`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SamplesQuery {
    /// Nur Samples mit `seq > after` liefern.
    pub after: u64,
    /// Höchstens so viele Samples; Default [`DEFAULT_PAGE_SIZE`], Obergrenze [`MAX_PAGE_SIZE`].
    #[serde(default)]
    pub limit: Option<u32>,
}

/// Antwort auf `GET /v1/samples`, aufsteigend nach `seq` sortiert.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SamplesPage {
    pub samples: Vec<Sample>,
    /// Es liegen weitere Samples nach dem letzten dieser Seite bereit.
    pub has_more: bool,
}

/// Body für `POST /v1/ack`: Alles bis einschließlich `seq` ist beim Basecamp gespeichert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AckRequest {
    pub seq: u64,
}

/// Antwort auf `POST /v1/update`: Das Binary ist installiert, der Scout beendet sich gleich
/// und wird von systemd mit dem neuen Build gestartet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateAccepted {
    pub build: crate::Build,
}
