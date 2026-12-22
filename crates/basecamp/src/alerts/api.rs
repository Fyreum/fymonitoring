//! REST-API der Alarme (`/api/v1/alerts`, `/api/v1/alert-rules`, `/api/v1/alert-channels`).
//! Alle Endpunkte verlangen eine Sitzung; der Router hängt sie in `api::router` mit ein.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Extension, Json, Router};
use serde::{Deserialize, Deserializer, Serialize};

use super::notify::{ChannelKind, build_request, mask_url, test_message};
use super::store::{self, AckOutcome, AlertEvent, Channel, EventQuery, EventState};
use super::{Comparison, ErrorKind, Metric, Rule, Scope, Severity};
use crate::api::{ApiError, ApiState};
use crate::auth::CurrentSession;
use crate::{log, now_ms};

type Shared = Arc<ApiState>;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/v1/alerts", get(list_events))
        .route(
            "/api/v1/alerts/{id}/ack",
            post(acknowledge).delete(unacknowledge),
        )
        .route("/api/v1/alert-rules", get(list_rules).post(create_rule))
        .route(
            "/api/v1/alert-rules/{id}",
            patch(update_rule).delete(delete_rule),
        )
        .route(
            "/api/v1/alert-channels",
            get(list_channels).post(create_channel),
        )
        .route("/api/v1/alert-channels/test", post(test_channel))
        .route(
            "/api/v1/alert-channels/{id}",
            patch(update_channel).delete(delete_channel),
        )
}

/// Unterscheidet „Feld fehlt“ (`None`) von „Feld ist null“ (`Some(None)`).
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

fn not_found(what: &str) -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, format!("{what} nicht gefunden"))
}

// ---------------------------------------------------------------------------------------------
// Alarme

#[derive(Deserialize)]
struct EventsQuery {
    /// `active`, `ended` oder `all` (Default)
    state: Option<String>,
    scout: Option<i64>,
    rule: Option<i64>,
    from: Option<i64>,
    to: Option<i64>,
    limit: Option<u32>,
}

const DEFAULT_LIMIT: u32 = 100;
const MAX_LIMIT: u32 = 1000;

async fn list_events(
    State(state): State<Shared>,
    Query(q): Query<EventsQuery>,
) -> Result<Json<Vec<AlertEvent>>, ApiError> {
    let query = EventQuery {
        state: match q.state.as_deref() {
            None | Some("all") => EventState::All,
            Some("active") => EventState::Active,
            Some("ended") => EventState::Ended,
            Some(other) => {
                return Err(ApiError::bad_request(format!(
                    "state: unbekannter Wert {other:?}"
                )));
            }
        },
        scout: q.scout,
        rule: q.rule,
        from: q.from,
        to: q.to,
        limit: q.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT),
    };
    Ok(Json(
        state
            .db
            .read(move |s| store::events(&s.conn, &query))
            .await?,
    ))
}

async fn set_ack(
    state: &Shared,
    id: i64,
    by: Option<String>,
) -> Result<Json<AlertEvent>, ApiError> {
    let now = now_ms();
    let outcome = state
        .db
        .write(move |s| store::acknowledge(&s.conn, id, by.as_deref().map(|b| (now, b))))
        .await?;
    match outcome {
        AckOutcome::NotFound => Err(not_found("Alarm")),
        AckOutcome::Ended => Err(ApiError::new(
            StatusCode::CONFLICT,
            "Alarm ist bereits beendet",
        )),
        AckOutcome::Done => state
            .db
            .read(move |s| store::event(&s.conn, id))
            .await?
            .map(Json)
            .ok_or_else(|| not_found("Alarm")),
    }
}

/// Bestätigt einen laufenden Alarm („gesehen, kümmere mich“). Benachrichtigungen ändern sich nicht.
async fn acknowledge(
    State(state): State<Shared>,
    Extension(session): Extension<CurrentSession>,
    Path(id): Path<i64>,
) -> Result<Json<AlertEvent>, ApiError> {
    set_ack(&state, id, Some(session.name)).await
}

