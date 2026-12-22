//! Login für Web-UI und REST-API: Konten mit argon2id-Passwörtern, Sitzungen per Cookie.
//!
//! - Das Sitzungs-Token (32 Zufallsbytes) steht nur im Cookie; die Datenbank kennt nur seinen
//!   SHA-256. Cookie: `HttpOnly`, `SameSite=Strict`, `Secure` mit eingebautem HTTPS oder hinter
//!   einem HTTPS-Proxy.
//! - Sitzungen laufen nach [`SESSION_IDLE_MS`] ohne Aktivität ab und verlängern sich bei Nutzung.
//! - Ändernde Anfragen müssen von derselben Origin kommen ([`same_origin`], gegen CSRF).
//! - Fehlversuche (Login, Einrichtung, Passwortwechsel) sind je IP begrenzt ([`Limiter`]).
//! - Ohne Konto zeigt die Web-UI die Einrichtung; sie verlangt einen Einrichtungscode, den
//!   nur das Log des Basecamps zeigt. Wer die Web-UI zuerst erreicht, übernimmt sie so nicht.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::{COOKIE, HOST, ORIGIN, SET_COOKIE, USER_AGENT};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::api::{ApiError, ApiState};
use crate::store::SessionClient;
use crate::{log, now_ms};

pub const COOKIE_NAME: &str = "fy_session";
/// Sitzungen enden nach 30 Tagen ohne Aktivität.
pub const SESSION_IDLE_MS: i64 = 30 * 86_400_000;
/// Ablauf höchstens einmal pro Stunde verlängern statt bei jeder Anfrage zu schreiben.
const TOUCH_AFTER_MS: i64 = 3_600_000;

pub const MIN_PASSWORD_CHARS: usize = 8;
const MAX_PASSWORD_BYTES: usize = 1024;
const MAX_USERNAME_CHARS: usize = 64;
/// Gespeicherter User-Agent einer Sitzung, nur zur Anzeige.
const MAX_USER_AGENT_BYTES: usize = 512;

/// Fehlversuche je IP (IPv6: je /64) und Zeitfenster.
pub(crate) const MAX_FAILURES: u32 = 10;
const FAILURE_WINDOW: Duration = Duration::from_secs(15 * 60);
/// argon2id braucht ~19 MiB je Berechnung; mehr parallel lohnt nicht und kostet RAM.
const PARALLEL_HASHES: usize = 2;

/// Ohne Verwechslungsgefahr (kein 0/O, 1/I); 32 Zeichen → jedes Byte modulo 32 ist gleichverteilt.
const CODE_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

type Shared = Arc<ApiState>;

pub struct Auth {
    rng: SystemRandom,
    setup_code: Mutex<Option<String>>,
    limiter: Mutex<Limiter>,
    hashing: Semaphore,
    /// Wird bei unbekanntem Benutzernamen geprüft, damit die Antwortzeit nichts verrät.
    dummy_hash: String,
    /// Eingebautes HTTPS: Cookies immer `Secure`, unabhängig von `X-Forwarded-Proto`.
    native_tls: bool,
}

impl Auth {
    pub fn new() -> Result<Auth, String> {
        Ok(Auth {
            rng: SystemRandom::new(),
            setup_code: Mutex::new(None),
            limiter: Mutex::new(Limiter::default()),
            hashing: Semaphore::new(PARALLEL_HASHES),
            dummy_hash: hash_password("fymonitoring-dummy")?,
            native_tls: false,
        })
    }

    /// Das Basecamp spricht selbst HTTPS (`tls_cert`/`tls_self_signed`).
    pub fn with_native_tls(mut self, native_tls: bool) -> Self {
        self.native_tls = native_tls;
        self
    }

    /// Läuft die Verbindung zum Browser über HTTPS – eingebaut oder per Proxy?
    fn is_https(&self, headers: &HeaderMap) -> bool {
        self.native_tls || is_https(headers)
    }

