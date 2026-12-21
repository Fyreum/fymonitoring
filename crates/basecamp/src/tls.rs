//! Eingebautes HTTPS für Web-UI und REST-API.
//!
//! - Zertifikat und Schlüssel kommen aus PEM-Dateien (z. B. von certbot) oder werden beim
//!   ersten Start selbstsigniert in `data_dir` erzeugt ([`WEB_CERT_FILE`], [`WEB_KEY_FILE`]).
//! - [`WebTls::watch`] liest die Dateien alle [`RELOAD_INTERVAL`] (und auf SIGHUP) und
//!   übernimmt geänderte ohne Neustart. Ist das neue Paar unvollständig oder passt der
//!   Schlüssel nicht, bleibt das bisherige aktiv – certbot ersetzt die Dateien nacheinander.
//! - Der Handshake läuft je Verbindung in einem eigenen Task; langsame Clients halten so die
//!   Annahme neuer Verbindungen nicht auf. [`TlsListener`] reicht fertige Verbindungen samt
//!   Absenderadresse an `axum::serve` weiter (`ConnectInfo<SocketAddr>` bleibt erhalten).
//! - Wer per HTTP auf den HTTPS-Port kommt, bekommt eine Weiterleitung auf `https://`.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::http::{HeaderValue, header};
use axum::response::Response;
use axum::serve::Listener;
use fy_protocol::Fingerprint;
use fy_tls::rustls;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::{DigitallySignedStruct, ServerConfig, SignatureScheme};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, mpsc};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use crate::config::TlsSource;
use crate::log;

/// Selbstsigniertes Zertifikat für die Web-UI in `data_dir` – getrennt von der Identität
/// (`cert.pem`), mit der sich das Basecamp bei den Scouts ausweist.
pub const WEB_CERT_FILE: &str = "web-cert.pem";
pub const WEB_KEY_FILE: &str = "web-key.pem";

/// So oft wird geprüft, ob sich Zertifikat oder Schlüssel geändert haben.
pub const RELOAD_INTERVAL: Duration = Duration::from_secs(30);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Mehr gleichzeitige Handshakes werden abgewiesen (Schutz vor Verbindungsfluten).
const MAX_HANDSHAKES: usize = 256;
/// Größe des Anfragekopfs, den die HTTP→HTTPS-Weiterleitung höchstens liest.
const MAX_PLAIN_HEAD: usize = 8192;
/// Ein Jahr; ohne `includeSubDomains`, das Basecamp kennt nur seinen eigenen Namen.
const HSTS: &str = "max-age=31536000";

/// Zertifikat für eingebautes HTTPS samt Quelle für das Neuladen.
pub struct WebTls {
    resolver: Arc<CertResolver>,
    cert_path: PathBuf,
    key_path: PathBuf,
    /// Fingerprint des aktuellen Server-Zertifikats (für Log und Browser-Abgleich).
    pub fingerprint: Fingerprint,
    pub self_signed: bool,
    /// Zuletzt gelesener Inhalt (geladen oder verworfen) – nur Änderungen werden geprüft.
    seen: (Vec<u8>, Vec<u8>),
    /// Zuletzt gemeldeter Fehler, damit dasselbe Problem nicht alle 30 s im Log steht.
    last_error: Option<String>,
}

impl WebTls {
    /// Lädt Zertifikat und Schlüssel bzw. erzeugt das selbstsignierte Paar beim ersten Start.
    pub fn load(source: &TlsSource, data_dir: &Path, listen: SocketAddr) -> Result<Self, String> {
        let (cert_path, key_path, self_signed) = match source {
            TlsSource::Files { cert, key } => (cert.clone(), key.clone(), false),
            TlsSource::SelfSigned => {
                fy_tls::load_or_create_files(
                    data_dir,
                    WEB_CERT_FILE,
                    WEB_KEY_FILE,
                    &self_signed_names(listen),
                )
                .map_err(|e| format!("Selbstsigniertes Zertifikat: {e}"))?;
                (
                    data_dir.join(WEB_CERT_FILE),
                    data_dir.join(WEB_KEY_FILE),
                    true,
                )
            }
        };
        let pair = read_pair(&cert_path, &key_path)?;
        let key = certified_key(&pair.0, &pair.1)
            .map_err(|e| format!("{} / {}: {e}", cert_path.display(), key_path.display()))?;
        let fingerprint = fy_tls::fingerprint_of(&key.cert[0]);
        Ok(WebTls {
            resolver: Arc::new(CertResolver(RwLock::new(Arc::new(key)))),
            cert_path,
            key_path,
            fingerprint,
            self_signed,
            seen: pair,
            last_error: None,
        })
    }

