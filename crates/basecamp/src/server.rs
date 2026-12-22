//! Bedient die Verbindungen von Web-UI und REST-API – per HTTP oder eingebautem HTTPS.
//!
//! Das Basecamp darf mit eingebautem HTTPS direkt im Netz stehen. Damit stumme oder absichtlich
//! langsame Clients weder Dateideskriptoren noch Speicher dauerhaft binden, gelten je Verbindung
//! feste Grenzen ([`LIMITS`]):
//!
//! - **Verbindungen:** höchstens [`Limits::max_connections`] gleichzeitig, TLS-Handshakes
//!   eingerechnet. Ist das Limit erreicht, nimmt das Basecamp keine weiteren an; neue Verbindungen
//!   warten in der Warteschlange des Betriebssystems, bis eine frei wird, statt den Prozess an
//!   das Limit offener Dateien (EMFILE) laufen zu lassen.
//! - **TLS-Handshake:** muss in [`Limits::handshake_timeout`] fertig sein (gilt auch für die
//!   Weiterleitung von Klartext-HTTP am HTTPS-Port).
//! - **Anfragekopf:** muss in [`Limits::header_read_timeout`] vollständig sein. hyper startet die
//!   Frist bei jeder neuen Anfrage, auch auf einer Keep-Alive-Verbindung nach der vorigen
//!   Antwort – sie ist damit zugleich das Leerlauf-Timeout. Während eine Anfrage bearbeitet
//!   wird, läuft sie nicht.
//! - **Anfragekörper:** muss in [`Limits::body_timeout`] gelesen sein (die Web-UI schickt nur
//!   kleines JSON).
//! - **Antwort:** Nimmt der Client [`Limits::write_stall_timeout`] lang keine Daten an, wird die
//!   Verbindung geschlossen. Gemessen wird Stillstand, nicht die Gesamtdauer – große Downloads
//!   (Scout-Binaries) über langsame Leitungen laufen durch.
//!
//! Lang laufende Verbindungen: Die Web-UI fragt per Polling ab (`usePolling`, alle
//! `max(5, poll_interval_secs)` s); SSE, WebSockets oder Long-Polling gibt es nicht. Die einzige
//! lange Anfrage ist `POST /api/v1/scouts/{id}/update` (bis ≈ 3 min, bis der Scout das Binary
//! installiert hat). Dabei ruht die Verbindung, ohne dass eine der Fristen läuft: Der Kopf ist
//! gelesen, der Körper leer, und geschrieben wird erst die Antwort. Ein allgemeines
//! Inaktivitäts-Timeout auf Lesen gibt es deshalb bewusst nicht.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes, HttpBody};
use axum::extract::{ConnectInfo, Request};
use axum::{Extension, Router};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};
use tokio::time::Sleep;
use tokio_rustls::TlsAcceptor;

use crate::{log, tls};

/// Grenzen je Verbindung; im Betrieb gilt [`LIMITS`], Tests setzen kürzere Fristen.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Gleichzeitige Verbindungen einschließlich laufender TLS-Handshakes.
    pub max_connections: usize,
    pub handshake_timeout: Duration,
    /// Frist für einen vollständigen Anfragekopf; zugleich Leerlauf-Timeout für Keep-Alive.
    pub header_read_timeout: Duration,
    /// Frist, bis der Anfragekörper vollständig gelesen ist.
    pub body_timeout: Duration,
    /// So lange darf das Schreiben der Antwort ohne jeden Fortschritt hängen.
    pub write_stall_timeout: Duration,
}

/// - 256 Verbindungen reichen für viele Browser (je ≈ 6) und lassen bei der üblichen Grenze von
///   1024 offenen Dateien genug Luft für Scout-Abrufe, Datenbank und Benachrichtigungen.
/// - 15 s für den Kopf sind für echte Clients reichlich und halten eine Keep-Alive-Verbindung
///   über den Abfragetakt der Web-UI (Default 10 s) offen.
pub const LIMITS: Limits = Limits {
    max_connections: 256,
    handshake_timeout: Duration::from_secs(10),
    header_read_timeout: Duration::from_secs(15),
    body_timeout: Duration::from_secs(30),
    write_stall_timeout: Duration::from_secs(60),
};