async fn unacknowledge(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> Result<Json<AlertEvent>, ApiError> {
    set_ack(&state, id, None).await
}

// ---------------------------------------------------------------------------------------------
// Regeln

#[derive(Serialize)]
struct RuleView {
    id: i64,
    name: String,
    metric: Metric,
    mount: Option<String>,
    error_kind: Option<ErrorKind>,
    comparison: Comparison,
    threshold: f64,
    duration_min: u32,
    /// `all`, `tag` oder `scout`
    scope: &'static str,
    tag: Option<String>,
    scout_id: Option<i64>,
    severity: Severity,
    enabled: bool,
    notify: bool,
    created_ms: i64,
    updated_ms: i64,
    /// Laufende Alarme dieser Regel
    active: i64,
}

impl RuleView {
    fn new(rule: Rule, active: i64) -> RuleView {
        let (scope, tag, scout_id) = match rule.scope {
            Scope::All => ("all", None, None),
            Scope::Tag(tag) => ("tag", Some(tag), None),
            Scope::Scout(id) => ("scout", None, Some(id)),
        };
        RuleView {
            id: rule.id,
            name: rule.name,
            metric: rule.metric,
            mount: rule.mount,
            error_kind: rule.error_kind,
            comparison: rule.comparison,
            threshold: rule.threshold,
            duration_min: rule.duration_min,
            scope,
            tag,
            scout_id,
            severity: rule.severity,
            enabled: rule.enabled,
            notify: rule.notify,
            created_ms: rule.created_ms,
            updated_ms: rule.updated_ms,
            active,
        }
    }
}

/// Felder für Anlegen (Pflicht: `name`, `metric`, bei Schwellen-Metriken `threshold`) und Ändern
/// (fehlende Felder bleiben, `null` setzt `mount`/`tag`/`scout_id` zurück).
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RuleInput {
    name: Option<String>,
    metric: Option<Metric>,
    #[serde(default, deserialize_with = "present")]
    mount: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    error_kind: Option<Option<ErrorKind>>,
    comparison: Option<Comparison>,
    threshold: Option<f64>,
    duration_min: Option<u32>,
    scope: Option<String>,
    #[serde(default, deserialize_with = "present")]
    tag: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    scout_id: Option<Option<i64>>,
    severity: Option<Severity>,
    enabled: Option<bool>,
    notify: Option<bool>,
}

const MAX_DURATION_MIN: u32 = 24 * 60;

/// Übernimmt die Eingabe in `base` und prüft das Ergebnis. Felder, die zur Metrik nicht passen,
/// werden geleert.
fn apply_rule(input: RuleInput, base: Option<Rule>) -> Result<Rule, ApiError> {
    let creating = base.is_none();
    let base = base.unwrap_or(Rule {
        id: 0,
        name: String::new(),
        metric: Metric::Cpu,
        mount: None,
        error_kind: None,
        comparison: Comparison::Above,
        threshold: f64::NAN,
        duration_min: 0,
        scope: Scope::All,
        severity: Severity::Warning,
        enabled: true,
        notify: true,
        created_ms: 0,
        updated_ms: 0,
    });
    if creating && input.metric.is_none() {
        return Err(ApiError::bad_request("metric fehlt"));
    }
    let name = input.name.unwrap_or(base.name).trim().to_owned();
    if name.is_empty() {
        return Err(ApiError::bad_request("Name: bitte angeben"));
    }
    if name.chars().count() > 64 {
        return Err(ApiError::bad_request("Name: höchstens 64 Zeichen"));
    }
    let metric = input.metric.unwrap_or(base.metric);
    let duration_min = input.duration_min.unwrap_or(base.duration_min);
    if duration_min > MAX_DURATION_MIN {
        return Err(ApiError::bad_request(
            "Dauer: höchstens 1440 Minuten (24 Stunden)",
        ));
    }

    let mut threshold = input.threshold.unwrap_or(base.threshold);
    let mut comparison = input.comparison.unwrap_or(base.comparison);
    match metric {
        m if m.is_percent() => {
            if !(0.0..=100.0).contains(&threshold) {
                return Err(ApiError::bad_request(
                    "Schwelle: Prozentwert zwischen 0 und 100 angeben",
                ));
            }
        }
        Metric::Load => {
            if !(threshold > 0.0 && threshold <= 100.0) {
                return Err(ApiError::bad_request(
                    "Schwelle: Load je Kern größer als 0 angeben, z. B. 1,5",
                ));
            }
        }
        Metric::Offline => {
            if duration_min == 0 {
                return Err(ApiError::bad_request(
                    "Dauer: Offline-Regeln brauchen mindestens 1 Minute",
                ));
            }
            threshold = 0.0;
            comparison = Comparison::Above;
        }
        _ => {
            threshold = 0.0;
            comparison = Comparison::Above;
        }
    }

    let mount = match metric {
        Metric::Disk => match input.mount.unwrap_or(base.mount) {
            Some(m) if !m.trim().is_empty() => {
                let m = m.trim().to_owned();
                if m.chars().count() > 256 {
                    return Err(ApiError::bad_request("Mount: höchstens 256 Zeichen"));
                }
                Some(m)
            }
            _ => None,
        },
        _ => None,
    };
    let error_kind = match metric {
        Metric::Error => Some(
            input
                .error_kind
                .unwrap_or(base.error_kind)
                .unwrap_or(ErrorKind::Any),
        ),
        _ => None,
    };

    let (base_tag, base_scout) = match &base.scope {
        Scope::Tag(t) => (Some(t.clone()), None),
        Scope::Scout(id) => (None, Some(*id)),
        Scope::All => (None, None),
    };
    let scope_kind = input.scope.unwrap_or_else(|| {
        match base.scope {
            Scope::All => "all",
            Scope::Tag(_) => "tag",
            Scope::Scout(_) => "scout",
        }
        .to_owned()
    });
    let scope = match scope_kind.as_str() {
        "all" => Scope::All,
        "tag" => {
            let tag = input
                .tag
                .unwrap_or(base_tag)
                .map(|t| t.trim().to_lowercase())
                .unwrap_or_default();
            if tag.is_empty() || tag.contains(char::is_whitespace) || tag.chars().count() > 32 {
                return Err(ApiError::bad_request(
                    "Tag: bitte angeben, höchstens 32 Zeichen, keine Leerzeichen",
                ));
            }
            Scope::Tag(tag)
        }
        "scout" => match input.scout_id.unwrap_or(base_scout) {
            Some(id) => Scope::Scout(id),
            None => return Err(ApiError::bad_request("Scout: bitte auswählen")),
        },
        other => {
            return Err(ApiError::bad_request(format!(
                "scope: unbekannter Wert {other:?}"
            )));
        }
    };

    Ok(Rule {
        name,
        metric,
        mount,
        error_kind,
        comparison,
        threshold,
        duration_min,
        scope,
        severity: input.severity.unwrap_or(base.severity),
        enabled: input.enabled.unwrap_or(base.enabled),
        notify: input.notify.unwrap_or(base.notify),
        ..base
    })
}

/// Eine Regel für einen einzelnen Scout braucht einen existierenden Scout.
fn check_scout(s: &crate::store::Store, rule: &Rule) -> crate::store::Result<bool> {
    match rule.scope {
        Scope::Scout(id) => Ok(s.poll_target(id)?.is_some()),
        _ => Ok(true),
    }
}

async fn rule_view(state: &Shared, id: i64) -> Result<RuleView, ApiError> {
    let (rule, counts) = state
        .db
        .read(move |s| Ok((store::rule(&s.conn, id)?, store::active_counts(&s.conn)?)))
        .await?;
    let rule = rule.ok_or_else(|| not_found("Regel"))?;
    let active = counts.iter().find(|(r, _)| *r == id).map_or(0, |(_, n)| *n);
    Ok(RuleView::new(rule, active))
}

async fn list_rules(State(state): State<Shared>) -> Result<Json<Vec<RuleView>>, ApiError> {
    let (rules, counts) = state
        .db
        .read(|s| Ok((store::rules(&s.conn)?, store::active_counts(&s.conn)?)))
        .await?;
    let counts: HashMap<i64, i64> = counts.into_iter().collect();
    Ok(Json(
        rules
            .into_iter()
            .map(|r| {
                let active = counts.get(&r.id).copied().unwrap_or(0);
                RuleView::new(r, active)
            })
            .collect(),
    ))
}

async fn create_rule(
    State(state): State<Shared>,
    Json(input): Json<RuleInput>,
) -> Result<(StatusCode, Json<RuleView>), ApiError> {
    let rule = apply_rule(input, None)?;
    let now = now_ms();
    let id = state
        .db
        .write(move |s| {
            if !check_scout(s, &rule)? {
                return Ok(None);
            }
            store::insert_rule(&s.conn, &rule, now).map(Some)
        })
        .await?
        .ok_or_else(|| not_found("Scout"))?;
    log::info(format_args!("Alarmregel {id} angelegt"));
    Ok((StatusCode::CREATED, Json(rule_view(&state, id).await?)))
}

async fn update_rule(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(input): Json<RuleInput>,
) -> Result<Json<RuleView>, ApiError> {
    let base = state
        .db
        .read(move |s| store::rule(&s.conn, id))
        .await?
        .ok_or_else(|| not_found("Regel"))?;
    let rule = apply_rule(input, Some(base))?;
    let now = now_ms();
    let found = state
        .db
        .write(move |s| {
            if !check_scout(s, &rule)? {
                return Ok(None);
            }
            store::update_rule(&s.conn, &rule, now).map(Some)
        })
        .await?
        .ok_or_else(|| not_found("Scout"))?;
    if !found {
        return Err(not_found("Regel"));
    }
    Ok(Json(rule_view(&state, id).await?))
}

/// Laufende Alarme der Regel beendet die Auswertung im nächsten Durchlauf.
async fn delete_rule(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if state
        .db
        .write(move |s| store::delete_rule(&s.conn, id))
        .await?
    {
        log::info(format_args!("Alarmregel {id} gelöscht"));
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(not_found("Regel"))
    }
}

// ---------------------------------------------------------------------------------------------
// Kanäle

/// Ein Kanal ohne Geheimnisse: URL gekürzt, Token nur als „vorhanden“.
#[derive(Serialize)]
struct ChannelView {
    id: i64,
    name: String,
    kind: ChannelKind,
    url_masked: String,
    has_token: bool,
    enabled: bool,
    min_severity: Severity,
    created_ms: i64,
    last_ok_ms: Option<i64>,
    last_error: Option<String>,
    last_error_ms: Option<i64>,
}

impl From<Channel> for ChannelView {
    fn from(c: Channel) -> Self {
        ChannelView {
            id: c.id,
            name: c.name,
            kind: c.kind,
            url_masked: mask_url(&c.url),
            has_token: c.token.is_some(),
            enabled: c.enabled,
            min_severity: c.min_severity,
            created_ms: c.created_ms,
            last_ok_ms: c.last_ok_ms,
            last_error: c.last_error,
            last_error_ms: c.last_error_ms,
        }
    }
}

/// Anlegen: `name`, `kind`, `url` Pflicht. Ändern: fehlende Felder bleiben, `token: null`
/// entfernt das Token; `kind` lässt sich nicht ändern. Bei geänderter URL muss `token` mitkommen
/// (neu oder `null`), sonst ginge das gespeicherte Token an die neue URL.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ChannelInput {
    name: Option<String>,
    kind: Option<ChannelKind>,
    url: Option<String>,
    #[serde(default, deserialize_with = "present")]
    token: Option<Option<String>>,
    enabled: Option<bool>,
    min_severity: Option<Severity>,
}

