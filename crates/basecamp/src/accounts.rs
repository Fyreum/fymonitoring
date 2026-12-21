//! Konten, eigene Sitzungen und Basecamp-Konfiguration für die Seite „Einstellungen“.
//!
//! - Alle Konten sind gleichberechtigt: jedes darf Konten anlegen, löschen und deren Passwort
//!   neu setzen. Anlegen und Passwort setzen verlangen das eigene Passwort – sonst könnte, wer
//!   nur ein Sitzungs-Cookie erbeutet, sich ein dauerhaftes Konto verschaffen.
//! - Das eigene Konto lässt sich hier nicht löschen (dafür braucht es ein zweites Konto oder
//!   `fybasecamp user remove`), das letzte Konto nie.
//! - Sitzungen werden über eine zufällige `id` angesprochen; der Token-Hash bleibt intern.

use std::net::SocketAddr;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use crate::api::{ApiError, ApiState};
use crate::auth::{self, CurrentSession, normalize_username, validate_password};
use crate::config::TlsSource;
use crate::store::{AccountEntry, DeleteUser, SessionEntry};
use crate::{log, now_ms};

type Shared = Arc<ApiState>;

#[derive(Serialize)]
pub struct AccountView {
    #[serde(flatten)]
    entry: AccountEntry,
    /// Das angemeldete Konto selbst
    current: bool,
}

fn account_not_found() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "Konto nicht gefunden")
}

