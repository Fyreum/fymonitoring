//! Ein Task pro Scout: Info abrufen, Messwerte seitenweise holen, speichern und
//! erst danach bestätigen (at-least-once). Fehler landen als `last_error` in der UI,
//! der Abstand zwischen Versuchen wächst bis maximal fünf Minuten. Mit `auto_update_scouts`
//! spielt der Poller am Ende eines Abrufs auch neuere Scout-Builds ein.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fy_protocol::api::{self, AckRequest, SamplesPage};
use fy_protocol::{PROTOCOL_VERSION, ScoutInfo};
use fy_tls::Identity;
use tokio::task::AbortHandle;

use crate::client::{ClientResult, ScoutConnection};
use crate::store::Db;
use crate::updates::{self, Updater};
use crate::{log, now_ms};

const PAGE_SIZE: u32 = 1_000;
const MAX_BACKOFF: Duration = Duration::from_secs(300);
/// Abstand der Versuche, während ein Scout für ein Update neu startet.
const RESTART_RETRY: Duration = Duration::from_secs(5);

pub struct Pollers {
    db: Db,
    identity: Arc<Identity>,
    updater: Arc<Updater>,
    interval: Duration,
    tasks: Mutex<HashMap<i64, AbortHandle>>,
}

enum Outcome {
    Done,
    /// Der Scout wurde gelöscht; der Task endet.
    Gone,
}

impl Pollers {
    pub fn new(
        db: Db,
        identity: Arc<Identity>,
        updater: Arc<Updater>,
        interval: Duration,
    ) -> Arc<Self> {
        Arc::new(Pollers {
            db,
            identity,
            updater,
            interval,
            tasks: Mutex::new(HashMap::new()),
        })
    }

    /// Startet (oder startet neu) den Abruf eines Scouts, z. B. nach Änderung der Adresse.
    pub fn start(self: &Arc<Self>, id: i64) {
        self.start_after(id, Duration::ZERO);
    }

    /// Wie [`Self::start`], aber erst nach `delay` – z. B. während der Scout nach einem Update
    /// neu startet.
    pub fn start_after(self: &Arc<Self>, id: i64, delay: Duration) {
        let me = self.clone();
        let handle = tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            me.run(id).await
        })
        .abort_handle();
        if let Some(old) = self.tasks().insert(id, handle) {
            old.abort();
        }
    }

    pub fn stop(&self, id: i64) {
        if let Some(handle) = self.tasks().remove(&id) {
            handle.abort();
        }
    }

    fn tasks(&self) -> std::sync::MutexGuard<'_, HashMap<i64, AbortHandle>> {
        self.tasks.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn run(self: Arc<Self>, id: i64) {
        let mut backoff = self.interval;
        loop {
            match self.poll_once(id).await {
                Ok(Outcome::Done) => backoff = self.interval,
                Ok(Outcome::Gone) => {
                    self.tasks().remove(&id);
                    return;
                }
                Err(message) => {
                    let restarting = self
                        .db
                        .read(move |s| s.restarting_for_update(id, now_ms()))
                        .await
                        .unwrap_or(false);
                    if restarting {
                        // Erwartet: Der Scout startet gerade mit dem neuen Build.
                        log::info(format_args!(
                            "Scout {id} startet für das Update neu: {message}"
                        ));
                        backoff = RESTART_RETRY.min(self.interval);
                    } else {
                        log::warn(format_args!("Scout {id}: {message}"));
                        let _ = self.db.write(move |s| s.record_error(id, &message)).await;
                        backoff = (backoff * 2).min(MAX_BACKOFF);
                    }
                }
            }
            tokio::time::sleep(backoff).await;
        }
    }

    async fn poll_once(&self, id: i64) -> ClientResult<Outcome> {
        let Some(target) = self
            .db
            .read(move |s| s.poll_target(id))
            .await
            .map_err(|e| e.to_string())?
        else {
            return Ok(Outcome::Gone);
        };

        let mut conn =
            ScoutConnection::connect(&target.address, target.fingerprint, &self.identity).await?;
        let info: ScoutInfo = conn.get_json(api::PATH_INFO).await?;
        if info.protocol != PROTOCOL_VERSION {
            return Err(format!(
                "Scout spricht Protokoll {}, dieses Basecamp {PROTOCOL_VERSION} – Update nötig",
                info.protocol
            ));
        }

        let fingerprint = conn.fingerprint;
        let Some(mut last_seq) = self
            .db
            .write(move |s| s.record_info(id, &info, fingerprint, now_ms()))
            .await
            .map_err(|e| e.to_string())?
        else {
            return Ok(Outcome::Gone);
        };

        loop {
            let page: SamplesPage = conn
                .get_json(&format!(
                    "{}?after={last_seq}&limit={PAGE_SIZE}",
                    api::PATH_SAMPLES
                ))
                .await?;
            if page.samples.is_empty() {
                break;
            }
            let has_more = page.has_more;
            last_seq = self
                .db
                .write(move |s| s.store_page(id, &page.samples))
                .await
                .map_err(|e| e.to_string())?;
            // Erst bestätigen, wenn die Daten sicher gespeichert sind.
            conn.post_json(api::PATH_ACK, &AckRequest { seq: last_seq })
                .await?;
            if !has_more {
                break;
            }
        }
        drop(conn);
        if self.updater.auto {
            self.auto_update(id).await;
        }
        Ok(Outcome::Done)
    }

    /// Spielt einen neueren Build ein, wenn das ohne Rückfrage geht (siehe `updates::auto_allowed`).
    async fn auto_update(&self, id: i64) {
        let Ok(Some(mut view)) = self.db.read(move |s| s.scout(id)).await else {
            return;
        };
        self.updater.annotate(std::slice::from_mut(&mut view)).await;
        let update = &view.update;
        let Some(build) = update.available_build.map(fy_protocol::Build) else {
            return;
        };
        if update.blocker.is_some() || !updates::auto_allowed(update, build, now_ms()) {
            return;
        }
        log::info(format_args!("Scout {id}: automatisches Update auf {build}"));
        // Eigener Task: Wird der Poller neu gestartet (z. B. „Erneut versuchen“), läuft die
        // Übertragung trotzdem zu Ende. Fehler stehen danach am Scout (update.error).
        let updater = self.updater.clone();
        tokio::spawn(async move {
            let _ = updater.update(id).await;
        });
    }
}
