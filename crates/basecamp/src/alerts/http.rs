//! Schlanker HTTP(S)-Client für Benachrichtigungen: ein POST mit JSON je Verbindung.
//!
//! Die Release-Binaries sind statisch (musl) und das Docker-Image hat keine CA-Zertifikate.
//! Die Wurzelzertifikate kommen deshalb einkompiliert aus `webpki-roots` (Mozilla-Liste), nicht
//! vom System.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use fy_tls::rustls::pki_types::ServerName;
use fy_tls::rustls::{ClientConfig, RootCertStore};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::{Method, StatusCode, header};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use super::notify::{Request, user_agent};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// Von der Antwort wird nur der Anfang gelesen (für Fehlermeldungen).
const MAX_BODY: usize = 64 * 1024;
const MAX_ERROR_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryError {
    /// Netzwerkfehler, Zeitüberschreitung, 408, 429, 5xx: später erneut versuchen.
    Retry(String),
    /// Abgelehnt (z. B. 400, 401, 404): Wiederholen hilft nicht.
    Permanent(String),
}

impl fmt::Display for DeliveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeliveryError::Retry(e) | DeliveryError::Permanent(e) => f.write_str(e),
        }
    }
}

pub struct HttpClient {
    tls: TlsConnector,
}

impl HttpClient {
    pub fn new() -> Result<HttpClient, String> {
        let roots = RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let mut config = ClientConfig::builder_with_provider(fy_tls::crypto_provider())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(HttpClient {
            tls: TlsConnector::from(Arc::new(config)),
        })
    }

    /// Schickt `request.body` als JSON per POST. Fehlermeldungen nennen nur den Host, nie Pfad
    /// oder Token.
    pub async fn post(&self, request: &Request) -> Result<(), DeliveryError> {
        let uri = &request.url;
        let https = uri.scheme_str() == Some("https");
        let host = uri
            .host()
            .unwrap_or_default()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let port = uri.port_u16().unwrap_or(if https { 443 } else { 80 });
        let retry = |e: String| DeliveryError::Retry(format!("{host}: {e}"));

        let body = serde_json::to_vec(&request.body)
            .map_err(|e| DeliveryError::Permanent(e.to_string()))?;
        let mut builder = hyper::Request::builder()
            .method(Method::POST)
            .uri(uri.path_and_query().map_or("/", |p| p.as_str()))
            .header(
                header::HOST,
                uri.authority().map_or(host.as_str(), |a| a.as_str()),
            )
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::USER_AGENT, user_agent());
        for (name, value) in &request.headers {
            builder = builder.header(*name, value);
        }
        let http_request = builder
            .body(Full::new(Bytes::from(body)))
            .map_err(|_| DeliveryError::Permanent("ungültiger Header-Wert".into()))?;

        let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host.as_str(), port)))
            .await
            .map_err(|_| retry("Zeitüberschreitung beim Verbinden".into()))?
            .map_err(|e| retry(e.to_string()))?;
        let _ = tcp.set_nodelay(true);

        let result = if https {
            let name = ServerName::try_from(host.clone())
                .map_err(|_| DeliveryError::Permanent(format!("{host}: ungültiger Hostname")))?;
            let tls = tokio::time::timeout(CONNECT_TIMEOUT, self.tls.connect(name, tcp))
                .await
                .map_err(|_| retry("Zeitüberschreitung beim TLS-Handshake".into()))?
                .map_err(|e| retry(format!("TLS: {e}")))?;
            exchange(TokioIo::new(tls), http_request).await
        } else {
            exchange(TokioIo::new(tcp), http_request).await
        };
        result.map_err(|e| match e {
            DeliveryError::Retry(e) => retry(e),
            DeliveryError::Permanent(e) => DeliveryError::Permanent(format!("{host}: {e}")),
        })
    }
}

async fn exchange<S>(
    io: TokioIo<S>,
    request: hyper::Request<Full<Bytes>>,
) -> Result<(), DeliveryError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let retry = |e: String| DeliveryError::Retry(e);
    let (mut sender, connection) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| retry(e.to_string()))?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let response = tokio::time::timeout(REQUEST_TIMEOUT, sender.send_request(request))
        .await
        .map_err(|_| retry("Zeitüberschreitung".into()))?
        .map_err(|e| retry(e.to_string()))?;
    let status = response.status();
    if status.is_success() {
        return Ok(());
    }
    let body = tokio::time::timeout(
        REQUEST_TIMEOUT,
        Limited::new(response.into_body(), MAX_BODY).collect(),
    )
    .await
    .ok()
    .and_then(Result::ok)
    .map(|b| b.to_bytes())
    .unwrap_or_default();
    Err(classify(status, &body))
}

/// Fehlermeldung aus Status und Anfang der Antwort.
fn classify(status: StatusCode, body: &[u8]) -> DeliveryError {
    let text: String = String::from_utf8_lossy(body)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_ERROR_CHARS)
        .collect();
    let message = if text.is_empty() {
        format!("HTTP {status}")
    } else {
        format!("HTTP {status}: {text}")
    };
    if status == StatusCode::TOO_MANY_REQUESTS
        || status == StatusCode::REQUEST_TIMEOUT
        || status.is_server_error()
    {
        DeliveryError::Retry(message)
    } else {
        DeliveryError::Permanent(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_responses() {
        assert!(matches!(
            classify(StatusCode::BAD_GATEWAY, b""),
            DeliveryError::Retry(m) if m == "HTTP 502 Bad Gateway"
        ));
        assert!(matches!(
            classify(StatusCode::TOO_MANY_REQUESTS, b""),
            DeliveryError::Retry(_)
        ));
        let long = "x".repeat(1000);
        match classify(
            StatusCode::NOT_FOUND,
            format!("Unknown\n  Webhook {long}").as_bytes(),
        ) {
            DeliveryError::Permanent(m) => {
                assert!(m.starts_with("HTTP 404 Not Found: Unknown Webhook x"));
                assert!(m.chars().count() < 250, "gekürzt");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn has_root_certificates() {
        HttpClient::new().unwrap();
        assert!(webpki_roots::TLS_SERVER_ROOTS.len() > 100);
    }
}