/// `GET /api/v1/users`
pub async fn list_users(
    State(state): State<Shared>,
    Extension(session): Extension<CurrentSession>,
) -> Result<Json<Vec<AccountView>>, ApiError> {
    let now = now_ms();
    let accounts = state.db.read(move |s| s.accounts(now)).await?;
    Ok(Json(
        accounts
            .into_iter()
            .map(|entry| AccountView {
                current: entry.id == session.user_id,
                entry,
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewAccount {
    name: String,
    password: String,
    /// Passwort des angemeldeten Kontos zur Bestätigung
    current: String,
}

/// `POST /api/v1/users`
pub async fn add_user(
    State(state): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Extension(session): Extension<CurrentSession>,
    Json(body): Json<NewAccount>,
) -> Result<(StatusCode, Json<AccountView>), ApiError> {
    auth::confirm_password(&state, peer.ip(), session.user_id, body.current).await?;
    let name = normalize_username(&body.name).map_err(ApiError::bad_request)?;
    validate_password(&body.password).map_err(ApiError::bad_request)?;
    let hash = state.auth.hash(body.password).await?;
    let now = now_ms();
    let created = name.clone();
    state
        .db
        .write(move |s| s.create_user(&created, &hash, now))
        .await
        .map_err(|e| match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::ConstraintViolation) => ApiError::new(
                StatusCode::CONFLICT,
                format!("Das Konto {name} existiert bereits"),
            ),
            _ => e.into(),
        })?;
    log::info(format_args!(
        "{} hat das Konto {name} angelegt",
        session.name
    ));
    let entry = state
        .db
        .read(move |s| s.accounts(now))
        .await?
        .into_iter()
        .find(|a| a.name == name)
        .ok_or_else(account_not_found)?;
    Ok((
        StatusCode::CREATED,
        Json(AccountView {
            entry,
            current: false,
        }),
    ))
}

/// `DELETE /api/v1/users/{name}` – nie das eigene und nie das letzte Konto.
pub async fn delete_user(
    State(state): State<Shared>,
    Extension(session): Extension<CurrentSession>,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    let user_id = session.user_id;
    let target = name.clone();
    match state
        .db
        .write(move |s| s.delete_other_user(&target, user_id))
        .await?
    {
        DeleteUser::Deleted => {
            log::info(format_args!(
                "{} hat das Konto {name} gelöscht",
                session.name
            ));
            Ok(StatusCode::NO_CONTENT)
        }
        DeleteUser::NotFound => Err(account_not_found()),
        DeleteUser::IsSelf => Err(ApiError::new(
            StatusCode::CONFLICT,
            "Das eigene Konto lässt sich nicht löschen – das geht nur von einem anderen Konto aus",
        )),
        DeleteUser::LastAccount => Err(ApiError::new(
            StatusCode::CONFLICT,
            "Das letzte Konto lässt sich nicht löschen",
        )),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasswordReset {
    password: String,
    /// Passwort des angemeldeten Kontos zur Bestätigung
    current: String,
}

/// `POST /api/v1/users/{name}/password` – setzt das Passwort eines anderen Kontos und beendet
/// alle seine Sitzungen. Das eigene Passwort ändert `auth/password`.
pub async fn reset_password(
    State(state): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Extension(session): Extension<CurrentSession>,
    Path(name): Path<String>,
    Json(body): Json<PasswordReset>,
) -> Result<StatusCode, ApiError> {
    auth::confirm_password(&state, peer.ip(), session.user_id, body.current).await?;
    let lookup = name.clone();
    let user = state
        .db
        .read(move |s| s.user_by_name(&lookup))
        .await?
        .ok_or_else(account_not_found)?;
    if user.id == session.user_id {
        return Err(ApiError::bad_request(
            "Das eigene Passwort lässt sich nur mit dem aktuellen Passwort ändern",
        ));
    }
    validate_password(&body.password).map_err(ApiError::bad_request)?;
    let hash = state.auth.hash(body.password).await?;
    let id = user.id;
    state
        .db
        .write(move |s| s.set_password(id, &hash, None, now_ms()))
        .await?;
    log::info(format_args!(
        "{} hat das Passwort von {} neu gesetzt",
        session.name, user.name
    ));
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v1/auth/sessions` – gültige Sitzungen des angemeldeten Kontos.
pub async fn list_sessions(
    State(state): State<Shared>,
    Extension(session): Extension<CurrentSession>,
) -> Result<Json<Vec<SessionEntry>>, ApiError> {
    let now = now_ms();
    let user_id = session.user_id;
    let current = session.token_hash;
    Ok(Json(
        state
            .db
            .read(move |s| s.user_sessions(user_id, &current, now))
            .await?,
    ))
}

/// `DELETE /api/v1/auth/sessions/{id}` – beendet eine eigene Sitzung; die aktuelle wie Abmelden.
pub async fn end_session(
    State(state): State<Shared>,
    Extension(session): Extension<CurrentSession>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let user_id = session.user_id;
    let current = session.token_hash;
    let ended = state
        .db
        .write(move |s| s.delete_user_session(user_id, &id, &current))
        .await?;
    match ended {
        None => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "Sitzung nicht gefunden",
        )),
        Some(true) => Ok((
            StatusCode::NO_CONTENT,
            [(SET_COOKIE, auth::clear_cookie(auth::is_https(&headers)))],
        )
            .into_response()),
        Some(false) => Ok(StatusCode::NO_CONTENT.into_response()),
    }
}

#[derive(Serialize)]
pub struct Ended {
    ended: usize,
}

/// `DELETE /api/v1/auth/sessions` – beendet alle anderen Sitzungen des Kontos.
pub async fn end_other_sessions(
    State(state): State<Shared>,
    Extension(session): Extension<CurrentSession>,
) -> Result<Json<Ended>, ApiError> {
    let user_id = session.user_id;
    let keep = session.token_hash;
    let ended = state
        .db
        .write(move |s| s.delete_other_sessions(user_id, &keep))
        .await?;
    if ended > 0 {
        log::info(format_args!(
            "{} hat {ended} andere Sitzungen beendet",
            session.name
        ));
    }
    Ok(Json(Ended { ended }))
}

/// Werte aus `basecamp.toml` (nur lesbar, Änderungen wirken nach einem Neustart).
#[derive(Serialize)]
pub struct ConfigView {
    /// Pfad der Konfigurationsdatei, wie sie beim Start gesucht wurde
    config_path: String,
    /// Ob die Datei existiert; sonst gelten die Defaults
    config_file: bool,
    listen: String,
    /// Eingebautes HTTPS: `off`, `files` (`tls_cert`/`tls_key`) oder `self_signed`
    tls: &'static str,
    /// Zertifikatsdatei bei `files`
    tls_cert: Option<String>,
    data_dir: String,
    scout_dir: String,
    poll_interval_secs: u32,
    /// Aufbewahrung der Rohwerte in Tagen
    retention_days: u32,
    /// Aufbewahrung der Minuten- bzw. Stunden-Rollups in Tagen, wie sie gelten (gröbere
    /// Auflösungen bleiben mindestens so lange wie feinere)
    retention_minute_days: u32,
    retention_hour_days: u32,
    /// Datenbank samt WAL in Bytes; null, wenn nicht lesbar
    database_bytes: Option<u64>,
    /// Alle Targets, die der Installer kennt (verfügbare stehen in `GET /basecamp`)
    known_scout_targets: &'static [&'static str],
}

fn display_path(path: &FsPath) -> String {
    std::path::absolute(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string()
}

fn days(ms: i64) -> u32 {
    u32::try_from(ms / 86_400_000).unwrap_or(u32::MAX)
}

async fn file_size(path: PathBuf) -> Option<u64> {
    tokio::fs::metadata(path).await.ok().map(|m| m.len())
}

/// `GET /api/v1/basecamp/config`
pub async fn basecamp_config(State(state): State<Shared>) -> Json<ConfigView> {
    let config = &state.config;
    let db = config.db_path();
    let wal = PathBuf::from(format!("{}-wal", db.display()));
    let database_bytes = match (file_size(db).await, file_size(wal).await) {
        (Some(db), wal) => Some(db + wal.unwrap_or(0)),
        (None, _) => None,
    };
    Json(ConfigView {
        config_path: display_path(&state.config_path),
        config_file: tokio::fs::metadata(&state.config_path)
            .await
            .is_ok_and(|m| m.is_file()),
        listen: config.listen.to_string(),
        tls: match config.tls() {
            None => "off",
            Some(TlsSource::Files { .. }) => "files",
            Some(TlsSource::SelfSigned) => "self_signed",
        },
        tls_cert: config.tls_cert.as_deref().map(display_path),
        data_dir: display_path(&config.data_dir),
        scout_dir: display_path(&config.scout_dir()),
        poll_interval_secs: config.poll_interval_secs,
        retention_days: config.retention_days,
        retention_minute_days: days(state.retention.minute_ms),
        retention_hour_days: days(state.retention.hour_ms),
        database_bytes,
        known_scout_targets: crate::install::SCOUT_TARGETS,
    })
}