    /// Der Einrichtungscode; beim ersten Bedarf erzeugt und ins Log geschrieben.
    pub fn setup_code(&self) -> String {
        let mut code = self.setup_code.lock().unwrap_or_else(|e| e.into_inner());
        code.get_or_insert_with(|| {
            let mut bytes = [0u8; 8];
            self.rng.fill(&mut bytes).expect("Zufallsquelle");
            let chars: String = bytes
                .iter()
                .map(|b| char::from(CODE_ALPHABET[usize::from(b % 32)]))
                .collect();
            let code = format!("{}-{}", &chars[..4], &chars[4..]);
            log::info(format_args!(
                "Noch kein Konto eingerichtet. Einrichtungscode für die Web-UI: {code} \
                 (alternativ auf dem Server: fybasecamp user add <name>)"
            ));
            code
        })
        .clone()
    }

    /// Vergleicht über die Hashes, damit die Laufzeit nichts über den Code verrät.
    fn check_setup_code(&self, input: &str) -> bool {
        let normalize = |s: &str| {
            s.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_uppercase())
                .collect::<String>()
        };
        let expected = normalize(&self.setup_code());
        sha256_hex(normalize(input).as_bytes()) == sha256_hex(expected.as_bytes())
    }

    fn clear_setup_code(&self) {
        *self.setup_code.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Neues Sitzungs-Token und sein Hash für die Datenbank.
    fn new_token(&self) -> (String, String) {
        let mut bytes = [0u8; 32];
        self.rng.fill(&mut bytes).expect("Zufallsquelle");
        let token = hex(&bytes);
        let hash = sha256_hex(token.as_bytes());
        (token, hash)
    }

    pub(crate) async fn hash(&self, password: String) -> Result<String, ApiError> {
        let _permit = self.hashing.acquire().await.expect("Semaphore offen");
        tokio::task::spawn_blocking(move || hash_password(&password))
            .await
            .expect("Hash-Task abgebrochen")
            .map_err(|e| {
                log::error(format_args!("Passwort-Hash fehlgeschlagen: {e}"));
                ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "interner Fehler")
            })
    }

    /// Prüft das Passwort; ohne Hash (unbekanntes Konto) gegen einen Dummy, mit gleicher Laufzeit.
    async fn verify(&self, hash: Option<String>, password: String) -> bool {
        let _permit = self.hashing.acquire().await.expect("Semaphore offen");
        let known = hash.is_some();
        let hash = hash.unwrap_or_else(|| self.dummy_hash.clone());
        let ok = tokio::task::spawn_blocking(move || verify_password(&hash, &password))
            .await
            .unwrap_or(false);
        ok && known
    }

    fn limited(&self, ip: IpAddr) -> Result<(), ApiError> {
        let mut limiter = self.limiter.lock().unwrap_or_else(|e| e.into_inner());
        match limiter.check(ip, Instant::now()) {
            Ok(()) => Ok(()),
            Err(wait) => Err(ApiError::too_many_requests(wait)),
        }
    }

    fn failed(&self, ip: IpAddr) {
        let mut limiter = self.limiter.lock().unwrap_or_else(|e| e.into_inner());
        limiter.fail(ip, Instant::now());
    }

    fn succeeded(&self, ip: IpAddr) {
        let mut limiter = self.limiter.lock().unwrap_or_else(|e| e.into_inner());
        limiter.succeed(ip);
    }
}

pub fn hash_password(password: &str) -> Result<String, String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

pub fn verify_password(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|parsed| {
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
}

/// Benutzername: getrimmt, 1–64 Zeichen, keine Leer- oder Steuerzeichen.
pub fn normalize_username(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    let count = name.chars().count();
    if count == 0
        || count > MAX_USERNAME_CHARS
        || name.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!(
            "Benutzername: 1–{MAX_USERNAME_CHARS} Zeichen, keine Leerzeichen"
        ));
    }
    Ok(name.to_owned())
}