fn normalize_token(token: Option<String>) -> Result<Option<String>, ApiError> {
    match token.map(|t| t.trim().to_owned()) {
        Some(t) if t.is_empty() => Ok(None),
        Some(t) if t.len() > 512 || t.chars().any(char::is_control) => {
            Err(ApiError::bad_request("Token: ungültig"))
        }
        t => Ok(t),
    }
}

/// Prüft URL und Token für die Art des Kanals (baut probehalber eine Testnachricht).
fn check_target(kind: ChannelKind, url: &str, token: Option<&str>) -> Result<(), ApiError> {
    build_request(kind, url, token, &test_message())
        .map(drop)
        .map_err(|e| ApiError::bad_request(format!("URL: {e}")))
}

fn apply_channel(input: ChannelInput, base: Option<Channel>) -> Result<Channel, ApiError> {
    let creating = base.is_none();
    let base = match base {
        Some(b) => b,
        None => Channel {
            id: 0,
            name: String::new(),
            kind: input
                .kind
                .ok_or_else(|| ApiError::bad_request("kind fehlt"))?,
            url: String::new(),
            token: None,
            enabled: true,
            min_severity: Severity::Warning,
            created_ms: 0,
            last_ok_ms: None,
            last_error: None,
            last_error_ms: None,
        },
    };
    if !creating && input.kind.is_some_and(|k| k != base.kind) {
        return Err(ApiError::bad_request(
            "Die Art eines Kanals lässt sich nicht ändern",
        ));
    }
    let name = input.name.unwrap_or(base.name).trim().to_owned();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(ApiError::bad_request(
            "Name: bitte angeben, höchstens 64 Zeichen",
        ));
    }
    let url = match input.url {
        Some(u) if !u.trim().is_empty() => u.trim().to_owned(),
        _ if !base.url.is_empty() => base.url.clone(),
        _ => return Err(ApiError::bad_request("URL: bitte angeben")),
    };
    if url.len() > 2048 {
        return Err(ApiError::bad_request("URL: zu lang"));
    }
    let token = match input.token {
        Some(t) => normalize_token(t)?,
        // Das gespeicherte Token gehört zur gespeicherten URL. Ginge es ungefragt an eine neue,
        // könnte jedes Konto es mit einer eigenen URL abgreifen (Test oder Ändern ohne Token).
        None if base.token.is_some() && url != base.url => {
            return Err(ApiError::bad_request(
                "Token: Bei geänderter URL das Token neu eingeben oder entfernen",
            ));
        }
        None => base.token,
    };
    check_target(base.kind, &url, token.as_deref())?;
    Ok(Channel {
        name,
        url,
        token,
        enabled: input.enabled.unwrap_or(base.enabled),
        min_severity: input.min_severity.unwrap_or(base.min_severity),
        ..base
    })
}