    pub fn acceptor(&self) -> TlsAcceptor {
        let mut config = ServerConfig::builder_with_provider(fy_tls::crypto_provider())
            .with_safe_default_protocol_versions()
            .expect("ring unterstützt TLS 1.2 und 1.3")
            .with_no_client_auth()
            .with_cert_resolver(self.resolver.clone());
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        TlsAcceptor::from(Arc::new(config))
    }

    /// Übernimmt geänderte Dateien, bis der Prozess endet.
    pub async fn watch(mut self) {
        let mut ticker = tokio::time::interval(RELOAD_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ticker.tick().await;
        let mut hangup = hangup_signal();
        loop {
            tokio::select! {
                _ = ticker.tick() => {}
                () = next_hangup(&mut hangup) => {}
            }
            self.reload();
        }
    }

    /// Liest die Dateien und tauscht das Zertifikat, wenn sie sich geändert haben und gültig
    /// sind. Gibt zurück, ob getauscht wurde.
    fn reload(&mut self) -> bool {
        let pair = match read_pair(&self.cert_path, &self.key_path) {
            Ok(pair) => pair,
            Err(e) => {
                self.report(e);
                return false;
            }
        };
        if pair == self.seen {
            return false;
        }
        let result = certified_key(&pair.0, &pair.1);
        self.seen = pair;
        match result {
            Ok(key) => {
                self.fingerprint = fy_tls::fingerprint_of(&key.cert[0]);
                *self.resolver.0.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(key);
                self.last_error = None;
                log::info(format_args!(
                    "HTTPS-Zertifikat neu geladen ({}), Fingerprint {}",
                    self.cert_path.display(),
                    self.fingerprint
                ));
                true
            }
            Err(e) => {
                self.report(format!(
                    "{} / {}: {e}",
                    self.cert_path.display(),
                    self.key_path.display()
                ));
                false
            }
        }
    }

    fn report(&mut self, error: String) {
        if self.last_error.as_ref() != Some(&error) {
            log::warn(format_args!(
                "HTTPS-Zertifikat nicht neu geladen, das bisherige bleibt aktiv: {error}"
            ));
            self.last_error = Some(error);
        }
    }
}

fn read_pair(cert: &Path, key: &Path) -> Result<(Vec<u8>, Vec<u8>), String> {
    let read = |path: &Path| std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    Ok((read(cert)?, read(key)?))
}

/// Kette (Server-Zertifikat zuerst) und Schlüssel aus PEM; prüft, dass beide zusammenpassen.
fn certified_key(cert_pem: &[u8], key_pem: &[u8]) -> Result<CertifiedKey, String> {
    let chain = CertificateDer::pem_slice_iter(cert_pem)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Zertifikat: {e}"))?;
    if chain.is_empty() {
        return Err("kein Zertifikat (BEGIN CERTIFICATE) gefunden".into());
    }
    let key = PrivateKeyDer::from_pem_slice(key_pem).map_err(|e| format!("Schlüssel: {e}"))?;
    CertifiedKey::from_der(chain, key, &fy_tls::crypto_provider())
        .map_err(|e| format!("Schlüssel passt nicht zum Zertifikat oder ist ungültig: {e}"))
}

/// Namen im selbstsignierten Zertifikat: `localhost`, Rechnername, Loopback und die
/// `listen`-Adresse, falls sie eine bestimmte ist. Gilt nur beim Erzeugen.
fn self_signed_names(listen: SocketAddr) -> Vec<String> {
    let mut names = vec!["localhost".to_owned()];
    names.extend(hostname());
    let ip = listen.ip();
    if !ip.is_unspecified() && !ip.is_loopback() {
        names.push(ip.to_string());
    }
    names.push("127.0.0.1".to_owned());
    names.push("::1".to_owned());
    names.dedup();
    names
}

fn hostname() -> Option<String> {
    ["/proc/sys/kernel/hostname", "/etc/hostname"]
        .iter()
        .find_map(|path| std::fs::read_to_string(path).ok())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .map(|name| name.trim().to_ascii_lowercase())
        .filter(|name| {
            !name.is_empty()
                && name != "localhost"
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        })
}

#[cfg(unix)]
type Hangup = Option<tokio::signal::unix::Signal>;
#[cfg(not(unix))]
type Hangup = Option<std::convert::Infallible>;

/// SIGHUP lädt das Zertifikat sofort neu (`systemctl reload fybasecamp`).
#[cfg(unix)]
fn hangup_signal() -> Hangup {
    use tokio::signal::unix::{SignalKind, signal};
    signal(SignalKind::hangup()).ok()
}

#[cfg(not(unix))]
fn hangup_signal() -> Hangup {
    None
}

#[cfg(unix)]
async fn next_hangup(hangup: &mut Hangup) {
    match hangup {
        Some(signal) => {
            if signal.recv().await.is_none() {
                *hangup = None;
            }
        }
        None => std::future::pending().await,
    }
}

#[cfg(not(unix))]
async fn next_hangup(_: &mut Hangup) {
    std::future::pending().await
}

/// Liefert immer das aktuelle Zertifikat, unabhängig vom angefragten Namen (SNI).
#[derive(Debug)]
struct CertResolver(RwLock<Arc<CertifiedKey>>);

impl ResolvesServerCert for CertResolver {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.0.read().unwrap_or_else(|e| e.into_inner()).clone())
    }
}