pub fn validate_password(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(format!("Passwort: mindestens {MIN_PASSWORD_CHARS} Zeichen"));
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return Err(format!("Passwort: höchstens {MAX_PASSWORD_BYTES} Bytes"));
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256_hex(data: &[u8]) -> String {
    hex(digest(&SHA256, data).as_ref())
}

/// Begrenzt Fehlversuche je Client. Feste Fenster ab dem ersten Fehlversuch; ein Erfolg setzt
/// den Zähler zurück. Hinter einem Reverse-Proxy teilen sich alle Clients dessen Adresse.
#[derive(Default)]
struct Limiter {
    entries: HashMap<IpAddr, (u32, Instant)>,
}

impl Limiter {
    /// IPv6-Clients bekommen meist ein ganzes /64 – sonst wäre das Limit leicht zu umgehen.
    fn key(ip: IpAddr) -> IpAddr {
        match ip {
            IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
                Some(v4) => IpAddr::V4(v4),
                None => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & !(u64::MAX as u128))),
            },
            v4 => v4,
        }
    }

    fn check(&mut self, ip: IpAddr, now: Instant) -> Result<(), Duration> {
        let key = Self::key(ip);
        match self.entries.get(&key) {
            Some(&(_, since)) if now.duration_since(since) >= FAILURE_WINDOW => {
                self.entries.remove(&key);
                Ok(())
            }
            Some(&(failures, since)) if failures >= MAX_FAILURES => {
                Err(FAILURE_WINDOW - now.duration_since(since))
            }
            _ => Ok(()),
        }
    }

    fn fail(&mut self, ip: IpAddr, now: Instant) {
        if self.entries.len() >= 10_000 {
            self.entries
                .retain(|_, (_, since)| now.duration_since(*since) < FAILURE_WINDOW);
        }
        let entry = self.entries.entry(Self::key(ip)).or_insert((0, now));
        if now.duration_since(entry.1) >= FAILURE_WINDOW {
            *entry = (0, now);
        }
        entry.0 += 1;
    }

    fn succeed(&mut self, ip: IpAddr) {
        self.entries.remove(&Self::key(ip));
    }
}

// ---------------------------------------------------------------------------------------------
// Cookies und Middleware

fn read_cookie(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE_NAME)
        .map(|(_, value)| value)
        .filter(|value| !value.is_empty())
}

/// Läuft die Verbindung zum Browser über HTTPS (Reverse-Proxy setzt `X-Forwarded-Proto`)?
/// Ein gefälschter Header macht das Cookie nur `Secure` – und damit über HTTP unbrauchbar.
pub(crate) fn is_https(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .is_some_and(|proto| proto.trim().eq_ignore_ascii_case("https"))
}

fn session_cookie(token: &str, secure: bool) -> HeaderValue {
    let max_age = SESSION_IDLE_MS / 1000;
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
    ))
    .expect("Token ist hex")
}

pub(crate) fn clear_cookie(secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{secure}"
    ))
    .expect("fester Text")
}

/// Die angemeldete Sitzung; von [`require_session`] in die Request-Extensions gelegt.
#[derive(Clone)]
pub struct CurrentSession {
    pub user_id: i64,
    pub name: String,
    pub(crate) token_hash: String,
}

/// Lässt nur Anfragen mit gültiger Sitzung durch und verlängert diese bei Bedarf.
pub async fn require_session(
    State(state): State<Shared>,
    mut req: Request,
    next: Next,
) -> Response {
    let Some(token) = read_cookie(req.headers()).map(str::to_owned) else {
        return unauthorized();
    };
    let token_hash = sha256_hex(token.as_bytes());
    let now = now_ms();
    let lookup = token_hash.clone();
    let session = match state.db.read(move |s| s.session(&lookup, now)).await {
        Ok(Some(session)) => session,
        Ok(None) => return unauthorized(),
        Err(e) => return ApiError::from(e).into_response(),
    };

    let refresh = now - session.last_seen_ms >= TOUCH_AFTER_MS;
    if refresh {
        let hash = token_hash.clone();
        if let Err(e) = state
            .db
            .write(move |s| s.touch_session(&hash, now, now + SESSION_IDLE_MS))
            .await
        {
            log::error(format_args!("Sitzung verlängern fehlgeschlagen: {e}"));
        }
    }
    let secure = state.auth.is_https(req.headers());
    req.extensions_mut().insert(CurrentSession {
        user_id: session.user_id,
        name: session.name,
        token_hash,
    });
    let mut response = next.run(req).await;
    if refresh {
        response
            .headers_mut()
            .append(SET_COOKIE, session_cookie(&token, secure));
    }
    response
}

