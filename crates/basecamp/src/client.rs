//! HTTPS-Client für die Scout-API: TLS 1.3 mit eigenem Client-Zertifikat und
//! Fingerprint-Pinning des Scout-Zertifikats.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use fy_protocol::Fingerprint;
use fy_protocol::api::{self, UpdateAccepted};
use fy_sign::SigFile;
use fy_tls::{Identity, fingerprint_of};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::client::conn::http1::SendRequest;
use hyper::{Method, Request, header};
use hyper_util::rt::TokioIo;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use fy_tls::rustls;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Übertragen, Prüfen und Installieren eines Scout-Binaries (≈ 3 MB, auch über langsame Leitungen).
const UPDATE_TIMEOUT: Duration = Duration::from_secs(180);
/// Obergrenze für Antworten (eine volle Seite Messwerte liegt deutlich darunter).
const MAX_BODY: usize = 32 * 1024 * 1024;

/// Fehler beim Abruf; die Meldung landet als `last_error` in der UI.
pub type ClientResult<T> = Result<T, String>;

/// Eine offene Verbindung zu einem Scout.
pub struct ScoutConnection {
    sender: SendRequest<Full<Bytes>>,
    host: String,
    /// Fingerprint, den der Scout tatsächlich vorgelegt hat.
    pub fingerprint: Fingerprint,
}

impl ScoutConnection {
    /// Verbindet sich mit `address` (`host:port`). Ist `expected` gesetzt, muss das
    /// Zertifikat des Scouts genau diesen Fingerprint haben.
    pub async fn connect(
        address: &str,
        expected: Option<Fingerprint>,
        identity: &Identity,
    ) -> ClientResult<Self> {
        let provider = fy_tls::crypto_provider();
        let verifier = Arc::new(PinnedServerCert {
            expected,
            observed: Mutex::new(None),
            provider: provider.clone(),
        });
        let config = ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| e.to_string())?
            .dangerous()
            .with_custom_certificate_verifier(verifier.clone())
            .with_client_auth_cert(vec![identity.cert.clone()], identity.key.clone_key())
            .map_err(|e| e.to_string())?;

        let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(address))
            .await
            .map_err(|_| format!("{address}: Zeitüberschreitung beim Verbinden"))?
            .map_err(|e| format!("{address}: {e}"))?;
        let _ = tcp.set_nodelay(true);

        // Der Name ist für die Prüfung egal (Pinning), muss aber ein gültiger DNS-Name sein.
        let server_name = ServerName::try_from("fyscout").expect("gültiger Name");
        let tls = tokio::time::timeout(
            CONNECT_TIMEOUT,
            TlsConnector::from(Arc::new(config)).connect(server_name, tcp),
        )
        .await
        .map_err(|_| format!("{address}: Zeitüberschreitung beim TLS-Handshake"))?
        .map_err(|e| format!("{address}: TLS: {e}"))?;

        let fingerprint = verifier
            .observed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ok_or_else(|| format!("{address}: kein Server-Zertifikat erhalten"))?;

        let (sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
            .await
            .map_err(|e| format!("{address}: {e}"))?;
        tokio::spawn(async move {
            let _ = connection.await;
        });

        Ok(ScoutConnection {
            sender,
            host: address.to_owned(),
            fingerprint,
        })
    }

    pub async fn get_json<T: DeserializeOwned>(&mut self, path: &str) -> ClientResult<T> {
        let body = self.send(Method::GET, path, Bytes::new()).await?;
        serde_json::from_slice(&body).map_err(|e| format!("GET {path}: ungültige Antwort: {e}"))
    }

    pub async fn post_json(&mut self, path: &str, body: &impl Serialize) -> ClientResult<()> {
        let body = serde_json::to_vec(body).map_err(|e| e.to_string())?;
        self.send(Method::POST, path, body.into()).await.map(drop)
    }

    /// Spielt ein signiertes Scout-Binary ein (`POST /v1/update`).
    pub async fn post_update(
        &mut self,
        sig: &SigFile,
        binary: Bytes,
    ) -> ClientResult<UpdateAccepted> {
        let build = sig.manifest.build.0.to_string();
        let signature = sig.signature.to_string();
        let headers = [
            (api::HEADER_UPDATE_BUILD, build.as_str()),
            (api::HEADER_UPDATE_TARGET, sig.manifest.target.as_str()),
            (api::HEADER_UPDATE_SIGNATURE, signature.as_str()),
        ];
        let body = self
            .request(
                Method::POST,
                api::PATH_UPDATE,
                binary,
                "application/octet-stream",
                &headers,
                UPDATE_TIMEOUT,
            )
            .await?;
        serde_json::from_slice(&body)
            .map_err(|e| format!("POST {}: ungültige Antwort: {e}", api::PATH_UPDATE))
    }

    async fn send(&mut self, method: Method, path: &str, body: Bytes) -> ClientResult<Bytes> {
        self.request(method, path, body, "application/json", &[], REQUEST_TIMEOUT)
            .await
    }

    async fn request(
        &mut self,
        method: Method,
        path: &str,
        body: Bytes,
        content_type: &str,
        headers: &[(&str, &str)],
        timeout: Duration,
    ) -> ClientResult<Bytes> {
        let label = format!("{method} {path}");
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, &self.host)
            .header(header::CONTENT_TYPE, content_type);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request
            .body(Full::new(body))
            .map_err(|e| format!("{label}: {e}"))?;
        let response = tokio::time::timeout(timeout, self.sender.send_request(request))
            .await
            .map_err(|_| format!("{label}: Zeitüberschreitung"))?
            .map_err(|e| format!("{label}: {e}"))?;
        let status = response.status();
        let bytes = tokio::time::timeout(
            REQUEST_TIMEOUT,
            Limited::new(response.into_body(), MAX_BODY).collect(),
        )
        .await
        .map_err(|_| format!("{label}: Zeitüberschreitung"))?
        .map_err(|e| format!("{label}: {e}"))?
        .to_bytes();
        if !status.is_success() {
            // Der Scout antwortet mit {"error": "…"}.
            let message = serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()
                .and_then(|v| v.get("error")?.as_str().map(str::to_owned))
                .unwrap_or_else(|| String::from_utf8_lossy(&bytes).into_owned());
            return Err(format!("{label}: {status}: {message}"));
        }
        Ok(bytes)
    }
}

/// Prüft das Server-Zertifikat allein über den Fingerprint und merkt sich, welcher
/// vorgelegt wurde (für das Pinning beim ersten Kontakt). Die Handshake-Signatur wird
/// geprüft, der Scout beweist also den Besitz des Schlüssels.
#[derive(Debug)]
struct PinnedServerCert {
    expected: Option<Fingerprint>,
    observed: Mutex<Option<Fingerprint>>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinnedServerCert {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let actual = fingerprint_of(end_entity);
        *self.observed.lock().unwrap_or_else(|e| e.into_inner()) = Some(actual);
        match self.expected {
            Some(expected) if expected != actual => Err(rustls::Error::General(format!(
                "Zertifikat des Scouts hat sich geändert: erwartet {expected}, erhalten {actual}"
            ))),
            _ => Ok(ServerCertVerified::assertion()),
        }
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
}
