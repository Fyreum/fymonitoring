//! Benachrichtigungen: Texte, Formate der Dienste und Zustellung mit Wiederholungen.
//!
//! URLs von Discord und Slack (und oft auch von Webhooks) sind selbst das Geheimnis. Sie stehen
//! deshalb weder im Log noch in Fehlermeldungen – dort erscheint nur der Host.

use std::sync::Arc;
use std::time::Duration;

use hyper::Uri;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Semaphore, mpsc};

use super::http::{DeliveryError, HttpClient};
use super::store::{self, AlertEvent, Channel};
use super::{ErrorKind, Metric, Severity};
use crate::store::Db;
use crate::{BUILD, log, now_ms};

/// Pausen vor der 2., 3. und 4. Zustellung.
const RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(10),
    Duration::from_secs(60),
    Duration::from_secs(300),
];
/// Höchstens so viele Zustellungen gleichzeitig.
const PARALLEL: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    /// Beliebiger Endpunkt, bekommt JSON
    Webhook,
    /// ntfy.sh oder eigener ntfy-Server; URL des Topics
    Ntfy,
    Discord,
    Slack,
    /// Gotify-Server; URL des Servers, Token der Anwendung
    Gotify,
}

impl ChannelKind {
    pub const ALL: [ChannelKind; 5] = [
        ChannelKind::Webhook,
        ChannelKind::Ntfy,
        ChannelKind::Discord,
        ChannelKind::Slack,
        ChannelKind::Gotify,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ChannelKind::Webhook => "webhook",
            ChannelKind::Ntfy => "ntfy",
            ChannelKind::Discord => "discord",
            ChannelKind::Slack => "slack",
            ChannelKind::Gotify => "gotify",
        }
    }

    pub fn parse(s: &str) -> Option<ChannelKind> {
        ChannelKind::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    Firing,
    Resolved,
}

/// Eine Benachrichtigung, unabhängig vom Dienst.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// `firing`, `resolved` oder `test`
    pub event: &'static str,
    pub severity: Severity,
    pub title: String,
    pub text: String,
    pub alert: Option<AlertEvent>,
}

/// Zahl mit Dezimalkomma, ohne überflüssige Nullen: 90 → „90“, 96.25 → „96,3“.
fn number(v: f64, decimals: usize) -> String {
    // Kaufmännisch runden (`format!` rundet bei ,5 zur geraden Ziffer).
    let factor = 10f64.powi(decimals as i32);
    let v = (v * factor).round() / factor;
    let s = format!("{v:.decimals$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    };
    s.replace('.', ",")
}

fn value_text(metric: Metric, v: f64) -> String {
    if metric.is_percent() {
        format!("{} %", number(v, 1))
    } else {
        number(v, 2)
    }
}

/// „5 Min.“, „2 Std. 5 Min.“, „3 Tage“
pub fn duration_text(ms: i64) -> String {
    let min = (ms.max(0) + 30_000) / 60_000;
    match min {
        0 => "unter 1 Min.".into(),
        1..60 => format!("{min} Min."),
        60..2880 if min % 60 == 0 => format!("{} Std.", min / 60),
        60..2880 => format!("{} Std. {} Min.", min / 60, min % 60),
        _ => format!("{} Tagen", min / 1440),
    }
}

/// Die Bedingung in Worten, z. B. „CPU über 90 %“, „Disk /var über 90 %“ oder „offline“.
fn condition_title(e: &AlertEvent) -> String {
    match e.metric {
        Metric::Offline => "offline".into(),
        Metric::Error => match e.detail.as_deref() {
            Some(d) if ErrorKind::Certificate.matches(d) => ErrorKind::Certificate.label().into(),
            Some(d) if ErrorKind::Protocol.matches(d) => ErrorKind::Protocol.label().into(),
            _ => ErrorKind::Any.label().into(),
        },
        m => {
            let what = match (&e.subject, m) {
                (Some(mount), Metric::Disk) => format!("Disk {mount}"),
                _ => m.label().to_owned(),
            };
            format!(
                "{what} {} {}",
                e.comparison.label(),
                value_text(m, e.threshold)
            )
        }
    }
}

fn end_reason_text(reason: Option<&str>) -> &'static str {
    match reason {
        Some("rule_changed") => "Regel geändert",
        Some("rule_disabled") => "Regel deaktiviert",
        Some("rule_deleted") => "Regel gelöscht",
        Some("out_of_scope") => "Scout nicht mehr im Geltungsbereich der Regel",
        Some("vanished") => "Mount wird nicht mehr gemeldet",
        _ => "behoben",
    }
}