/// `Strict-Transport-Security` für alle Antworten, wenn das Basecamp selbst HTTPS spricht.
pub async fn strict_transport_security(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::STRICT_TRANSPORT_SECURITY,
        HeaderValue::from_static(HSTS),
    );
    response
}

// ---------------------------------------------------------------------------------------------
// Listener

type Connection = (TlsStream<TcpStream>, SocketAddr);

/// HTTPS-Listener für `axum::serve`. Mit `.tap_io(|_| {})` (axum `ListenerExt`) bekommt er
/// die `Connected`-Implementierung für `SocketAddr`, die `ConnectInfo` braucht.
pub struct TlsListener {
    connections: mpsc::Receiver<Connection>,
    local_addr: SocketAddr,
}

impl TlsListener {
    /// Nimmt Verbindungen in einem eigenen Task an, bis der Listener verworfen wird
    /// (`axum::serve` tut das beim geordneten Herunterfahren).
    pub fn new(tcp: TcpListener, acceptor: TlsAcceptor) -> io::Result<Self> {
        let local_addr = tcp.local_addr()?;
        let (tx, rx) = mpsc::channel(64);
        tokio::spawn(accept_loop(tcp, acceptor, tx));
        Ok(TlsListener {
            connections: rx,
            local_addr,
        })
    }
}

impl Listener for TlsListener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> Connection {
        match self.connections.recv().await {
            Some(connection) => connection,
            // Der Annahme-Task endet nur, wenn der Listener verworfen wird.
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.local_addr)
    }
}

async fn accept_loop(tcp: TcpListener, acceptor: TlsAcceptor, tx: mpsc::Sender<Connection>) {
    let handshakes = Arc::new(Semaphore::new(MAX_HANDSHAKES));
    loop {
        let (stream, peer) = tokio::select! {
            () = tx.closed() => return,
            accepted = tcp.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(e) if is_connection_error(&e) => continue,
                Err(e) => {
                    // z. B. zu viele offene Dateien: kurz warten, statt die CPU zu belasten.
                    log::error(format_args!("Verbindung annehmen fehlgeschlagen: {e}"));
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
            },
        };
        let Ok(permit) = handshakes.clone().try_acquire_owned() else {
            continue;
        };
        let (acceptor, tx) = (acceptor.clone(), tx.clone());
        tokio::spawn(async move {
            let _ = stream.set_nodelay(true);
            let handshake = tokio::time::timeout(HANDSHAKE_TIMEOUT, handshake(stream, &acceptor));
            let connection = handshake.await.ok().flatten();
            drop(permit);
            if let Some(tls) = connection {
                let _ = tx.send((tls, peer)).await;
            }
        });
    }
}

fn is_connection_error(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    )
}

