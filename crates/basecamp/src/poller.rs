//! Ein Task pro Scout: Info abrufen, Messwerte seitenweise holen, speichern und
//! erst danach bestätigen (at-least-once). Fehler landen als `last_error` in der UI,
//! der Abstand zwischen Versuchen wächst bis maximal fünf Minuten.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fy_protocol::api::{self, AckRequest, SamplesPage};
use fy_protocol::{PROTOCOL_VERSION, ScoutInfo};
use fy_tls::Identity;
use tokio::task::AbortHandle;

use crate::client::{ClientResult, ScoutConnection};
use crate::store::Db;
use crate::{log, now_ms};

const PAGE_SIZE: u32 = 1_000;
const MAX_BACKOFF: Duration = Duration::from_secs(300);

pub struct Pollers {
    db: Db,
    identity: Arc<Identity>,
    interval: Duration,
    tasks: Mutex<HashMap<i64, AbortHandle>>,
}

enum Outcome {
    Done,
    /// Der Scout wurde gelöscht; der Task endet.
    Gone,
}

impl Pollers {
    pub fn new(db: Db, identity: Arc<Identity>, interval: Duration) -> Arc<Self> {
        Arc::new(Pollers {
            db,
            identity,
            interval,
            tasks: Mutex::new(HashMap::new()),
        })
    }

    /// Startet (oder startet neu) den Abruf eines Scouts, z. B. nach Änderung der Adresse.
    pub fn start(self: &Arc<Self>, id: i64) {
        let me = self.clone();
        let handle = tokio::spawn(async move { me.run(id).await }).abort_handle();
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
                    log::warn(format_args!("Scout {id}: {message}"));
                    let _ = self.db.write(move |s| s.record_error(id, &message)).await;
                    backoff = (backoff * 2).min(MAX_BACKOFF);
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
        Ok(Outcome::Done)
    }
}
