//! HTTPS-API für Basecamps. TLS 1.3 mit Client-Zertifikat (mTLS): Der Handshake
//! akzeptiert jedes Client-Zertifikat, dessen Schlüssel der Client besitzt; erst die
//! Anwendung prüft den Fingerprint gegen die vertrauten Basecamps (Pinning statt CA).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{FromRequestParts, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use fy_protocol::api::{self, AckRequest, SamplesQuery, UpdateAccepted};
use fy_protocol::{Fingerprint, PROTOCOL_VERSION, Scope, ScoutInfo};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use rustls::client::danger::HandshakeSignatureValid;
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, ServerConfig, SignatureScheme};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio_rustls::TlsAcceptor;

use crate::store::Store;
use crate::update::Updater;
use crate::{BUILD, TARGET, log, now_ms};
use fy_tls::{Identity, fingerprint_of};

/// Gleichzeitige Verbindungen; begrenzt den Speicherbedarf.
const MAX_CONNECTIONS: usize = 16;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);

/// Gemeinsamer Zustand von Server, Sampler und Aufräumer.
pub struct AppState {
    pub store: Mutex<Store>,
    pub scout_id: String,
    pub hostname: String,
    pub name: Option<String>,
    pub sample_interval_secs: u32,
    pub retention_hours: u32,
    pub allow_updates: bool,
    pub updater: Updater,
}

impl AppState {
    /// Kurze, synchrone Datenbank-Zugriffe; ein vergifteter Mutex wird weiterverwendet,
    /// da SQLite-Transaktionen auch nach einem Panic konsistent bleiben.
    pub fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }
}

type Shared = Arc<AppState>;

pub fn tls_config(identity: &Identity) -> Result<Arc<ServerConfig>, rustls::Error> {
    let provider = fy_tls::crypto_provider();
    let verifier = Arc::new(AnyClientCert {
        provider: provider.clone(),
    });
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(verifier)
        .with_single_cert(vec![identity.cert.clone()], identity.key.clone_key())?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

pub fn router(state: Shared) -> Router {
    Router::new()
        .route(api::PATH_INFO, get(info))
        .route(api::PATH_SAMPLES, get(samples))
        .route(api::PATH_ACK, post(ack))
        .route(api::PATH_UPDATE, post(update))
        .with_state(state)
}

/// Nimmt Verbindungen an, bis der Future abgebrochen wird.
pub async fn serve(listener: TcpListener, tls: Arc<ServerConfig>, app: Router) {
    let acceptor = TlsAcceptor::from(tls);
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let (tcp, peer) = match listener.accept().await {
            Ok(conn) => conn,
            Err(e) => {
                log::warn(format_args!("accept fehlgeschlagen: {e}"));
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            log::warn(format_args!("zu viele Verbindungen, {peer} abgewiesen"));
            continue;
        };
        let acceptor = acceptor.clone();
        let app = app.clone();
        tokio::spawn(async move {
            handle_connection(acceptor, tcp, peer, app).await;
            drop(slot);
        });
    }
}

async fn handle_connection(
    acceptor: TlsAcceptor,
    tcp: tokio::net::TcpStream,
    peer: SocketAddr,
    app: Router,
) {
    let tls = match tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(tcp)).await {
        Ok(Ok(tls)) => tls,
        Ok(Err(e)) => {
            log::info(format_args!("TLS-Handshake mit {peer} fehlgeschlagen: {e}"));
            return;
        }
        Err(_) => return,
    };
    // Durch `client_auth_mandatory` gibt es nach erfolgreichem Handshake immer ein Zertifikat.
    let Some(fingerprint) = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|certs| certs.first())
        .map(|cert| fingerprint_of(cert))
    else {
        return;
    };

    let service = TowerToHyperService::new(app.layer(Extension(PeerFingerprint(fingerprint))));
    let result = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_TIMEOUT)
        .serve_connection(TokioIo::new(tls), service)
        .await;
    if let Err(e) = result {
        log::info(format_args!("Verbindung zu {peer} beendet: {e}"));
    }
}