/// Text einer Benachrichtigung zu einem Alarm. `now` nur für laufende Dauern.
pub fn alert_message(kind: NoticeKind, e: &AlertEvent, now: i64) -> Message {
    let (event, title, text) = match kind {
        NoticeKind::Firing => {
            let text = match e.metric {
                Metric::Offline => {
                    format!("Kein Kontakt seit {}", duration_text(now - e.started_ms))
                }
                Metric::Error => format!(
                    "Abruf schlägt fehl: {}",
                    e.detail.as_deref().unwrap_or("unbekannter Fehler")
                ),
                m => {
                    let since = if e.duration_min > 0 {
                        format!(
                            ", Bedingung seit {}",
                            duration_text(e.fired_ms.max(now) - e.started_ms)
                        )
                    } else {
                        String::new()
                    };
                    format!(
                        "Aktuell {} (Schwelle {} {}{since})",
                        value_text(m, e.value.unwrap_or(e.threshold)),
                        e.comparison.label(),
                        value_text(m, e.threshold),
                    )
                }
            };
            (
                "firing",
                format!(
                    "{}: {} – {}",
                    e.severity.label(),
                    e.scout_name,
                    condition_title(e)
                ),
                text,
            )
        }
        NoticeKind::Resolved => {
            let ended = e.ended_ms.unwrap_or(now);
            let duration = duration_text(ended - e.started_ms);
            let reason = e.end_reason.as_deref();
            let text = match (reason, e.metric) {
                (Some("resolved") | None, Metric::Offline) => {
                    format!("Wieder erreichbar nach {duration}")
                }
                (Some("resolved") | None, Metric::Error) => {
                    format!("Abruf klappt wieder, Dauer {duration}")
                }
                (Some("resolved") | None, m) => format!(
                    "Wieder im Normalbereich nach {duration}: aktuell {}, Spitze {}",
                    e.value.map_or("–".into(), |v| value_text(m, v)),
                    e.peak.map_or("–".into(), |v| value_text(m, v)),
                ),
                (reason, _) => format!(
                    "Alarm beendet ({}) nach {duration}",
                    end_reason_text(reason)
                ),
            };
            (
                "resolved",
                format!("Behoben: {} – {}", e.scout_name, condition_title(e)),
                text,
            )
        }
    };
    Message {
        event,
        severity: e.severity,
        title,
        text: with_rule(&text, &e.rule_name),
        alert: Some(e.clone()),
    }
}

/// Hängt die Regel als eigenen Satz an, ohne doppelten Punkt nach „Min.“.
fn with_rule(text: &str, rule: &str) -> String {
    let text = text.trim_end();
    let dot = if text.ends_with('.') { "" } else { "." };
    format!("{text}{dot} Regel „{rule}“.")
}

pub fn test_message() -> Message {
    Message {
        event: "test",
        severity: Severity::Warning,
        title: "Testnachricht von FyMonitoring".into(),
        text: "Dieser Kanal ist eingerichtet. Alarme kommen in diesem Format an.".into(),
        alert: None,
    }
}

/// Eine fertige HTTP-Anfrage an einen Dienst.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub url: Uri,
    pub headers: Vec<(&'static str, String)>,
    pub body: Value,
}