async fn list_channels(State(state): State<Shared>) -> Result<Json<Vec<ChannelView>>, ApiError> {
    let channels = state.db.read(|s| store::channels(&s.conn)).await?;
    Ok(Json(channels.into_iter().map(ChannelView::from).collect()))
}

async fn channel_view(state: &Shared, id: i64) -> Result<ChannelView, ApiError> {
    state
        .db
        .read(move |s| store::channel(&s.conn, id))
        .await?
        .map(ChannelView::from)
        .ok_or_else(|| not_found("Kanal"))
}

async fn create_channel(
    State(state): State<Shared>,
    Json(input): Json<ChannelInput>,
) -> Result<(StatusCode, Json<ChannelView>), ApiError> {
    let channel = apply_channel(input, None)?;
    let now = now_ms();
    let id = state
        .db
        .write(move |s| store::insert_channel(&s.conn, &channel, now))
        .await?;
    log::info(format_args!("Benachrichtigungskanal {id} angelegt"));
    Ok((StatusCode::CREATED, Json(channel_view(&state, id).await?)))
}

async fn update_channel(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(input): Json<ChannelInput>,
) -> Result<Json<ChannelView>, ApiError> {
    let base = state
        .db
        .read(move |s| store::channel(&s.conn, id))
        .await?
        .ok_or_else(|| not_found("Kanal"))?;
    let channel = apply_channel(input, Some(base))?;
    if !state
        .db
        .write(move |s| store::update_channel(&s.conn, &channel))
        .await?
    {
        return Err(not_found("Kanal"));
    }
    Ok(Json(channel_view(&state, id).await?))
}

