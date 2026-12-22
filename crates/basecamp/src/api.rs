//! REST-API für die Web-UI unter `/api/v1`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::http::header::RETRY_AFTER;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router, middleware};
use fy_protocol::{Build, DEFAULT_SCOUT_PORT, Fingerprint, PROTOCOL_VERSION};
use serde::{Deserialize, Deserializer, Serialize};

use crate::accounts;
use crate::auth::{self, Auth};
use crate::config::Config;
use crate::poller::Pollers;
use crate::rollup::{self, Retention};
use crate::store::{Db, DiskBucket, ScoutPatch, ScoutView};
use crate::updates::{ReleaseInfo, UpdateError, Updater};
use crate::{BUILD, log, now_ms};

/// So lange nach dem Update wartet der Poller, bevor er den neu startenden Scout abfragt.
const POLL_AFTER_UPDATE: Duration = Duration::from_secs(8);

pub struct ApiState {
    pub db: Db,
    pub pollers: Arc<Pollers>,
    pub updater: Arc<Updater>,
    pub fingerprint: Fingerprint,
    pub poll_interval_secs: u32,
    pub scout_dir: PathBuf,
    pub auth: Auth,
    /// Aufbewahrung je Auflösung; bestimmt, woraus `series` liest.
    pub retention: Retention,
    /// Geladene Konfiguration und ihr Pfad, für die Anzeige unter „Einstellungen“
    pub config: Config,
    pub config_path: PathBuf,
    pub alerts: Arc<crate::alerts::Alerts>,
}

type Shared = Arc<ApiState>;

/// Alle Endpunkte außer `auth/session`, `auth/login`, `auth/setup` und `auth/logout` verlangen
/// eine Sitzung; ändernde Anfragen müssen von derselben Origin kommen.
pub fn router(state: Shared) -> Router {
    let protected = Router::new()
        .route("/api/v1/basecamp", get(basecamp))
        .route("/api/v1/scouts", get(list_scouts).post(add_scout))
        .route(
            "/api/v1/scouts/{id}",
            get(get_scout).patch(update_scout).delete(delete_scout),
        )
        .route("/api/v1/scouts/{id}/poll", post(poll_now))
        .route("/api/v1/scouts/{id}/update", post(update_now))
        .route("/api/v1/series", get(series))
        .route("/api/v1/auth/password", post(auth::change_password))
        .route("/api/v1/basecamp/config", get(accounts::basecamp_config))
        .route(
            "/api/v1/users",
            get(accounts::list_users).post(accounts::add_user),
        )
        .route("/api/v1/users/{name}/delete", post(accounts::delete_user))
        .route(
            "/api/v1/users/{name}/password",
            post(accounts::reset_password),
        )
        .route(
            "/api/v1/auth/sessions",
            get(accounts::list_sessions).delete(accounts::end_other_sessions),
        )
        .route("/api/v1/auth/sessions/{id}", delete(accounts::end_session))
        .merge(crate::alerts::api::routes())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_session,
        ));
    Router::new()
        .route("/api/v1/auth/session", get(auth::session_info))
        .route("/api/v1/auth/login", post(auth::login))
        .route("/api/v1/auth/setup", post(auth::setup))
        .route("/api/v1/auth/logout", post(auth::logout))
        .merge(protected)
        .layer(middleware::from_fn(auth::same_origin))
        .with_state(state)
}

#[derive(Serialize)]
struct BasecampInfo {
    build: Build,
    protocol: u16,
    fingerprint: Fingerprint,
    poll_interval_secs: u32,
    /// Neuester signierter Scout-Build, den dieses Basecamp verteilen kann (über alle Targets).
    latest_scout_build: Option<Build>,
    /// Signierte Scout-Builds je Target – Grundlage für Remote-Updates.
    scout_releases: Vec<ReleaseInfo>,
    /// Targets, für die der Installer ein Scout-Binary vom Basecamp laden kann.
    scout_targets: Vec<&'static str>,
    /// Scouts werden ohne Rückfrage aktualisiert (`auto_update_scouts`).
    auto_update_scouts: bool,
}