/// Fingerprint des Client-Zertifikats der aktuellen Verbindung.
#[derive(Clone, Copy)]
struct PeerFingerprint(Fingerprint);

/// Ein vertrautes Basecamp als Aufrufer; Extractor lehnt unbekannte Clients mit 403 ab.
struct Caller {
    fingerprint: Fingerprint,
    scope: Scope,
}

impl FromRequestParts<Shared> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, ApiError> {
        let PeerFingerprint(fingerprint) = *parts
            .extensions
            .get::<PeerFingerprint>()
            .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "Client-Zertifikat fehlt"))?;
        let scope = state.store().basecamp_scope(&fingerprint)?.ok_or_else(|| {
            ApiError::new(
                StatusCode::FORBIDDEN,
                format!("Basecamp {fingerprint} ist diesem Scout nicht bekannt"),
            )
        })?;
        Ok(Caller { fingerprint, scope })
    }
}

async fn info(State(state): State<Shared>, caller: Caller) -> Json<ScoutInfo> {
    Json(ScoutInfo {
        id: state.scout_id.clone(),
        hostname: state.hostname.clone(),
        name: state.name.clone(),
        build: BUILD,
        protocol: PROTOCOL_VERSION,
        target: TARGET.to_owned(),
        scope: caller.scope,
        updates_enabled: state.allow_updates,
        sample_interval_secs: state.sample_interval_secs,
        retention_hours: state.retention_hours,
        update_key: state.updater.key.map(|k| k.to_string()),
        failed_update: state.updater.failed,
    })
}

async fn samples(
    State(state): State<Shared>,
    _caller: Caller,
    Query(query): Query<SamplesQuery>,
) -> Result<Response, ApiError> {
    let limit = query
        .limit
        .unwrap_or(api::DEFAULT_PAGE_SIZE)
        .clamp(1, api::MAX_PAGE_SIZE);
    let json = state.store().page(query.after, limit)?;
    Ok(([(header::CONTENT_TYPE, "application/json")], json).into_response())
}

async fn ack(
    State(state): State<Shared>,
    caller: Caller,
    Json(request): Json<AckRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .store()
        .ack(&caller.fingerprint, request.seq, now_ms())?
        .ok_or_else(|| ApiError::new(StatusCode::FORBIDDEN, "Basecamp nicht mehr vertraut"))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Nimmt ein signiertes Binary an (siehe `update.rs`). Scope und `allow_updates` werden
/// geprüft, bevor ein Byte des Bodys gelesen wird.
async fn update(
    State(state): State<Shared>,
    caller: Caller,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<UpdateAccepted>, ApiError> {
    if !state.allow_updates {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Updates sind auf diesem Scout deaktiviert (allow_updates = false)",
        ));
    }
    if !caller.scope.allows_update() {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Dieses Basecamp darf nur lesen (Scope read_only)",
        ));
    }
    let build = state
        .updater
        .receive(&headers, body)
        .await
        .inspect_err(|e| {
            log::warn(format_args!(
                "Update von {} abgelehnt: {}",
                caller.fingerprint, e.message
            ))
        })?;
    state.updater.schedule_restart();
    Ok(Json(UpdateAccepted { build }))
}

/// Fehlerantwort als `{"error": "…"}`.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        ApiError {
            status,
            message: message.into(),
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
        (
            self.status,
            Json(serde_json::json!({ "error": self.message })),
        )
            .into_response()
    }
}

/// Akzeptiert jedes Client-Zertifikat, prüft aber die Handshake-Signatur – der Client
/// beweist also den Besitz des Schlüssels. Die Autorisierung erfolgt per Fingerprint.
#[derive(Debug)]
struct AnyClientCert {
    provider: Arc<CryptoProvider>,
}

impl ClientCertVerifier for AnyClientCert {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }
}

/// Wartet auf SIGTERM (systemd) oder Strg+C.
pub async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("SIGTERM-Handler");
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
