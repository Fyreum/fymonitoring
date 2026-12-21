//! Dateien für den Scout-Installer, damit Server sich direkt beim Basecamp bedienen können:
//!
//! ```sh
//! curl -fsSL <basecamp>/install.sh | sudo sh -s -- --base-url <basecamp> --trust sha256:… [--readonly]
//! ```
//!
//! Skript, Unit und Default-Config sind einkompiliert. Die Scout-Binaries liegen im
//! Scout-Verzeichnis (`<scout_dir>/<target>/fyscout`, daneben die Signatur `fyscout.sig`),
//! damit sie ohne neues Basecamp-Release ausgetauscht werden können.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path as UrlPath, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use crate::log;

const INSTALL_SH: &str = include_str!("../../../packaging/install.sh");
const SCOUT_CONFIG: &str = include_str!("../../../packaging/config.toml");
const SCOUT_UNIT: &str = include_str!("../../../packaging/fyscout.service");

/// Targets, die `install.sh` anhand von `uname -m` anfragt.
pub const SCOUT_TARGETS: &[&str] = &[
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
    "armv7-unknown-linux-musleabihf",
];

pub fn router(scout_dir: PathBuf) -> Router {
    Router::new()
        .route(
            "/install.sh",
            get(|| async { text(INSTALL_SH, "text/x-shellscript") }),
        )
        .route(
            "/scout/config.toml",
            get(|| async { text(SCOUT_CONFIG, "application/toml") }),
        )
        .route(
            "/scout/fyscout.service",
            get(|| async { text(SCOUT_UNIT, "text/plain") }),
        )
        .route("/scout/{target}/fyscout", get(binary))
        .route("/scout/{target}/fyscout.sig", get(signature))
        .with_state(Arc::new(scout_dir))
}

fn text(body: &'static str, mime: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, format!("{mime}; charset=utf-8")),
            (header::CACHE_CONTROL, "no-cache".to_owned()),
        ],
        body,
    )
        .into_response()
}

fn binary_path(scout_dir: &Path, target: &str) -> PathBuf {
    scout_dir.join(target).join("fyscout")
}

async fn binary(
    State(scout_dir): State<Arc<PathBuf>>,
    UrlPath(target): UrlPath<String>,
) -> Response {
    scout_file(&scout_dir, &target, "fyscout", "application/octet-stream").await
}

/// Signatur des Scout-Binaries (`fysign`), u. a. für Remote-Updates.
async fn signature(
    State(scout_dir): State<Arc<PathBuf>>,
    UrlPath(target): UrlPath<String>,
) -> Response {
    scout_file(
        &scout_dir,
        &target,
        "fyscout.sig",
        "text/plain; charset=utf-8",
    )
    .await
}

async fn scout_file(scout_dir: &Path, target: &str, name: &str, mime: &'static str) -> Response {
    // Nur bekannte Targets: der Pfad stammt aus der URL.
    if !SCOUT_TARGETS.contains(&target) {
        return (StatusCode::NOT_FOUND, "unbekanntes Target\n").into_response();
    }
    let path = scout_dir.join(target).join(name);
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            bytes,
        )
            .into_response(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (
            StatusCode::NOT_FOUND,
            format!("Im Basecamp ist kein {name} für {target} hinterlegt.\n"),
        )
            .into_response(),
        Err(e) => {
            log::error(format_args!("{}: {e}", path.display()));
            (StatusCode::INTERNAL_SERVER_ERROR, "Datei nicht lesbar\n").into_response()
        }
    }
}

/// Targets, für die ein Binary hinterlegt ist.
pub async fn available_targets(scout_dir: &Path) -> Vec<&'static str> {
    let mut found = Vec::new();
    for &target in SCOUT_TARGETS {
        let is_file = tokio::fs::metadata(binary_path(scout_dir, target))
            .await
            .is_ok_and(|m| m.is_file());
        if is_file {
            found.push(target);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lists_only_present_targets() {
        let dir = tempfile::tempdir().unwrap();
        assert!(available_targets(dir.path()).await.is_empty());
        let target = dir.path().join("aarch64-unknown-linux-musl");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("fyscout"), b"\x7fELF").unwrap();
        assert_eq!(
            available_targets(dir.path()).await,
            ["aarch64-unknown-linux-musl"]
        );
    }

    #[test]
    fn installer_matches_served_paths() {
        // install.sh lädt genau diese Pfade; ändert sich einer, muss der Router mitziehen.
        assert!(INSTALL_SH.contains("$BASE_URL/scout/$TARGET/fyscout"));
        assert!(INSTALL_SH.contains("$BASE_URL/scout/config.toml"));
        assert!(INSTALL_SH.contains("$BASE_URL/scout/fyscout.service"));
        for target in SCOUT_TARGETS {
            assert!(INSTALL_SH.contains(target), "{target} fehlt in install.sh");
        }
    }
}