/// Höchstens so oft steht „Verbindungslimit erreicht“ im Log.
const LIMIT_WARN_INTERVAL: Duration = Duration::from_secs(60);

/// Nimmt Verbindungen an, bis `shutdown` fertig ist, und wartet dann, bis alle offenen
/// Verbindungen beendet sind (laufende Anfragen werden zu Ende bearbeitet, ruhende
/// Keep-Alive-Verbindungen sofort geschlossen). Mit `tls` spricht jede Verbindung HTTPS;
/// Klartext-HTTP bekommt dann eine Weiterleitung auf `https://`.
///
/// Handler erhalten die Absenderadresse als `ConnectInfo<SocketAddr>`.
pub async fn serve(
    listener: TcpListener,
    tls: Option<TlsAcceptor>,
    app: Router,
    limits: Limits,
    shutdown: impl Future<Output = ()>,
) {
    let body_timeout = limits.body_timeout;
    let app = app.layer(axum::middleware::map_request(
        move |request: Request| async move {
            request.map(|body| Body::new(BodyDeadline::new(body, body_timeout)))
        },
    ));
    let slots = Arc::new(Semaphore::new(limits.max_connections));
    // Wird beim Herunterfahren verworfen; `changed()` meldet das allen Verbindungen.
    let (stop, stopped) = watch::channel(());
    let mut last_warning: Option<Instant> = None;
    tokio::pin!(shutdown);
    loop {
        let slot = match slots.clone().try_acquire_owned() {
            Ok(slot) => slot,
            Err(_) => {
                if last_warning.is_none_or(|at| at.elapsed() >= LIMIT_WARN_INTERVAL) {
                    log::warn(format_args!(
                        "Verbindungslimit erreicht ({} gleichzeitig), weitere Verbindungen warten",
                        limits.max_connections
                    ));
                    last_warning = Some(Instant::now());
                }
                tokio::select! {
                    () = &mut shutdown => break,
                    slot = slots.clone().acquire_owned() => slot.expect("Semaphor bleibt offen"),
                }
            }
        };
        let (stream, peer) = tokio::select! {
            () = &mut shutdown => break,
            accepted = listener.accept() => match accepted {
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
        let (tls, app, stopped) = (tls.clone(), app.clone(), stopped.clone());
        tokio::spawn(async move {
            connection(stream, peer, tls, app, limits, stopped).await;
            drop(slot);
        });
    }
    drop(listener);
    drop(stop);
    // Alle Plätze zurück = alle Verbindungen beendet.
    let all = u32::try_from(limits.max_connections).unwrap_or(u32::MAX);
    let _ = slots.acquire_many(all).await;
}

fn is_connection_error(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    )
}

async fn connection(
    stream: TcpStream,
    peer: SocketAddr,
    tls: Option<TlsAcceptor>,
    app: Router,
    limits: Limits,
    stopped: watch::Receiver<()>,
) {
    let _ = stream.set_nodelay(true);
    match tls {
        None => http(stream, peer, app, limits, stopped).await,
        Some(acceptor) => {
            let handshake = tls::handshake(stream, &acceptor);
            if let Ok(Some(stream)) =
                tokio::time::timeout(limits.handshake_timeout, handshake).await
            {
                http(stream, peer, app, limits, stopped).await;
            }
        }
    }
}

/// HTTP/1.1 auf einer (ggf. TLS-)Verbindung. Abbrüche und Timeouts sind im Netz alltäglich
/// und werden nicht geloggt.
async fn http<I>(
    io: I,
    peer: SocketAddr,
    app: Router,
    limits: Limits,
    mut stopped: watch::Receiver<()>,
) where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let service = TowerToHyperService::new(app.layer(Extension(ConnectInfo(peer))));
    let io = TokioIo::new(WriteStall::new(io, limits.write_stall_timeout));
    let connection = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(limits.header_read_timeout)
        .serve_connection(io, service);
    tokio::pin!(connection);
    tokio::select! {
        _ = connection.as_mut() => return,
        _ = stopped.changed() => connection.as_mut().graceful_shutdown(),
    }
    let _ = connection.await;
}