/// Prüft eine Kanal-URL: `http(s)://host[:port]/…`, ohne Zugangsdaten in der URL.
pub fn parse_url(raw: &str) -> Result<Uri, String> {
    let uri: Uri = raw.trim().parse().map_err(|_| "ungültige URL".to_owned())?;
    match uri.scheme_str() {
        Some("http" | "https") => {}
        _ => return Err("URL muss mit https:// oder http:// beginnen".into()),
    }
    let Some(authority) = uri.authority() else {
        return Err("URL ohne Host".into());
    };
    if authority.as_str().contains('@') {
        return Err("Zugangsdaten bitte nicht in die URL schreiben, sondern als Token".into());
    }
    if authority.host().is_empty() {
        return Err("URL ohne Host".into());
    }
    Ok(uri)
}

/// Gekürzte URL für die API: Host und die letzten vier Zeichen, z. B. `https://ntfy.sh/…ts-1`.
pub fn mask_url(raw: &str) -> String {
    let Ok(uri) = raw.parse::<Uri>() else {
        return "…".into();
    };
    let scheme = uri.scheme_str().unwrap_or("https");
    let host = uri.host().unwrap_or("");
    let port = uri.port_u16().map(|p| format!(":{p}")).unwrap_or_default();
    let rest = uri.path_and_query().map_or("", |p| p.as_str());
    let rest = rest.trim_end_matches('/');
    if rest.is_empty() {
        return format!("{scheme}://{host}{port}");
    }
    let tail: String = rest
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{scheme}://{host}{port}/…{tail}")
}

fn color(m: &Message) -> u32 {
    match (m.event, m.severity) {
        ("resolved", _) => 0x30A46C,
        ("test", _) => 0x0090FF,
        (_, Severity::Critical) => 0xE5484D,
        (_, Severity::Warning) => 0xFFC53D,
    }
}

/// Baut die Anfrage für den Dienst des Kanals.
pub fn build_request(
    kind: ChannelKind,
    url: &str,
    token: Option<&str>,
    m: &Message,
) -> Result<Request, String> {
    let uri = parse_url(url)?;
    let mut headers = Vec::new();
    let req = match kind {
        ChannelKind::Webhook => {
            if let Some(token) = token {
                headers.push(("authorization", format!("Bearer {token}")));
            }
            Request {
                url: uri,
                headers,
                body: json!({
                    "event": m.event,
                    "severity": m.severity,
                    "title": m.title,
                    "message": m.text,
                    "alert": m.alert,
                    "source": "fybasecamp",
                }),
            }
        }
        ChannelKind::Ntfy => {
            // JSON an die Server-Adresse statt Text an das Topic: so gehen Umlaute im Titel.
            let path = uri.path().trim_end_matches('/');
            let (base, topic) = path.rsplit_once('/').unwrap_or(("", path));
            if topic.is_empty() {
                return Err(
                    "ntfy: URL des Topics angeben, z. B. https://ntfy.sh/mein-topic".into(),
                );
            }
            let base = format!(
                "{}://{}{base}/",
                uri.scheme_str().unwrap_or("https"),
                uri.authority().map_or("", |a| a.as_str())
            );
            if let Some(token) = token {
                headers.push(("authorization", format!("Bearer {token}")));
            }
            let (priority, tags) = match (m.event, m.severity) {
                ("resolved", _) => (3, ["white_check_mark"]),
                ("test", _) => (3, ["bell"]),
                (_, Severity::Critical) => (5, ["rotating_light"]),
                (_, Severity::Warning) => (4, ["warning"]),
            };
            Request {
                url: base.parse().map_err(|_| "ungültige URL".to_owned())?,
                headers,
                body: json!({
                    "topic": topic,
                    "title": m.title,
                    "message": m.text,
                    "priority": priority,
                    "tags": tags,
                }),
            }
        }
        ChannelKind::Discord => Request {
            url: uri,
            headers,
            body: json!({
                "username": "FyMonitoring",
                "embeds": [{
                    "title": m.title,
                    "description": m.text,
                    "color": color(m),
                }],
            }),
        },
        ChannelKind::Slack => Request {
            url: uri,
            headers,
            body: json!({
                "text": m.title,
                "attachments": [{
                    "color": format!("#{:06X}", color(m)),
                    "text": m.text,
                    "fallback": format!("{}: {}", m.title, m.text),
                }],
            }),
        },
        ChannelKind::Gotify => {
            let Some(token) = token else {
                return Err("Gotify: Token der Anwendung fehlt".into());
            };
            headers.push(("x-gotify-key", token.to_owned()));
            let base = uri.to_string();
            let url = format!("{}/message", base.trim_end_matches('/'));
            let priority = match (m.event, m.severity) {
                ("resolved", _) | ("test", _) => 4,
                (_, Severity::Critical) => 8,
                (_, Severity::Warning) => 6,
            };
            Request {
                url: url.parse().map_err(|_| "ungültige URL".to_owned())?,
                headers,
                body: json!({
                    "title": m.title,
                    "message": m.text,
                    "priority": priority,
                }),
            }
        }
    };
    Ok(req)
}