async fn delete_channel(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if state
        .db
        .write(move |s| store::delete_channel(&s.conn, id))
        .await?
    {
        log::info(format_args!("Benachrichtigungskanal {id} gelöscht"));
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(not_found("Kanal"))
    }
}

/// Testnachricht an einen gespeicherten Kanal (`id`) und/oder an Werte aus dem Formular, die noch
/// nicht gespeichert sind. Eine fehlende URL kommt vom gespeicherten Kanal, ein fehlendes Token
/// nur, wenn die URL gleich bleibt.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TestInput {
    id: Option<i64>,
    kind: Option<ChannelKind>,
    url: Option<String>,
    #[serde(default, deserialize_with = "present")]
    token: Option<Option<String>>,
}

/// Ziel der Testnachricht; es gelten dieselben Regeln wie beim Ändern (Token nur an die
/// gespeicherte URL).
fn test_target(input: TestInput, base: Option<Channel>) -> Result<Channel, ApiError> {
    apply_channel(
        ChannelInput {
            name: Some("Test".into()),
            kind: input.kind,
            url: input.url,
            token: input.token,
            ..ChannelInput::default()
        },
        base,
    )
}

async fn test_channel(
    State(state): State<Shared>,
    Json(input): Json<TestInput>,
) -> Result<StatusCode, ApiError> {
    let base = match input.id {
        Some(id) => Some(
            state
                .db
                .read(move |s| store::channel(&s.conn, id))
                .await?
                .ok_or_else(|| not_found("Kanal"))?,
        ),
        None => None,
    };
    let channel = test_target(input, base)?;
    state
        .alerts
        .notifier
        .test(channel.kind, &channel.url, channel.token.as_deref())
        .await
        .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, format!("Nicht zugestellt: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(json: &str) -> RuleInput {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn rule_validation() {
        let rule = apply_rule(
            input(
                r#"{"name": " CPU ", "metric": "cpu", "threshold": 80, "duration_min": 5,
                    "mount": "/x", "scope": "tag", "tag": " Prod "}"#,
            ),
            None,
        )
        .ok()
        .unwrap();
        assert_eq!(rule.name, "CPU");
        assert_eq!(rule.mount, None, "Mount nur bei Disk");
        assert_eq!(rule.scope, Scope::Tag("prod".into()));
        assert!(rule.enabled && rule.notify);

        for bad in [
            r#"{"name": "x", "threshold": 5}"#,
            r#"{"name": "", "metric": "cpu", "threshold": 5}"#,
            r#"{"name": "x", "metric": "cpu"}"#,
            r#"{"name": "x", "metric": "mem", "threshold": 120}"#,
            r#"{"name": "x", "metric": "load", "threshold": 0}"#,
            r#"{"name": "x", "metric": "offline", "duration_min": 0}"#,
            r#"{"name": "x", "metric": "cpu", "threshold": 5, "duration_min": 5000}"#,
            r#"{"name": "x", "metric": "cpu", "threshold": 5, "scope": "tag"}"#,
            r#"{"name": "x", "metric": "cpu", "threshold": 5, "scope": "scout"}"#,
        ] {
            assert!(apply_rule(input(bad), None).is_err(), "{bad}");
        }
        assert!(serde_json::from_str::<RuleInput>(r#"{"bogus": 1}"#).is_err());

        let offline = apply_rule(
            input(r#"{"name": "o", "metric": "offline", "duration_min": 5, "threshold": 7}"#),
            None,
        )
        .ok()
        .unwrap();
        assert_eq!(offline.threshold, 0.0);
        let error = apply_rule(input(r#"{"name": "e", "metric": "error"}"#), None)
            .ok()
            .unwrap();
        assert_eq!(error.error_kind, Some(ErrorKind::Any));
    }

    #[test]
    fn rule_patch_keeps_fields() {
        let base = apply_rule(
            input(
                r#"{"name": "d", "metric": "disk", "threshold": 90, "mount": "/var",
                    "scope": "scout", "scout_id": 3}"#,
            ),
            None,
        )
        .ok()
        .unwrap();
        let patched = apply_rule(input(r#"{"enabled": false}"#), Some(base.clone()))
            .ok()
            .unwrap();
        assert_eq!(patched.mount.as_deref(), Some("/var"));
        assert_eq!(patched.scope, Scope::Scout(3));
        assert!(!patched.enabled);
        let all_mounts = apply_rule(input(r#"{"mount": null, "scope": "all"}"#), Some(base))
            .ok()
            .unwrap();
        assert_eq!((all_mounts.mount, all_mounts.scope), (None, Scope::All));
    }

    #[test]
    fn channel_validation_and_masking() {
        let c: ChannelInput = serde_json::from_str(
            r#"{"name": "Discord", "kind": "discord",
                "url": "https://discord.com/api/webhooks/123/secret-token-abcd"}"#,
        )
        .unwrap();
        let channel = apply_channel(c, None).ok().unwrap();
        let view = ChannelView::from(Channel {
            token: Some("t".into()),
            ..channel.clone()
        });
        assert_eq!(view.url_masked, "https://discord.com/…abcd");
        assert!(view.has_token);
        let json = serde_json::to_string(&view).unwrap();
        assert!(
            !json.contains("secret") && !json.contains("\"t\""),
            "{json}"
        );

        // Ändern ohne URL behält sie; die Art bleibt fest.
        let patch: ChannelInput = serde_json::from_str(r#"{"name": "neu"}"#).unwrap();
        let patched = apply_channel(patch, Some(channel.clone())).ok().unwrap();
        assert_eq!(patched.url, channel.url);
        let patch: ChannelInput = serde_json::from_str(r#"{"kind": "slack"}"#).unwrap();
        assert!(apply_channel(patch, Some(channel)).is_err());

        for bad in [
            r#"{"name": "x", "kind": "webhook", "url": "ftp://host/x"}"#,
            r#"{"name": "x", "kind": "webhook", "url": "https://user:pw@host/x"}"#,
            r#"{"name": "x", "kind": "ntfy", "url": "https://ntfy.sh/"}"#,
            r#"{"name": "x", "kind": "gotify", "url": "https://gotify.example"}"#,
            r#"{"name": "x", "url": "https://host/x"}"#,
        ] {
            let c: ChannelInput = serde_json::from_str(bad).unwrap();
            assert!(apply_channel(c, None).is_err(), "{bad}");
        }
    }

    async fn rejected(result: Result<Channel, ApiError>) -> (StatusCode, String) {
        use axum::response::IntoResponse;
        use http_body_util::BodyExt;
        let Err(e) = result else { panic!("angenommen") };
        let response = e.into_response();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        (status, json["error"].as_str().unwrap().to_owned())
    }

    #[tokio::test]
    async fn stored_token_only_for_stored_url() {
        let stored = Channel {
            id: 1,
            token: Some("geheim".into()),
            ..apply_channel(
                serde_json::from_str(
                    r#"{"name": "Hook", "kind": "webhook", "url": "https://h.example/hook"}"#,
                )
                .unwrap(),
                None,
            )
            .ok()
            .unwrap()
        };
        let patch =
            |json: &str| apply_channel(serde_json::from_str(json).unwrap(), Some(stored.clone()));
        let test =
            |json: &str| test_target(serde_json::from_str(json).unwrap(), Some(stored.clone()));

        // Fremde URL ohne Token: abgelehnt, beim Ändern wie beim Testen.
        for result in [
            patch(r#"{"url": "https://evil.example/x"}"#),
            test(r#"{"id": 1, "url": "https://evil.example/x"}"#),
            patch(r#"{"url": "https://h.example/hook/anders"}"#),
        ] {
            let (status, message) = rejected(result).await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(
                message,
                "Token: Bei geänderter URL das Token neu eingeben oder entfernen"
            );
        }

        // Neues Token oder ausdrücklich keins: erlaubt, das alte geht nicht mit.
        let c = patch(r#"{"url": "https://neu.example/x", "token": "neu"}"#)
            .ok()
            .unwrap();
        assert_eq!(c.token.as_deref(), Some("neu"));
        let c = test(r#"{"id": 1, "url": "https://neu.example/x", "token": null}"#)
            .ok()
            .unwrap();
        assert_eq!((c.url.as_str(), c.token), ("https://neu.example/x", None));

        // Gleiche URL (auch mit Leerraum) oder keine: das gespeicherte Token bleibt.
        for result in [
            patch(r#"{"name": "neu"}"#),
            patch(r#"{"url": " https://h.example/hook "}"#),
            test(r#"{"id": 1}"#),
            test(r#"{"id": 1, "url": ""}"#),
        ] {
            let c = result.ok().unwrap();
            assert_eq!(
                (c.url.as_str(), c.token.as_deref()),
                ("https://h.example/hook", Some("geheim"))
            );
        }
    }
}