// ---------------------------------------------------------------------------------------------
// Fristen

/// Anfragekörper mit Frist ab dem ersten Lesen; danach liefert er einen Fehler, und der
/// Extractor antwortet mit 400.
struct BodyDeadline<B> {
    inner: B,
    timeout: Duration,
    deadline: Option<Pin<Box<Sleep>>>,
}

impl<B> BodyDeadline<B> {
    fn new(inner: B, timeout: Duration) -> Self {
        BodyDeadline {
            inner,
            timeout,
            deadline: None,
        }
    }
}

impl<B> HttpBody for BodyDeadline<B>
where
    B: HttpBody<Data = Bytes> + Unpin,
    B::Error: Into<axum::BoxError>,
{
    type Data = Bytes;
    type Error = axum::BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<hyper::body::Frame<Bytes>, Self::Error>>> {
        let this = &mut *self;
        if let Poll::Ready(frame) = Pin::new(&mut this.inner).poll_frame(cx) {
            return Poll::Ready(frame.map(|frame| frame.map_err(Into::into)));
        }
        let timeout = this.timeout;
        let deadline = this
            .deadline
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(timeout)));
        ready!(deadline.as_mut().poll(cx));
        Poll::Ready(Some(Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "Anfragekörper nicht rechtzeitig empfangen",
        )
        .into())))
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        self.inner.size_hint()
    }
}

/// Schließt die Verbindung, wenn Schreiben `timeout` lang keinen Fortschritt macht – etwa weil
/// der Client die Antwort nicht abholt. Lesen bleibt unverändert.
struct WriteStall<T> {
    inner: T,
    timeout: Duration,
    stalled: Option<Pin<Box<Sleep>>>,
}

impl<T> WriteStall<T> {
    fn new(inner: T, timeout: Duration) -> Self {
        WriteStall {
            inner,
            timeout,
            stalled: None,
        }
    }