async fn basecamp(State(state): State<Shared>) -> Json<BasecampInfo> {
    let releases = state.updater.releases().await;
    Json(BasecampInfo {
        build: BUILD,
        protocol: PROTOCOL_VERSION,
        fingerprint: state.fingerprint,
        poll_interval_secs: state.poll_interval_secs,
        latest_scout_build: releases.iter().map(|r| r.build()).max(),
        scout_releases: releases
            .iter()
            .map(|r| ReleaseInfo {
                target: r.target,
                build: r.build(),
            })
            .collect(),
        scout_targets: crate::install::available_targets(&state.scout_dir).await,
        auto_update_scouts: state.updater.auto,
    })
}

/// Ein Scout samt Update-Stand (verfügbarer Build, Hinderungsgrund).
async fn scout_view(state: &ApiState, id: i64) -> Result<ScoutView, ApiError> {
    let mut view = state
        .db
        .read(move |s| s.scout(id))
        .await?
        .ok_or_else(not_found)?;
    state
        .updater
        .annotate(std::slice::from_mut(&mut view))
        .await;
    Ok(view)
}

/// Spielt den neuesten signierten Build ein. Antwortet, sobald der Scout das Binary geprüft und
/// installiert hat; er startet dann neu, der nächste Abruf zeigt den neuen Build.
async fn update_now(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> Result<Json<ScoutView>, ApiError> {
    // Eigener Task: Bricht die Web-UI die Anfrage ab, läuft das Update trotzdem zu Ende.
    let updater = state.updater.clone();
    let result = tokio::spawn(async move { updater.update(id).await })
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    match result {
        Ok(_) => {
            state.pollers.start_after(id, POLL_AFTER_UPDATE);
            Ok(Json(scout_view(&state, id).await?))
        }
        Err(UpdateError::NotFound) => Err(not_found()),
        Err(UpdateError::Conflict(message)) => Err(ApiError::new(StatusCode::CONFLICT, message)),
        Err(UpdateError::Failed(message)) => Err(ApiError::new(StatusCode::BAD_GATEWAY, message)),
    }
}

/// Fragt einen Scout sofort ab, statt die Wartezeit nach Fehlern abzuwarten.
async fn poll_now(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let exists = state.db.read(move |s| s.poll_target(id)).await?.is_some();
    if !exists {
        return Err(not_found());
    }
    state.pollers.start(id);
    Ok(StatusCode::ACCEPTED)
}

async fn list_scouts(State(state): State<Shared>) -> Result<Json<Vec<ScoutView>>, ApiError> {
    let mut views = state.db.read(|s| s.scouts()).await?;
    state.updater.annotate(&mut views).await;
    Ok(Json(views))
}

async fn get_scout(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> Result<Json<ScoutView>, ApiError> {
    Ok(Json(scout_view(&state, id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewScout {
    address: String,
    fingerprint: Option<Fingerprint>,
    name: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

async fn add_scout(
    State(state): State<Shared>,
    Json(new): Json<NewScout>,
) -> Result<(StatusCode, Json<ScoutView>), ApiError> {
    let address = normalize_address(&new.address)?;
    let name = normalize_name(new.name)?;
    let tags = normalize_tags(new.tags)?;
    let fingerprint = new.fingerprint;
    let added = address.clone();
    let id = state
        .db
        .write(move |s| s.add_scout(&added, fingerprint, name.as_deref(), &tags, now_ms()))
        .await
        .map_err(|e| conflict_on_unique(e, &address))?;
    log::info(format_args!("Scout {id} hinzugefügt: {address}"));
    state.pollers.start(id);
    let view = scout_view(&state, id).await?;
    Ok((StatusCode::CREATED, Json(view)))
}

/// Felder, die fehlen, bleiben unverändert; `null` setzt Name bzw. Fingerprint zurück.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScoutUpdate {
    address: Option<String>,
    #[serde(default, deserialize_with = "present")]
    name: Option<Option<String>>,
    tags: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present")]
    fingerprint: Option<Option<Fingerprint>>,
}

/// Unterscheidet „Feld fehlt“ (`None`) von „Feld ist null“ (`Some(None)`).
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

async fn update_scout(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(update): Json<ScoutUpdate>,
) -> Result<Json<ScoutView>, ApiError> {
    let address = update
        .address
        .as_deref()
        .map(normalize_address)
        .transpose()?;
    let reconnect = address.is_some() || update.fingerprint.is_some();
    let patch = ScoutPatch {
        address: address.clone(),
        display_name: update.name.map(normalize_name).transpose()?,
        tags: update.tags.map(normalize_tags).transpose()?,
        fingerprint: update.fingerprint,
    };
    let found = state
        .db
        .write(move |s| s.update_scout(id, &patch))
        .await
        .map_err(|e| conflict_on_unique(e, address.as_deref().unwrap_or_default()))?;
    if !found {
        return Err(not_found());
    }
    if reconnect {
        state.pollers.start(id);
    }
    Ok(Json(scout_view(&state, id).await?))
}

async fn delete_scout(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state.pollers.stop(id);
    if state.db.write(move |s| s.delete_scout(id)).await? {
        log::info(format_args!("Scout {id} gelöscht"));
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(not_found())
    }
}

#[derive(Deserialize)]
struct SeriesQuery {
    /// Unix-Zeit in ms; Default: `to` − 1 h.
    from: Option<i64>,
    /// Unix-Zeit in ms; Default: jetzt.
    to: Option<i64>,
    /// Breite eines Zeitfensters in ms; Default: so, dass ~600 Punkte entstehen.
    step: Option<i64>,
    /// Nur ein Scout; Default: alle. Mit Scout enthält die Antwort auch die Disks je Mount.
    scout: Option<i64>,
}

/// Höchstens so viele Punkte pro Serie.
const MAX_POINTS: i64 = 2_000;
const DEFAULT_POINTS: i64 = 600;

/// Spaltenweise Zeitreihen, direkt für uPlot: `t[i]` gehört zu `cpu[i]` usw.
#[derive(Serialize)]
struct SeriesResponse {
    from: i64,
    to: i64,
    step_ms: i64,
    /// Beginn jedes Zeitfensters in Sekunden.
    t: Vec<i64>,
    /// Quelle der Werte: `raw`, `1m`, `10m` oder `1h` (Rollups je Minute, zehn Minuten, Stunde).
    source: &'static str,
    scouts: BTreeMap<i64, ScoutSeries>,
}

#[derive(Serialize)]
struct ScoutSeries {
    cpu: Vec<Option<f64>>,
    mem: Vec<Option<f64>>,
    swap: Vec<Option<f64>>,
    load1: Vec<Option<f64>>,
    net_rx: Vec<Option<f64>>,
    net_tx: Vec<Option<f64>>,
    /// Belegung in Prozent je Mount; nur bei Abfrage eines einzelnen Scouts.
    #[serde(skip_serializing_if = "Option::is_none")]
    disks: Option<BTreeMap<String, Vec<Option<f64>>>>,
    /// Höchstwerte je Fenster; nur bei Abfrage eines einzelnen Scouts.
    #[serde(skip_serializing_if = "Option::is_none")]
    cpu_max: Option<Vec<Option<f64>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mem_max: Option<Vec<Option<f64>>>,
}

fn disk_series(rows: Vec<DiskBucket>, points: usize) -> BTreeMap<String, Vec<Option<f64>>> {
    let mut out: BTreeMap<String, Vec<Option<f64>>> = BTreeMap::new();
    for row in rows {
        let Some(i) = usize::try_from(row.index).ok().filter(|&i| i < points) else {
            continue;
        };
        out.entry(row.mount).or_insert_with(|| vec![None; points])[i] = row.used_pct.map(round1);
    }
    out
}

/// Aufrunden für positive Werte (`i64::div_ceil` ist noch nicht stabil).
fn div_ceil(a: i64, b: i64) -> i64 {
    (a + b - 1) / b
}

/// Rundet auf eine Nachkommastelle – spart in großen Antworten viel JSON.
fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

async fn series(
    State(state): State<Shared>,
    Query(q): Query<SeriesQuery>,
) -> Result<Json<SeriesResponse>, ApiError> {
    let to = q.to.unwrap_or_else(now_ms);
    let from = q.from.unwrap_or(to - 3_600_000);
    if from >= to {
        return Err(ApiError::bad_request("from muss vor to liegen"));
    }
    let range = to - from;
    let step = q
        .step
        .unwrap_or(range / DEFAULT_POINTS)
        .max(div_ceil(range, MAX_POINTS))
        .max(1_000);
    // Günstigste Quelle für diese Auflösung; ab einer Minute wird `step` auf eine glatte Breite
    // aufgerundet, die ganze Rollup-Zeilen umfasst.
    let plan = rollup::plan(step, from, now_ms(), &state.retention);
    let (source, step) = (plan.source, plan.step_ms);
    // Fenster an Vielfachen von `step` ausrichten, damit sich Punkte beim Nachladen nicht verschieben.
    let from = from.div_euclid(step) * step;
    let points = usize::try_from(div_ceil(to - from, step)).unwrap_or(0);

    let scout = q.scout;
    let buckets = state
        .db
        .read(move |s| {
            let ids = match scout {
                Some(id) => vec![id],
                None => s.scout_ids()?,
            };
            ids.into_iter()
                .map(|id| {
                    let disks = match scout {
                        Some(_) => Some(rollup::disk_series(s, source, id, from, to, step)?),
                        None => None,
                    };
                    Ok((id, rollup::series(s, source, id, from, to, step)?, disks))
                })
                .collect::<crate::store::Result<Vec<_>>>()
        })
        .await?;

    let scouts = buckets
        .into_iter()
        .map(|(id, rows, disk_rows)| {
            let mut series = ScoutSeries {
                cpu: vec![None; points],
                mem: vec![None; points],
                swap: vec![None; points],
                load1: vec![None; points],
                net_rx: vec![None; points],
                net_tx: vec![None; points],
                disks: disk_rows.map(|rows| disk_series(rows, points)),
                cpu_max: scout.map(|_| vec![None; points]),
                mem_max: scout.map(|_| vec![None; points]),
            };
            for b in rows {
                let Some(i) = usize::try_from(b.index).ok().filter(|&i| i < points) else {
                    continue;
                };
                series.cpu[i] = Some(round1(b.cpu));
                series.mem[i] = b.mem.map(round1);
                series.swap[i] = b.swap.map(round1);
                series.load1[i] = b.load1.map(|l| (l * 100.0).round() / 100.0);
                series.net_rx[i] = Some(b.net_rx.round());
                series.net_tx[i] = Some(b.net_tx.round());
                if let Some(max) = &mut series.cpu_max {
                    max[i] = Some(round1(b.cpu_max));
                }
                if let Some(max) = &mut series.mem_max {
                    max[i] = b.mem_max.map(round1);
                }
            }
            (id, series)
        })
        .collect();

    Ok(Json(SeriesResponse {
        from,
        to,
        step_ms: step,
        t: (0..points as i64)
            .map(|k| (from + k * step) / 1000)
            .collect(),
        source: source.as_str(),
        scouts,
    }))
}

/// `host:port`; fehlt der Port, wird der Scout-Standardport ergänzt.
fn normalize_address(raw: &str) -> Result<String, ApiError> {
    let address = raw.trim();
    let invalid = || ApiError::bad_request(format!("ungültige Adresse: {raw:?}"));
    if address.is_empty() || address.contains(char::is_whitespace) || address.contains('/') {
        return Err(invalid());
    }
    if address.parse::<std::net::SocketAddr>().is_ok() {
        return Ok(address.to_owned());
    }
    // [IPv6] ohne Port
    if address.starts_with('[') && address.ends_with(']') {
        return Ok(format!("{address}:{DEFAULT_SCOUT_PORT}"));
    }
    match address.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() && !host.contains(':') => {
            port.parse::<u16>().map_err(|_| invalid())?;
            Ok(address.to_owned())
        }
        Some(_) => Err(invalid()),
        None => Ok(format!("{address}:{DEFAULT_SCOUT_PORT}")),
    }
}

fn normalize_name(name: Option<String>) -> Result<Option<String>, ApiError> {
    match name.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(n) if n.chars().count() > 64 => {
            Err(ApiError::bad_request("Name: höchstens 64 Zeichen"))
        }
        Some(n) => Ok(Some(n.to_owned())),
    }
}

fn normalize_tags(tags: Vec<String>) -> Result<Vec<String>, ApiError> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let tag = tag.trim().to_lowercase();
        if tag.is_empty() || out.contains(&tag) {
            continue;
        }
        if tag.chars().count() > 32 || tag.contains(char::is_whitespace) {
            return Err(ApiError::bad_request(format!(
                "Tag {tag:?}: höchstens 32 Zeichen, keine Leerzeichen"
            )));
        }
        out.push(tag);
    }
    if out.len() > 20 {
        return Err(ApiError::bad_request("höchstens 20 Tags"));
    }
    Ok(out)
}

fn not_found() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "Scout nicht gefunden")
}