struct Job {
    channel: Channel,
    message: Arc<Message>,
}

/// Versand im Hintergrund: Benachrichtigungen landen in einer Warteschlange, jede Zustellung wird
/// bis zu viermal versucht (sofort, nach 10 s, 1 min, 5 min). Das Ergebnis steht am Kanal.
pub struct Notifier {
    queue: mpsc::UnboundedSender<Job>,
    db: Db,
    client: Arc<HttpClient>,
}

impl Notifier {
    pub fn start(db: Db) -> Result<Notifier, String> {
        let client = Arc::new(HttpClient::new()?);
        let (queue, mut rx) = mpsc::unbounded_channel::<Job>();
        let limit = Arc::new(Semaphore::new(PARALLEL));
        let (worker_db, worker_client) = (db.clone(), client.clone());
        tokio::spawn(async move {
            while let Some(job) = rx.recv().await {
                let (db, client, limit) = (worker_db.clone(), worker_client.clone(), limit.clone());
                tokio::spawn(async move { deliver(db, client, limit, job).await });
            }
        });
        Ok(Notifier { queue, db, client })
    }

    /// Benachrichtigt alle aktiven Kanäle, deren Mindest-Schwere der Alarm erreicht.
    pub async fn alert(&self, kind: NoticeKind, event: AlertEvent) {
        let message = Arc::new(alert_message(kind, &event, now_ms()));
        let channels = match self.db.read(|s| store::channels(&s.conn)).await {
            Ok(c) => c,
            Err(e) => {
                log::error(format_args!("Kanäle lesen: {e}"));
                return;
            }
        };
        for channel in channels
            .into_iter()
            .filter(|c| c.enabled && event.severity >= c.min_severity)
        {
            let _ = self.queue.send(Job {
                channel,
                message: message.clone(),
            });
        }
    }

    /// Schickt eine Testnachricht, einmal und ohne Wiederholung; der Fehlertext geht an die UI.
    pub async fn test(
        &self,
        kind: ChannelKind,
        url: &str,
        token: Option<&str>,
    ) -> Result<(), String> {
        let request = build_request(kind, url, token, &test_message())?;
        self.client.post(&request).await.map_err(|e| e.to_string())
    }
}