/// TLS-Handshake; beginnt die Verbindung nicht mit einem TLS-Record, ist es Klartext-HTTP.
/// Fehlgeschlagene Handshakes (z. B. Browser, die dem Zertifikat nicht trauen) sind normal
/// und werden nicht geloggt.
async fn handshake(stream: TcpStream, acceptor: &TlsAcceptor) -> Option<TlsStream<TcpStream>> {
    const TLS_HANDSHAKE_RECORD: u8 = 0x16;
    let mut first = [0u8; 1];
    match stream.peek(&mut first).await {
        Ok(1) => {}
        _ => return None,
    }
    if first[0] != TLS_HANDSHAKE_RECORD {
        let _ = redirect_to_https(stream).await;
        return None;
    }
    acceptor.accept(stream).await.ok()
}

/// Antwortet auf Klartext-HTTP mit `301` auf dieselbe Adresse per `https://`.
async fn redirect_to_https(stream: TcpStream) -> io::Result<()> {
    let mut head = vec![0u8; MAX_PLAIN_HEAD];
    let mut len = 0;
    while len < head.len() && !head[..len].windows(4).any(|w| w == b"\r\n\r\n") {
        stream.readable().await?;
        match stream.try_read(&mut head[len..]) {
            Ok(0) => break,
            Ok(n) => len += n,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
            Err(e) => return Err(e),
        }
    }
    let response = match https_location(&head[..len]) {
        Some(location) => format!(
            "HTTP/1.1 301 Moved Permanently\r\nLocation: {location}\r\nContent-Length: 0\r\n\
             Connection: close\r\n\r\n"
        ),
        None => {
            let body = "Dieses Basecamp ist nur per HTTPS erreichbar.\n";
            format!(
                "HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain; charset=utf-8\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
        }
    };
    let mut data = response.as_bytes();
    while !data.is_empty() {
        stream.writable().await?;
        match stream.try_write(data) {
            Ok(n) => data = &data[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// `https://<Host><Pfad>` aus einem HTTP/1-Anfragekopf; `None` bei unbrauchbaren Angaben.
fn https_location(head: &[u8]) -> Option<String> {
    let head = std::str::from_utf8(head).ok()?;
    let mut lines = head.split("\r\n");
    let target = lines.next()?.split(' ').nth(1)?;
    let host = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("host"))
        .map(|(_, value)| value.trim())?;
    let host_ok = !host.is_empty()
        && host.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']' | b'_')
        });
    let path_ok = target.starts_with('/')
        && !target.starts_with("//")
        && target.bytes().all(|b| b.is_ascii_graphic());
    (host_ok && path_ok).then(|| format!("https://{host}{target}"))
}

// ---------------------------------------------------------------------------------------------
// Client für `fybasecamp healthcheck`

/// TLS-Verbindung zum eigenen, lokal laufenden Basecamp. Das Zertifikat wird nicht geprüft:
/// Es lautet auf den öffentlichen Namen (nicht auf 127.0.0.1) oder ist selbstsigniert, und die
/// Prüfung fragt nur ab, ob das Basecamp antwortet.
pub fn healthcheck_stream(
    tcp: std::net::TcpStream,
    ip: IpAddr,
) -> Result<rustls::StreamOwned<rustls::ClientConnection, std::net::TcpStream>, String> {
    let provider = fy_tls::crypto_provider();
    let config = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyServerCert(provider)))
        .with_no_client_auth();
    let connection =
        rustls::ClientConnection::new(Arc::new(config), ServerName::IpAddress(ip.into()))
            .map_err(|e| e.to_string())?;
    Ok(rustls::StreamOwned::new(connection, tcp))
}