fn unauthorized() -> Response {
    ApiError::new(StatusCode::UNAUTHORIZED, "nicht angemeldet").into_response()
}

/// CSRF-Schutz: ändernde Anfragen nur von derselben Origin. Browser senden `Sec-Fetch-Site`;
/// ältere nur `Origin`. Ohne beide (curl, Skripte) gibt es auch kein Browser-Cookie zu missbrauchen.
pub async fn same_origin(req: Request, next: Next) -> Response {
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !safe && !is_same_origin(req.headers()) {
        return ApiError::new(StatusCode::FORBIDDEN, "Anfrage von fremder Seite abgelehnt")
            .into_response();
    }
    next.run(req).await
}

fn is_same_origin(headers: &HeaderMap) -> bool {
    if let Some(site) = headers.get("sec-fetch-site") {
        return matches!(site.as_bytes(), b"same-origin" | b"none");
    }
    match (headers.get(ORIGIN), headers.get(HOST)) {
        (None, _) => true,
        (Some(origin), Some(host)) => origin
            .to_str()
            .ok()
            .and_then(|o| o.split_once("://"))
            .is_some_and(|(_, authority)| authority.as_bytes() == host.as_bytes()),
        (Some(_), None) => false,
    }
}

/// Adresse des Browsers für die Sitzungsliste. Hinter einem Reverse-Proxy auf demselben Host
/// (Verbindung von Loopback) zählt der letzte Eintrag von `X-Forwarded-For` – den hat der Proxy
/// selbst angehängt. Nur zur Anzeige; das Limit für Fehlversuche nutzt weiter die Verbindung.
fn client_ip(peer: IpAddr, headers: &HeaderMap) -> IpAddr {
    if !peer.is_loopback() {
        return peer;
    }
    headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .last()
        .and_then(|ip| ip.trim().parse().ok())
        .unwrap_or(peer)
}

fn session_client(peer: IpAddr, headers: &HeaderMap) -> SessionClient {
    let user_agent = headers
        .get(USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|ua| !ua.is_empty())
        .map(|ua| {
            let mut end = ua.len().min(MAX_USER_AGENT_BYTES);
            while !ua.is_char_boundary(end) {
                end -= 1;
            }
            ua[..end].to_owned()
        });
    SessionClient {
        user_agent,
        ip: Some(client_ip(peer, headers).to_string()),
    }
}

/// Bestätigt eine Aktion mit dem Passwort des angemeldeten Kontos (Passwortwechsel, Konten
/// anlegen, fremde Passwörter setzen). Fehlversuche zählen wie beim Login; 403 statt 401, weil
/// die Sitzung selbst gültig bleibt und die Web-UI nicht abmelden soll.
pub(crate) async fn confirm_password(
    state: &ApiState,
    ip: IpAddr,
    user_id: i64,
    password: String,
) -> Result<(), ApiError> {
    state.auth.limited(ip)?;
    let user = state.db.read(move |s| s.user_by_id(user_id)).await?;
    let hash = user.map(|u| u.password_hash);
    if password.len() > MAX_PASSWORD_BYTES || !state.auth.verify(hash, password).await {
        state.auth.failed(ip);
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Aktuelles Passwort falsch",
        ));
    }
    state.auth.succeeded(ip);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Endpunkte

#[derive(Serialize)]
pub struct SessionInfo {
    user: Option<UserInfo>,
    /// Noch kein Konto: die Web-UI zeigt die Einrichtung.
    setup_required: bool,
}