async fn deliver(db: Db, client: Arc<HttpClient>, limit: Arc<Semaphore>, job: Job) {
    let channel = &job.channel;
    let result = match build_request(
        channel.kind,
        &channel.url,
        channel.token.as_deref(),
        &job.message,
    ) {
        Err(e) => Err(e),
        Ok(request) => {
            let mut attempt = 0;
            loop {
                let outcome = {
                    let _permit = limit.acquire().await.expect("Semaphore offen");
                    client.post(&request).await
                };
                match outcome {
                    Ok(()) => break Ok(()),
                    Err(DeliveryError::Permanent(e)) => break Err(e),
                    Err(DeliveryError::Retry(e)) => {
                        let Some(delay) = RETRY_DELAYS.get(attempt) else {
                            break Err(e);
                        };
                        log::warn(format_args!(
                            "Kanal „{}“: {e} – neuer Versuch in {} s",
                            channel.name,
                            delay.as_secs()
                        ));
                        attempt += 1;
                        tokio::time::sleep(*delay).await;
                    }
                }
            }
        }
    };
    if let Err(e) = &result {
        log::error(format_args!(
            "Kanal „{}“: Benachrichtigung nicht zugestellt: {e}",
            channel.name
        ));
    }
    let id = channel.id;
    let now = now_ms();
    if let Err(e) = db
        .write(move |s| store::record_delivery(&s.conn, id, &result, now))
        .await
    {
        log::error(format_args!("Zustellstatus speichern: {e}"));
    }
}

