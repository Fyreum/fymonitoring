//! Ausliefern der Web-UI. Release-Builds betten `web/dist` ins Binary ein; Debug-Builds
//! lesen die Dateien zur Laufzeit von der Platte (nach `npm run build` kein Neukompilieren nötig).

use axum::http::{StatusCode, Uri, header};
use axum::response::{Html, IntoResponse, Response};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "../../web/dist/"]
#[allow_missing = true]
struct Assets;

const NOT_BUILT: &str = "<!doctype html><meta charset=utf-8><title>FyMonitoring</title>\
<p style=\"font-family:system-ui;padding:2rem\">Die Web-UI ist nicht gebaut. \
Bitte <code>npm run build</code> in <code>web/</code> ausführen.</p>";

pub async fn static_files(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if path.starts_with("api/") {
        return (StatusCode::NOT_FOUND, "unbekannter API-Pfad").into_response();
    }
    if let Some(file) = Assets::get(path).filter(|_| !path.is_empty()) {
        // Dateien unter assets/ tragen einen Hash im Namen und ändern sich nie.
        let cache = if path.starts_with("assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        return (
            [
                (header::CONTENT_TYPE, file.metadata.mimetype().to_owned()),
                (header::CACHE_CONTROL, cache.to_owned()),
            ],
            file.data,
        )
            .into_response();
    }
    // Alles andere ist eine Route der Single-Page-App.
    match Assets::get("index.html") {
        Some(index) => ([(header::CACHE_CONTROL, "no-cache")], Html(index.data)).into_response(),
        None => Html(NOT_BUILT).into_response(),
    }
}