#[derive(Serialize)]
struct UserInfo {
    name: String,
}

/// `GET /api/v1/auth/session` – ohne Login abrufbar; sagt, ob und als wer man angemeldet ist.
pub async fn session_info(
    State(state): State<Shared>,
    headers: HeaderMap,
) -> Result<Json<SessionInfo>, ApiError> {
    let now = now_ms();
    let user = match read_cookie(&headers) {
        Some(token) => {
            let hash = sha256_hex(token.as_bytes());
            state.db.read(move |s| s.session(&hash, now)).await?
        }
        None => None,
    };
    let setup_required = user.is_none() && state.db.read(|s| s.user_count()).await? == 0;
    if setup_required {
        state.auth.setup_code();
    }
    Ok(Json(SessionInfo {
        user: user.map(|u| UserInfo { name: u.name }),
        setup_required,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Login {
    username: String,
    password: String,
}

/// `POST /api/v1/auth/login`
pub async fn login(
    State(state): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Login>,
) -> Result<Response, ApiError> {
    let ip = peer.ip();
    state.auth.limited(ip)?;
    let name = body.username.trim().to_owned();
    let user = if name.is_empty() || name.chars().count() > MAX_USERNAME_CHARS {
        None
    } else {
        let lookup = name.clone();
        state.db.read(move |s| s.user_by_name(&lookup)).await?
    };
    let hash = user.as_ref().map(|u| u.password_hash.clone());
    let password = body.password;
    let ok = password.len() <= MAX_PASSWORD_BYTES && state.auth.verify(hash, password).await;
    let Some(user) = user.filter(|_| ok) else {
        state.auth.failed(ip);
        log::warn(format_args!(
            "Anmeldung als {name:?} von {ip} fehlgeschlagen"
        ));
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "Benutzername oder Passwort falsch",
        ));
    };
    state.auth.succeeded(ip);
    log::info(format_args!("{} hat sich von {ip} angemeldet", user.name));
    start_session(&state, user.id, user.name, ip, &headers).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    code: String,
    username: String,
    password: String,
}

/// `POST /api/v1/auth/setup` – legt das erste Konto an (nur solange es keines gibt).
pub async fn setup(
    State(state): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Setup>,
) -> Result<Response, ApiError> {
    let ip = peer.ip();
    state.auth.limited(ip)?;
    let already = || {
        ApiError::new(
            StatusCode::CONFLICT,
            "Das Basecamp ist bereits eingerichtet",
        )
    };
    if state.db.read(|s| s.user_count()).await? > 0 {
        return Err(already());
    }
    if !state.auth.check_setup_code(&body.code) {
        state.auth.failed(ip);
        log::warn(format_args!(
            "Einrichtung von {ip}: falscher Einrichtungscode"
        ));
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Einrichtungscode falsch – er steht im Log des Basecamps",
        ));
    }
    let name = normalize_username(&body.username).map_err(ApiError::bad_request)?;
    validate_password(&body.password).map_err(ApiError::bad_request)?;
    let hash = state.auth.hash(body.password).await?;
    let created = name.clone();
    let Some(id) = state
        .db
        .write(move |s| s.create_first_user(&created, &hash, now_ms()))
        .await?
    else {
        return Err(already());
    };
    state.auth.clear_setup_code();
    state.auth.succeeded(ip);
    log::info(format_args!(
        "Konto {name} über die Web-UI eingerichtet (von {ip})"
    ));
    start_session(&state, id, name, ip, &headers).await
}

async fn start_session(
    state: &ApiState,
    user_id: i64,
    name: String,
    peer: IpAddr,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    let (token, hash) = state.auth.new_token();
    let now = now_ms();
    let client = session_client(peer, headers);
    state
        .db
        .write(move |s| s.create_session(&hash, user_id, now, now + SESSION_IDLE_MS, &client))
        .await?;
    let body = SessionInfo {
        user: Some(UserInfo { name }),
        setup_required: false,
    };
    Ok((
        [(
            SET_COOKIE,
            session_cookie(&token, state.auth.is_https(headers)),
        )],
        Json(body),
    )
        .into_response())
}