/// User-Agent für ausgehende Anfragen.
pub fn user_agent() -> String {
    format!("fybasecamp/{BUILD}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    fn event(metric: Metric) -> AlertEvent {
        AlertEvent {
            id: 7,
            rule_id: Some(3),
            rule_name: "CPU dauerhaft hoch".into(),
            metric,
            severity: Severity::Critical,
            comparison: super::super::Comparison::Above,
            threshold: 90.0,
            duration_min: 10,
            scout_id: 1,
            scout_name: "web-01".into(),
            subject: None,
            started_ms: 0,
            fired_ms: 10 * MIN,
            ended_ms: None,
            end_reason: None,
            value: Some(96.25),
            peak: Some(99.0),
            detail: None,
            notified: true,
            acknowledged_ms: None,
            acknowledged_by: None,
        }
    }

    #[test]
    fn texts() {
        assert_eq!(number(90.0, 1), "90");
        assert_eq!(number(96.25, 1), "96,3");
        assert_eq!(number(1.5, 2), "1,5");
        assert_eq!(duration_text(10 * MIN), "10 Min.");
        assert_eq!(duration_text(125 * MIN), "2 Std. 5 Min.");
        assert_eq!(duration_text(3 * 1440 * MIN), "3 Tagen");

        let e = event(Metric::Cpu);
        let m = alert_message(NoticeKind::Firing, &e, 10 * MIN);
        assert_eq!(m.title, "Kritisch: web-01 – CPU über 90 %");
        assert_eq!(
            m.text,
            "Aktuell 96,3 % (Schwelle über 90 %, Bedingung seit 10 Min.). Regel „CPU dauerhaft hoch“."
        );

        let resolved = AlertEvent {
            ended_ms: Some(23 * MIN),
            end_reason: Some("resolved".into()),
            value: Some(42.0),
            ..e.clone()
        };
        let m = alert_message(NoticeKind::Resolved, &resolved, 30 * MIN);
        assert_eq!(m.title, "Behoben: web-01 – CPU über 90 %");
        assert!(
            m.text
                .starts_with("Wieder im Normalbereich nach 23 Min.: aktuell 42 %, Spitze 99 %")
        );

        let changed = AlertEvent {
            end_reason: Some("rule_changed".into()),
            ..resolved
        };
        let m = alert_message(NoticeKind::Resolved, &changed, 30 * MIN);
        assert!(
            m.text.starts_with("Alarm beendet (Regel geändert)"),
            "{}",
            m.text
        );

        let disk = AlertEvent {
            subject: Some("/var".into()),
            ..event(Metric::Disk)
        };
        assert_eq!(
            alert_message(NoticeKind::Firing, &disk, 0).title,
            "Kritisch: web-01 – Disk /var über 90 %"
        );
        let offline = AlertEvent {
            started_ms: 0,
            ..event(Metric::Offline)
        };
        let m = alert_message(NoticeKind::Firing, &offline, 6 * MIN);
        assert_eq!(m.title, "Kritisch: web-01 – offline");
        assert_eq!(
            m.text,
            "Kein Kontakt seit 6 Min. Regel „CPU dauerhaft hoch“."
        );
        let cert = AlertEvent {
            detail: Some("TLS: Zertifikat des Scouts hat sich geändert: …".into()),
            ..event(Metric::Error)
        };
        assert_eq!(
            alert_message(NoticeKind::Firing, &cert, 0).title,
            "Kritisch: web-01 – Zertifikat geändert"
        );
    }

    #[test]
    fn payloads() {
        let m = alert_message(NoticeKind::Firing, &event(Metric::Cpu), 10 * MIN);

        let r = build_request(
            ChannelKind::Webhook,
            "https://h.example/hook?x=1",
            Some("tok"),
            &m,
        )
        .unwrap();
        assert_eq!(r.url.to_string(), "https://h.example/hook?x=1");
        assert_eq!(r.headers, [("authorization", "Bearer tok".to_owned())]);
        assert_eq!(r.body["event"], "firing");
        assert_eq!(r.body["severity"], "critical");
        assert_eq!(r.body["alert"]["scout_name"], "web-01");
        assert_eq!(r.body["alert"]["metric"], "cpu");
        assert_eq!(r.body["alert"]["threshold"], 90.0);

        let r = build_request(ChannelKind::Ntfy, "https://ntfy.sh/fy-alarme", None, &m).unwrap();
        assert_eq!(r.url.to_string(), "https://ntfy.sh/");
        assert_eq!(r.body["topic"], "fy-alarme");
        assert_eq!(r.body["title"], m.title);
        assert_eq!(r.body["priority"], 5);
        assert!(r.headers.is_empty());
        let r = build_request(
            ChannelKind::Ntfy,
            "http://10.0.0.2:81/ntfy/t1/",
            Some("tk_1"),
            &m,
        )
        .unwrap();
        assert_eq!(r.url.to_string(), "http://10.0.0.2:81/ntfy/");
        assert_eq!(r.body["topic"], "t1");
        assert_eq!(r.headers, [("authorization", "Bearer tk_1".to_owned())]);

        let r = build_request(
            ChannelKind::Discord,
            "https://discord.com/api/webhooks/1/a",
            None,
            &m,
        )
        .unwrap();
        assert_eq!(r.body["embeds"][0]["title"], m.title);
        assert_eq!(r.body["embeds"][0]["color"], 0xE5484D);

        let r = build_request(
            ChannelKind::Slack,
            "https://hooks.slack.com/services/x",
            None,
            &m,
        )
        .unwrap();
        assert_eq!(r.body["text"], m.title);
        assert_eq!(r.body["attachments"][0]["color"], "#E5484D");

        let r = build_request(
            ChannelKind::Gotify,
            "https://gotify.example/",
            Some("A1"),
            &m,
        )
        .unwrap();
        assert_eq!(r.url.to_string(), "https://gotify.example/message");
        assert_eq!(r.headers, [("x-gotify-key", "A1".to_owned())]);
        assert_eq!(r.body["priority"], 8);

        let test =
            build_request(ChannelKind::Webhook, "http://h/x", None, &test_message()).unwrap();
        assert_eq!(test.body["event"], "test");
        assert!(test.body["alert"].is_null());
    }

    #[test]
    fn urls() {
        assert_eq!(
            mask_url("https://ntfy.sh/geheimes-topic"),
            "https://ntfy.sh/…opic"
        );
        assert_eq!(mask_url("http://10.0.0.1:8080"), "http://10.0.0.1:8080");
        assert_eq!(
            mask_url("https://hooks.slack.com/services/T0/B0/XYZW?a=1"),
            "https://hooks.slack.com/…?a=1"
        );
        assert!(parse_url("https://user:pw@h/x").is_err());
        assert!(parse_url("mailto:x@y").is_err());
        assert!(parse_url("https://[::1]:9/x").is_ok());
    }
}