    /// Fortschritt setzt die Frist zurück; hängt die Operation, läuft sie (weiter).
    fn guard<R>(&mut self, cx: &mut Context<'_>, poll: Poll<io::Result<R>>) -> Poll<io::Result<R>> {
        if poll.is_ready() {
            self.stalled = None;
            return poll;
        }
        let timeout = self.timeout;
        let stalled = self
            .stalled
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(timeout)));
        ready!(stalled.as_mut().poll(cx));
        Poll::Ready(Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "Client nimmt keine Daten an",
        )))
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for WriteStall<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for WriteStall<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let poll = Pin::new(&mut self.inner).poll_write(cx, buf);
        self.guard(cx, poll)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let poll = Pin::new(&mut self.inner).poll_write_vectored(cx, bufs);
        self.guard(cx, poll)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let poll = Pin::new(&mut self.inner).poll_flush(cx);
        self.guard(cx, poll)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let poll = Pin::new(&mut self.inner).poll_shutdown(cx);
        self.guard(cx, poll)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::{get, post};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::oneshot;
    use tokio::task::JoinHandle;

    const LARGE: usize = 8 * 1024 * 1024;

    /// Kurze Fristen, damit die Tests nicht lange warten.
    fn short() -> Limits {
        Limits {
            max_connections: 16,
            handshake_timeout: Duration::from_millis(300),
            header_read_timeout: Duration::from_millis(300),
            body_timeout: Duration::from_millis(300),
            write_stall_timeout: Duration::from_millis(300),
        }
    }

    fn app() -> Router {
        Router::new()
            .route(
                "/peer",
                get(|ConnectInfo(peer): ConnectInfo<SocketAddr>| async move { peer.to_string() }),
            )
            .route("/echo", post(|body: String| async move { body }))
            .route("/large", get(|| async { vec![0u8; LARGE] }))
    }

    struct Server {
        addr: SocketAddr,
        stop: oneshot::Sender<()>,
        task: JoinHandle<()>,
    }

    impl Server {
        async fn start(limits: Limits, tls: Option<TlsAcceptor>) -> Server {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let (stop, stopped) = oneshot::channel::<()>();
            let task = tokio::spawn(serve(listener, tls, app(), limits, async {
                let _ = stopped.await;
            }));
            Server { addr, stop, task }
        }

        /// Fährt herunter; muss zügig fertig sein, auch mit ruhenden Verbindungen.
        async fn stop(self) {
            self.stop.send(()).unwrap();
            tokio::time::timeout(Duration::from_secs(5), self.task)
                .await
                .expect("Herunterfahren hängt")
                .unwrap();
        }
    }

    fn acceptor(dir: &std::path::Path) -> TlsAcceptor {
        let listen = "127.0.0.1:0".parse().unwrap();
        tls::WebTls::load(&crate::config::TlsSource::SelfSigned, dir, listen)
            .unwrap()
            .acceptor()
    }

    async fn tls_connect(addr: SocketAddr) -> tokio_rustls::client::TlsStream<TcpStream> {
        let tcp = TcpStream::connect(addr).await.unwrap();
        tokio_rustls::TlsConnector::from(Arc::new(tls::test_client_config()))
            .connect("localhost".try_into().unwrap(), tcp)
            .await
            .unwrap()
    }

    /// Liest, bis der Server die Verbindung schließt; gibt Gelesenes und Dauer zurück.
    async fn until_closed(stream: &mut (impl AsyncRead + Unpin)) -> (Vec<u8>, Duration) {
        let start = Instant::now();
        let mut data = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let read = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf))
                .await
                .expect("Verbindung bleibt offen");
            match read {
                Ok(0) | Err(_) => return (data, start.elapsed()),
                Ok(n) => data.extend_from_slice(&buf[..n]),
            }
        }
    }

    /// Liest eine Antwort mit `Content-Length` vollständig, ohne auf das Schließen zu warten.
    async fn response(stream: &mut (impl AsyncRead + Unpin)) -> String {
        let mut data = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf))
                .await
                .expect("keine Antwort")
                .unwrap();
            assert!(n > 0, "Verbindung vorzeitig geschlossen");
            data.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&data).into_owned();
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                let length = head
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .map_or(0, |n| n.parse::<usize>().unwrap());
                if body.len() >= length {
                    return text;
                }
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn closes_connections_without_complete_header() {
        let limits = short();
        let server = Server::start(limits, None).await;

        // Verbinden und schweigen.
        let mut silent = TcpStream::connect(server.addr).await.unwrap();
        let (data, elapsed) = until_closed(&mut silent).await;
        assert!(elapsed >= limits.header_read_timeout / 2, "{elapsed:?}");
        assert!(!String::from_utf8_lossy(&data).contains(" 200 "));

        // Kopf nur zur Hälfte.
        let mut partial = TcpStream::connect(server.addr).await.unwrap();
        partial
            .write_all(b"GET /peer HTTP/1.1\r\nHost: x\r\n")
            .await
            .unwrap();
        let (data, _) = until_closed(&mut partial).await;
        assert!(!String::from_utf8_lossy(&data).contains(" 200 "));

        // Keep-Alive: Antwort mit Absenderadresse, danach schließt die Leerlauf-Frist.
        let mut idle = TcpStream::connect(server.addr).await.unwrap();
        let local = idle.local_addr().unwrap();
        idle.write_all(b"GET /peer HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let text = response(&mut idle).await;
        assert!(text.starts_with("HTTP/1.1 200"), "{text}");
        assert!(text.ends_with(&local.to_string()), "{text}");
        let (data, elapsed) = until_closed(&mut idle).await;
        assert!(data.is_empty());
        assert!(elapsed >= limits.header_read_timeout / 2, "{elapsed:?}");

        // Eine ruhende Verbindung hält das Herunterfahren nicht auf.
        let mut open = TcpStream::connect(server.addr).await.unwrap();
        open.write_all(b"GET /peer HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        response(&mut open).await;
        server.stop().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn closes_silent_tls_connections() {
        let dir = tempfile::tempdir().unwrap();
        let limits = short();
        let server = Server::start(limits, Some(acceptor(dir.path()))).await;

        // Kein Handshake.
        let mut silent = TcpStream::connect(server.addr).await.unwrap();
        let (_, elapsed) = until_closed(&mut silent).await;
        assert!(elapsed >= limits.handshake_timeout / 2, "{elapsed:?}");

        // Handshake, danach nichts.
        let mut tls = tls_connect(server.addr).await;
        let (data, elapsed) = until_closed(&mut tls).await;
        assert!(data.is_empty());
        assert!(elapsed >= limits.header_read_timeout / 2, "{elapsed:?}");

        // Eine vollständige Anfrage wird weiterhin beantwortet.
        let mut tls = tls_connect(server.addr).await;
        tls.write_all(b"GET /peer HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let text = response(&mut tls).await;
        assert!(text.starts_with("HTTP/1.1 200"), "{text}");
        assert!(text.contains("\r\n\r\n127.0.0.1:"), "{text}");
        server.stop().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn limits_concurrent_connections() {
        let limits = Limits {
            max_connections: 2,
            header_read_timeout: Duration::from_secs(30),
            ..short()
        };
        let server = Server::start(limits, None).await;
        let first = TcpStream::connect(server.addr).await.unwrap();
        let _second = TcpStream::connect(server.addr).await.unwrap();

        // Die dritte wartet, bis ein Platz frei wird.
        let mut third = TcpStream::connect(server.addr).await.unwrap();
        third
            .write_all(b"GET /peer HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let mut buf = [0u8; 1];
        let early = tokio::time::timeout(Duration::from_millis(500), third.read(&mut buf)).await;
        assert!(early.is_err(), "Antwort trotz erreichtem Limit");

        drop(first);
        let text = response(&mut third).await;
        assert!(text.starts_with("HTTP/1.1 200"), "{text}");
        drop(third);
        // `_second` schweigt noch: Herunterfahren schließt sie, ohne die 30 s abzuwarten.
        server.stop().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn closes_connections_with_stalled_body() {
        let server = Server::start(short(), None).await;

        // Körper angekündigt, aber nur teilweise geschickt → 400 und Verbindung zu.
        let mut slow = TcpStream::connect(server.addr).await.unwrap();
        slow.write_all(b"POST /echo HTTP/1.1\r\nHost: x\r\nContent-Length: 100\r\n\r\nabc")
            .await
            .unwrap();
        let (data, _) = until_closed(&mut slow).await;
        let text = String::from_utf8_lossy(&data);
        assert!(text.starts_with("HTTP/1.1 400"), "{text}");

        // Große Antworten laufen durch (die Schreibfrist misst Stillstand, nicht Dauer).
        let mut eager = TcpStream::connect(server.addr).await.unwrap();
        eager
            .write_all(b"GET /large HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let (data, _) = until_closed(&mut eager).await;
        assert!(data.len() > LARGE, "{} Bytes", data.len());
        server.stop().await;
    }

    /// Holt der Client die Antwort nicht ab, endet das Schreiben nach der Frist mit einem Fehler.
    /// Über eine Pipe mit kleinem Puffer statt TCP: Loopback unter Windows puffert selbst große
    /// Antworten vollständig.
    #[tokio::test]
    async fn stalled_writes_time_out() {
        let (_client, server) = tokio::io::duplex(1024);
        let mut writer = WriteStall::new(server, Duration::from_millis(200));
        let start = Instant::now();
        let err = writer.write_all(&[0u8; 64 * 1024]).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(start.elapsed() >= Duration::from_millis(150));

        // Fortschritt setzt die Frist zurück: Ein langsamer Leser bekommt alles.
        let (mut client, server) = tokio::io::duplex(1024);
        drop(writer);
        let mut writer = WriteStall::new(server, Duration::from_millis(200));
        let reader = tokio::spawn(async move {
            let mut total = 0;
            let mut buf = [0u8; 512];
            loop {
                tokio::time::sleep(Duration::from_millis(20)).await;
                match client.read(&mut buf).await.unwrap() {
                    0 => return total,
                    n => total += n,
                }
            }
        });
        writer.write_all(&[0u8; 16 * 1024]).await.unwrap();
        writer.shutdown().await.unwrap();
        drop(writer);
        assert_eq!(reader.await.unwrap(), 16 * 1024);
    }
}