/// `POST /api/v1/auth/logout` – beendet die Sitzung; auch ohne gültige Sitzung erfolgreich.
pub async fn logout(State(state): State<Shared>, headers: HeaderMap) -> Result<Response, ApiError> {
    if let Some(token) = read_cookie(&headers) {
        let hash = sha256_hex(token.as_bytes());
        state.db.write(move |s| s.delete_session(&hash)).await?;
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(SET_COOKIE, clear_cookie(state.auth.is_https(&headers)))],
    )
        .into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasswordChange {
    current: String,
    new: String,
}

/// `POST /api/v1/auth/password` – neues Passwort; meldet alle anderen Sitzungen des Kontos ab.
pub async fn change_password(
    State(state): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Extension(session): Extension<CurrentSession>,
    Json(body): Json<PasswordChange>,
) -> Result<StatusCode, ApiError> {
    let user_id = session.user_id;
    confirm_password(&state, peer.ip(), user_id, body.current).await?;
    validate_password(&body.new).map_err(ApiError::bad_request)?;
    let hash = state.auth.hash(body.new).await?;
    let keep = session.token_hash;
    state
        .db
        .write(move |s| s.set_password(user_id, &hash, Some(&keep), now_ms()))
        .await?;
    log::info(format_args!("{} hat das Passwort geändert", session.name));
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_hash_roundtrip() {
        let hash = hash_password("richtig-geheim").unwrap();
        assert!(hash.starts_with("$argon2id$"), "{hash}");
        assert!(verify_password(&hash, "richtig-geheim"));
        assert!(!verify_password(&hash, "falsch"));
        assert!(!verify_password("kein-hash", "richtig-geheim"));
    }

    #[test]
    fn usernames_and_passwords() {
        assert_eq!(normalize_username("  admin ").unwrap(), "admin");
        assert_eq!(normalize_username("jörg.m@ops").unwrap(), "jörg.m@ops");
        for bad in ["", "  ", "two words", "tab\tname", &"x".repeat(65)] {
            assert!(normalize_username(bad).is_err(), "{bad:?}");
        }
        assert!(validate_password("1234567").is_err());
        assert!(validate_password("12345678").is_ok());
        assert!(
            validate_password("ääääääää").is_ok(),
            "Zeichen, nicht Bytes"
        );
        assert!(validate_password(&"x".repeat(1025)).is_err());
    }

    #[test]
    fn reads_session_cookie() {
        let mut headers = HeaderMap::new();
        assert_eq!(read_cookie(&headers), None);
        headers.append(
            COOKIE,
            HeaderValue::from_static("theme=dark; fy_session=abc"),
        );
        assert_eq!(read_cookie(&headers), Some("abc"));
        headers.clear();
        headers.append(COOKIE, HeaderValue::from_static("a=1"));
        headers.append(COOKIE, HeaderValue::from_static("fy_session=xyz; b=2"));
        assert_eq!(read_cookie(&headers), Some("xyz"));
        headers.clear();
        headers.append(COOKIE, HeaderValue::from_static("fy_session="));
        assert_eq!(read_cookie(&headers), None);
    }

    #[test]
    fn cookie_flags() {
        let c = session_cookie("ab12", false);
        let c = c.to_str().unwrap();
        assert!(c.contains("HttpOnly") && c.contains("SameSite=Strict") && !c.contains("Secure"));
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        assert!(is_https(&headers));
        assert!(
            session_cookie("ab12", true)
                .to_str()
                .unwrap()
                .ends_with("; Secure")
        );
    }

    #[test]
    fn native_tls_always_secure() {
        let auth = Auth::new().unwrap();
        assert!(!auth.is_https(&HeaderMap::new()));
        let auth = auth.with_native_tls(true);
        assert!(auth.is_https(&HeaderMap::new()));
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-proto", HeaderValue::from_static("http"));
        assert!(auth.is_https(&headers), "Header ändert nichts");
    }

    #[test]
    fn same_origin_check() {
        let check = |pairs: &[(&'static str, &'static str)]| {
            let mut h = HeaderMap::new();
            for (k, v) in pairs {
                h.insert(*k, HeaderValue::from_static(v));
            }
            is_same_origin(&h)
        };
        assert!(check(&[]), "curl ohne Origin");
        assert!(check(&[("sec-fetch-site", "same-origin")]));
        assert!(!check(&[("sec-fetch-site", "cross-site")]));
        assert!(
            !check(&[("sec-fetch-site", "same-site")]),
            "Subdomains zählen nicht"
        );
        assert!(check(&[
            ("origin", "https://bc.example:8443"),
            ("host", "bc.example:8443")
        ]));
        assert!(!check(&[
            ("origin", "https://evil.example"),
            ("host", "bc.example")
        ]));
        assert!(!check(&[("origin", "null"), ("host", "bc.example")]));
    }

    #[test]
    fn limiter_blocks_and_recovers() {
        let mut limiter = Limiter::default();
        let ip: IpAddr = "10.0.0.1".parse().unwrap();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES {
            assert!(limiter.check(ip, t0).is_ok());
            limiter.fail(ip, t0);
        }
        assert!(limiter.check(ip, t0).is_err());
        assert!(limiter.check("10.0.0.2".parse().unwrap(), t0).is_ok());
        assert!(
            limiter.check(ip, t0 + FAILURE_WINDOW).is_ok(),
            "Fenster vorbei"
        );

        // IPv6: gleiches /64 teilt sich den Zähler; IPv4-mapped zählt als IPv4.
        let a: IpAddr = "2001:db8::1".parse().unwrap();
        let b: IpAddr = "2001:db8::ffff:2".parse().unwrap();
        assert_eq!(Limiter::key(a), Limiter::key(b));
        let mapped: IpAddr = "::ffff:10.0.0.1".parse().unwrap();
        assert_eq!(Limiter::key(mapped), ip);

        limiter.fail(ip, t0 + FAILURE_WINDOW);
        limiter.succeed(ip);
        assert!(limiter.entries.is_empty());
    }

    #[test]
    fn setup_code_format_and_check() {
        let auth = Auth::new().unwrap();
        let code = auth.setup_code();
        assert_eq!(code.len(), 9);
        assert_eq!(&code[4..5], "-");
        assert_eq!(auth.setup_code(), code, "bleibt bis zur Einrichtung gleich");
        assert!(auth.check_setup_code(&code));
        assert!(auth.check_setup_code(&format!(" {} ", code.to_lowercase().replace('-', ""))));
        assert!(!auth.check_setup_code("AAAA-AAAA"));
        auth.clear_setup_code();
        assert_ne!(auth.setup_code(), code, "neuer Code nach dem Zurücksetzen");
    }

    #[test]
    fn session_client_info() {
        let direct: IpAddr = "203.0.113.7".parse().unwrap();
        let local: IpAddr = "127.0.0.1".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("1.1.1.1, 198.51.100.4"),
        );
        assert_eq!(
            client_ip(direct, &headers),
            direct,
            "ohne Proxy zählt die Verbindung"
        );
        assert_eq!(
            client_ip(local, &headers),
            "198.51.100.4".parse::<IpAddr>().unwrap(),
            "vom Proxy angehängt"
        );
        headers.insert("x-forwarded-for", HeaderValue::from_static("kaputt"));
        assert_eq!(client_ip(local, &headers), local);

        headers.insert(USER_AGENT, HeaderValue::from_str(&"x".repeat(600)).unwrap());
        let client = session_client(direct, &headers);
        assert_eq!(client.user_agent.unwrap().len(), MAX_USER_AGENT_BYTES);
        assert_eq!(client.ip.as_deref(), Some("203.0.113.7"));
        assert_eq!(session_client(direct, &HeaderMap::new()).user_agent, None);
    }
}