fn conflict_on_unique(e: rusqlite::Error, address: &str) -> ApiError {
    match e.sqlite_error_code() {
        Some(rusqlite::ErrorCode::ConstraintViolation) => ApiError::new(
            StatusCode::CONFLICT,
            format!("Ein Scout mit der Adresse {address} existiert bereits"),
        ),
        _ => e.into(),
    }
}

/// Fehlerantwort als `{"error": "…"}`.
pub struct ApiError {
    status: StatusCode,
    message: String,
    retry_after: Option<Duration>,
}

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        ApiError {
            status,
            message: message.into(),
            retry_after: None,
        }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    pub fn too_many_requests(wait: Duration) -> Self {
        let minutes = wait.as_secs().div_ceil(60).max(1);
        ApiError {
            retry_after: Some(wait),
            ..Self::new(
                StatusCode::TOO_MANY_REQUESTS,
                format!("Zu viele Fehlversuche – bitte in {minutes} Min. erneut versuchen"),
            )
        }
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        log::error(format_args!("Datenbankfehler: {e}"));
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "interner Fehler")
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (
            self.status,
            Json(serde_json::json!({ "error": self.message })),
        )
            .into_response();
        if let Some(wait) = self.retry_after {
            response
                .headers_mut()
                .insert(RETRY_AFTER, wait.as_secs().max(1).into());
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let ok = |a: &str| normalize_address(a).ok();
        assert_eq!(ok("web-01"), Some("web-01:7443".into()));
        assert_eq!(ok(" 10.0.0.5:9000 "), Some("10.0.0.5:9000".into()));
        assert_eq!(ok("[::1]"), Some("[::1]:7443".into()));
        assert_eq!(ok("[::1]:8000"), Some("[::1]:8000".into()));
        assert_eq!(
            ok("host.example.org:7443"),
            Some("host.example.org:7443".into())
        );
        for bad in ["", "host:", "host:99999", "::1", "https://host", "a b:1"] {
            assert!(normalize_address(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn tags_and_names() {
        let tags = normalize_tags(vec![" Prod ".into(), "prod".into(), "".into(), "db".into()]);
        assert_eq!(tags.ok().unwrap(), ["prod", "db"]);
        assert!(normalize_tags(vec!["two words".into()]).is_err());
        assert_eq!(normalize_name(Some("  ".into())).ok().unwrap(), None);
        assert!(normalize_name(Some("x".repeat(65))).is_err());
    }

    #[test]
    fn update_distinguishes_missing_and_null() {
        let u: ScoutUpdate = serde_json::from_str(r#"{"name": null}"#).unwrap();
        assert!(matches!(u.name, Some(None)));
        assert!(u.fingerprint.is_none());
        let u: ScoutUpdate = serde_json::from_str(r#"{"tags": ["a"]}"#).unwrap();
        assert!(u.name.is_none());
    }
}