/// Akzeptiert jedes Zertifikat; die Handshake-Signatur wird trotzdem geprüft.
#[derive(Debug)]
struct AnyServerCert(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyServerCert {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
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
            &self.0.signature_verification_algorithms,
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
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::extract::ConnectInfo;
    use axum::routing::get;
    use axum::serve::ListenerExt;
    use http_body_util::{BodyExt, Empty};
    use hyper::body::Bytes;
    use hyper_util::rt::TokioIo;
    use std::io::{Read, Write};

    /// Selbstsigniertes Paar in `dir` mit eigenen Dateinamen.
    fn generate(dir: &Path, cert: &str, key: &str) -> Fingerprint {
        fy_tls::load_or_create_files(dir, cert, key, &["localhost".to_owned()])
            .unwrap()
            .fingerprint
    }

    fn files(dir: &Path) -> TlsSource {
        TlsSource::Files {
            cert: dir.join("fullchain.pem"),
            key: dir.join("privkey.pem"),
        }
    }

    fn listen() -> SocketAddr {
        "127.0.0.1:0".parse().unwrap()
    }

    #[test]
    fn loads_files_and_rejects_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let first = generate(dir.path(), "fullchain.pem", "privkey.pem");
        let tls = WebTls::load(&files(dir.path()), dir.path(), listen()).unwrap();
        assert_eq!(tls.fingerprint, first);
        assert!(!tls.self_signed);

        // Schlüssel eines anderen Paars → Fehler beim Start.
        generate(dir.path(), "other-cert.pem", "other-key.pem");
        std::fs::copy(
            dir.path().join("other-key.pem"),
            dir.path().join("privkey.pem"),
        )
        .unwrap();
        let err = WebTls::load(&files(dir.path()), dir.path(), listen())
            .err()
            .unwrap();
        assert!(err.contains("passt nicht"), "{err}");

        std::fs::write(dir.path().join("fullchain.pem"), "kein PEM").unwrap();
        assert!(WebTls::load(&files(dir.path()), dir.path(), listen()).is_err());
        assert!(WebTls::load(&files(&dir.path().join("fehlt")), dir.path(), listen()).is_err());
    }

    #[test]
    fn self_signed_created_once() {
        let dir = tempfile::tempdir().unwrap();
        let a = WebTls::load(&TlsSource::SelfSigned, dir.path(), listen()).unwrap();
        assert!(a.self_signed);
        assert!(dir.path().join(WEB_CERT_FILE).is_file());
        let b = WebTls::load(&TlsSource::SelfSigned, dir.path(), listen()).unwrap();
        assert_eq!(a.fingerprint, b.fingerprint);
        // Die Identität für die Scouts bleibt davon unberührt.
        assert!(!dir.path().join("cert.pem").exists());
    }

    #[test]
    fn self_signed_names_include_listen_address() {
        let names = self_signed_names("192.168.1.20:8443".parse().unwrap());
        assert!(names.contains(&"localhost".to_owned()));
        assert!(names.contains(&"192.168.1.20".to_owned()));
        assert!(names.contains(&"127.0.0.1".to_owned()));
        let names = self_signed_names("0.0.0.0:8443".parse().unwrap());
        assert!(!names.contains(&"0.0.0.0".to_owned()));
    }

    #[test]
    fn reload_only_valid_changes() {
        let dir = tempfile::tempdir().unwrap();
        let first = generate(dir.path(), "fullchain.pem", "privkey.pem");
        let mut tls = WebTls::load(&files(dir.path()), dir.path(), listen()).unwrap();
        assert!(!tls.reload(), "unverändert");

        // Neues Paar daneben erzeugen und wie certbot nacheinander einspielen.
        let second = generate(dir.path(), "new-cert.pem", "new-key.pem");
        assert_ne!(first, second);
        let copy = |from: &str, to: &str| {
            std::fs::copy(dir.path().join(from), dir.path().join(to)).unwrap();
        };
        copy("new-cert.pem", "fullchain.pem");
        assert!(!tls.reload(), "Schlüssel passt noch nicht");
        assert!(tls.last_error.is_some());
        assert_eq!(tls.fingerprint, first, "altes Zertifikat bleibt aktiv");
        copy("new-key.pem", "privkey.pem");
        assert!(tls.reload());
        assert_eq!(tls.fingerprint, second);
        assert!(tls.last_error.is_none());

        std::fs::remove_file(dir.path().join("privkey.pem")).unwrap();
        assert!(!tls.reload(), "fehlende Datei");
        assert_eq!(tls.fingerprint, second);
    }

    #[test]
    fn location_for_plain_http() {
        let loc = |head: &str| https_location(head.as_bytes());
        assert_eq!(
            loc("GET /scouts/3?x=1 HTTP/1.1\r\nHost: basecamp.lan:8443\r\n\r\n").as_deref(),
            Some("https://basecamp.lan:8443/scouts/3?x=1")
        );
        assert_eq!(
            loc("GET / HTTP/1.1\r\nhost: [::1]:8443\r\n\r\n").as_deref(),
            Some("https://[::1]:8443/")
        );
        assert_eq!(loc("GET / HTTP/1.1\r\n\r\n"), None, "ohne Host");
        assert_eq!(loc("GET //evil.example HTTP/1.1\r\nHost: a\r\n\r\n"), None);
        assert_eq!(loc("GET / HTTP/1.1\r\nHost: a/b@c\r\n\r\n"), None);
        assert_eq!(loc("\u{16}\u{3}\u{1}"), None);
    }

    /// Ende zu Ende: HTTPS mit `ConnectInfo`, HSTS, Weiterleitung von HTTP, Zertifikatswechsel
    /// im laufenden Betrieb und der Client des Healthchecks.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn serves_https_and_redirects_http() {
        let dir = tempfile::tempdir().unwrap();
        let first = generate(dir.path(), "fullchain.pem", "privkey.pem");
        let mut tls = WebTls::load(&files(dir.path()), dir.path(), listen()).unwrap();

        let app = Router::new()
            .route(
                "/peer",
                get(|ConnectInfo(peer): ConnectInfo<SocketAddr>| async move { peer.to_string() }),
            )
            .layer(axum::middleware::map_response(strict_transport_security));
        let tcp = TcpListener::bind(listen()).await.unwrap();
        let addr = tcp.local_addr().unwrap();
        let listener = TlsListener::new(tcp, tls.acceptor())
            .unwrap()
            .tap_io(|_| {});
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .into_future(),
        );

        // HTTPS: Antwort mit Absenderadresse und HSTS; Zertifikat ist das erste Paar.
        let (status, headers, body, cert) = https_get(addr, "/peer").await;
        assert_eq!(status, 200);
        assert!(body.starts_with("127.0.0.1:"), "{body}");
        assert_eq!(headers[header::STRICT_TRANSPORT_SECURITY], HSTS);
        assert_eq!(cert, first);

        // Klartext-HTTP auf demselben Port → Weiterleitung.
        let tcp = TcpStream::connect(addr).await.unwrap();
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tcp))
            .await
            .unwrap();
        tokio::spawn(conn);
        let response = sender
            .send_request(
                hyper::Request::get("/scouts/1")
                    .header(header::HOST, "basecamp.lan:8443")
                    .body(Empty::<Bytes>::new())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 301);
        assert_eq!(
            response.headers()[header::LOCATION],
            "https://basecamp.lan:8443/scouts/1"
        );

        // Zertifikat tauschen: neue Verbindungen bekommen das neue.
        let second = generate(dir.path(), "new-cert.pem", "new-key.pem");
        std::fs::copy(
            dir.path().join("new-cert.pem"),
            dir.path().join("fullchain.pem"),
        )
        .unwrap();
        std::fs::copy(
            dir.path().join("new-key.pem"),
            dir.path().join("privkey.pem"),
        )
        .unwrap();
        assert!(tls.reload());
        let (status, _, _, cert) = https_get(addr, "/peer").await;
        assert_eq!(status, 200);
        assert_eq!(cert, second);

        // Healthcheck-Client (synchron, std).
        let check = tokio::task::spawn_blocking(move || {
            let tcp = std::net::TcpStream::connect(addr).unwrap();
            let mut stream = healthcheck_stream(tcp, addr.ip()).unwrap();
            stream
                .write_all(b"GET /peer HTTP/1.0\r\nHost: localhost\r\n\r\n")
                .unwrap();
            let mut response = Vec::new();
            let _ = stream.read_to_end(&mut response);
            String::from_utf8_lossy(&response).into_owned()
        })
        .await
        .unwrap();
        assert!(check.starts_with("HTTP/1.0 200"), "{check}");

        stop.send(()).unwrap();
        server.await.unwrap().unwrap();
    }

    async fn https_get(
        addr: SocketAddr,
        path: &str,
    ) -> (u16, axum::http::HeaderMap, String, Fingerprint) {
        let provider = fy_tls::crypto_provider();
        let config = rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyServerCert(provider)))
            .with_no_client_auth();
        let tcp = TcpStream::connect(addr).await.unwrap();
        let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(ServerName::try_from("localhost").unwrap(), tcp)
            .await
            .unwrap();
        let cert = fy_tls::fingerprint_of(&tls.get_ref().1.peer_certificates().unwrap()[0]);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
            .await
            .unwrap();
        tokio::spawn(conn);
        let response = sender
            .send_request(
                hyper::Request::get(path)
                    .header(header::HOST, "localhost")
                    .body(Empty::<Bytes>::new())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            headers,
            String::from_utf8_lossy(&body).into_owned(),
            cert,
        )
    }
}
