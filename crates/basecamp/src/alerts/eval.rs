//! Auswertung der Regeln.
//!
//! Je Regel, Scout und Gegenstand (Mountpoint bei Disk-Regeln, sonst leer) läuft ein kleiner
//! Zustandsautomat ([`step`]):
//!
//! ```text
//! unauffällig ──Bedingung erfüllt──▶ ausstehend ──Mindestdauer erreicht──▶ ausgelöst
//!      ▲                                │                                     │
//!      └────────Bedingung verletzt──────┘      Wert mit Hysterese zurück ◀────┘
//!      └──────────────────────────── und Beruhigungszeit vorbei (behoben) ────┘
//! ```
//!
//! Messwerte werden nach ihrem Zeitstempel ausgewertet: Jedes Paar aus Regel und Scout merkt sich,
//! bis zu welchem Zeitpunkt es ausgewertet hat. Liefert ein Scout nach einem Ausfall gepufferte
//! Werte nach, laufen sie in Reihenfolge durch den Automaten. Benachrichtigt wird über Alarme, die
//! am Ende eines Durchlaufs noch laufen – was nachträglich ausgelöst und schon wieder behoben
//! war, steht nur im Verlauf.
//!
//! Zustände leben im Speicher; laufende Alarme stehen zusätzlich in der Datenbank und werden nach
//! einem Neustart übernommen. Ausstehende Bedingungen ergeben sich nach einem Neustart aus den
//! Messwerten der letzten Mindestdauer neu.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use super::notify::NoticeKind;
use super::store::{self, NewEvent, ScoutState};
use super::{Metric, Rule, RuleSignature};
use crate::store::Result;

/// So weit vor der Mindestdauer beginnt eine neue Regel mit der Auswertung.
const LOOKBACK_MS: i64 = 60_000;
/// Größere Lücken zwischen Messwerten beginnen eine ausstehende Bedingung neu.
const MAX_GAP_MS: i64 = 5 * 60_000;
/// Liefert ein Scout so lange keinen Wert mehr für einen Mount, endet dessen Alarm.
const VANISHED_MS: i64 = 10 * 60_000;
/// Höchstens so viele Messwerte je Scout und Durchlauf (nach langen Ausfällen).
const BATCH: u32 = 20_000;
const DISK_BATCH: u32 = 50_000;

/// Bedingung einer Regel mit Hysterese und Zeiten.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cond {
    pub above: bool,
    pub threshold: f64,
    /// So weit muss der Wert zurück auf die gute Seite, bevor ein Alarm als behoben gilt.
    pub hysteresis: f64,
    pub duration_ms: i64,
    /// So lange muss der Wert auf der guten Seite bleiben.
    pub clear_ms: i64,
    pub max_gap_ms: i64,
}

impl Cond {
    pub fn for_rule(rule: &Rule) -> Cond {
        let above = rule.comparison == super::Comparison::Above;
        let duration_ms = rule.duration_ms();
        let hysteresis = match rule.metric {
            Metric::Cpu | Metric::Mem | Metric::Swap => 5.0,
            Metric::Disk => 2.0,
            Metric::Load => rule.threshold * 0.1,
            Metric::Offline | Metric::Error => 0.0,
        };
        // Bei kleinen Schwellen (bzw. „unter“ nahe 100 %) höchstens die Hälfte des Abstands.
        let room = if above || !rule.metric.is_percent() {
            rule.threshold.abs()
        } else {
            100.0 - rule.threshold
        };
        Cond {
            above,
            threshold: rule.threshold,
            hysteresis: hysteresis.min(room.max(0.0) / 2.0),
            duration_ms,
            clear_ms: (duration_ms / 2).clamp(60_000, 300_000),
            max_gap_ms: MAX_GAP_MS,
        }
    }

    /// Fehler-Regeln: Wert 1 = Fehler passt, 0 = kein Fehler; behoben beim ersten fehlerfreien
    /// Abruf.
    fn for_error(rule: &Rule) -> Cond {
        Cond {
            above: true,
            threshold: 0.5,
            hysteresis: 0.0,
            duration_ms: rule.duration_ms(),
            clear_ms: 0,
            max_gap_ms: i64::MAX,
        }
    }

    pub fn breached(&self, v: f64) -> bool {
        if self.above {
            v > self.threshold
        } else {
            v < self.threshold
        }
    }

    pub fn cleared(&self, v: f64) -> bool {
        if self.above {
            v <= self.threshold - self.hysteresis
        } else {
            v >= self.threshold + self.hysteresis
        }
    }

    fn worse(&self, a: f64, b: f64) -> f64 {
        if self.above { a.max(b) } else { a.min(b) }
    }
}

/// Ein ausgelöster Alarm im Speicher.
#[derive(Debug, Clone, PartialEq)]
pub struct Firing {
    pub event_id: i64,
    pub last_ts: i64,
    pub value: f64,
    pub peak: f64,
    /// Seit wann der Wert auf der guten Seite ist.
    pub clear_since: Option<i64>,
    pub notified: bool,
    /// Wert oder Spitze haben sich seit dem letzten Schreiben geändert.
    pub dirty: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Pending { since: i64, last_ts: i64, peak: f64 },
    Firing(Firing),
}

impl Phase {
    fn last_ts(&self) -> i64 {
        match self {
            Phase::Pending { last_ts, .. } => *last_ts,
            Phase::Firing(f) => f.last_ts,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Transition {
    /// Mindestdauer erreicht. Der Aufrufer legt den Alarm an und trägt dessen ID ein.
    Fire {
        started_ms: i64,
        at_ms: i64,
        value: f64,
        peak: f64,
    },
    Resolve {
        event_id: i64,
        notified: bool,
        at_ms: i64,
        value: f64,
    },
}

/// Ein Messwert für einen Zustand (`None` = unauffällig). Werte müssen nach Zeit geordnet kommen.
pub fn step(phase: &mut Option<Phase>, c: &Cond, ts: i64, v: f64) -> Option<Transition> {
    match phase {
        None => {
            if !c.breached(v) {
                return None;
            }
            if c.duration_ms <= 0 {
                *phase = Some(Phase::Firing(Firing {
                    event_id: 0,
                    last_ts: ts,
                    value: v,
                    peak: v,
                    clear_since: None,
                    notified: false,
                    dirty: false,
                }));
                return Some(Transition::Fire {
                    started_ms: ts,
                    at_ms: ts,
                    value: v,
                    peak: v,
                });
            }
            *phase = Some(Phase::Pending {
                since: ts,
                last_ts: ts,
                peak: v,
            });
            None
        }
        Some(Phase::Pending {
            since,
            last_ts,
            peak,
        }) => {
            if !c.breached(v) {
                *phase = None;
                return None;
            }
            if ts - *last_ts > c.max_gap_ms {
                // Keine Daten dazwischen: Dauer nicht belegt, neu beginnen.
                *since = ts;
                *peak = v;
            }
            *last_ts = ts;
            *peak = c.worse(*peak, v);
            if ts - *since < c.duration_ms {
                return None;
            }
            let (started_ms, peak) = (*since, *peak);
            *phase = Some(Phase::Firing(Firing {
                event_id: 0,
                last_ts: ts,
                value: v,
                peak,
                clear_since: None,
                notified: false,
                dirty: false,
            }));
            Some(Transition::Fire {
                started_ms,
                at_ms: ts,
                value: v,
                peak,
            })
        }
        Some(Phase::Firing(f)) => {
            f.last_ts = ts;
            f.dirty |= f.value != v || c.worse(f.peak, v) != f.peak;
            f.value = v;
            f.peak = c.worse(f.peak, v);
            if !c.cleared(v) {
                f.clear_since = None;
                return None;
            }
            let since = *f.clear_since.get_or_insert(ts);
            if ts - since < c.clear_ms {
                return None;
            }
            let t = Transition::Resolve {
                event_id: f.event_id,
                notified: f.notified,
                at_ms: ts,
                value: v,
            };
            *phase = None;
            Some(t)
        }
    }
}

/// Zustand eines Paars aus Regel und Scout.
#[derive(Debug, Default)]
struct Pair {
    /// Bis hierher (Zeitstempel der Messwerte) ist ausgewertet.
    cursor: i64,
    /// Je Gegenstand (Mountpoint oder leer)
    subjects: HashMap<String, Phase>,
}

impl Pair {
    fn new(now: i64, rule: &Rule) -> Pair {
        Pair {
            cursor: now - rule.duration_ms() - LOOKBACK_MS,
            subjects: HashMap::new(),
        }
    }
}

/// Zu verschickende Benachrichtigungen: Alarm-ID und Art.
pub type Notices = Vec<(i64, NoticeKind)>;

pub struct Engine {
    /// Start des Basecamps: „offline“ zählt frühestens ab hier, sonst wäre nach jedem Neustart
    /// jeder Scout kurz offline.
    started_ms: i64,
    /// Abfragetakt; „offline“ greift frühestens nach drei verpassten Abfragen.
    poll_ms: i64,
    initialized: bool,
    /// Ausgewertete Regeln mit ihrer Signatur beim letzten Durchlauf.
    rules: HashMap<i64, RuleSignature>,
    pairs: HashMap<(i64, i64), Pair>,
}

impl Engine {
    pub fn new(started_ms: i64, poll_ms: i64) -> Engine {
        Engine {
            started_ms,
            poll_ms,
            initialized: false,
            rules: HashMap::new(),
            pairs: HashMap::new(),
        }
    }

    /// Vergisst den Zustand im Speicher; der nächste Durchlauf baut ihn wie nach einem Neustart
    /// aus der Datenbank neu auf (laufende Alarme übernehmen, Messwerte der letzten Mindestdauer
    /// erneut auswerten). Nötig, wenn ein Durchlauf zurückgerollt wurde.
    pub fn reset(&mut self) {
        self.initialized = false;
        self.rules.clear();
        self.pairs.clear();
    }

    /// Ein Durchlauf über alle Regeln und Scouts. Schreibt Alarme in die Datenbank (der Aufrufer
    /// hält eine Transaktion) und liefert, worüber benachrichtigt werden soll.
    pub fn tick(&mut self, conn: &Connection, now: i64) -> Result<Notices> {
        let rules = store::rules(conn)?;
        let scouts = store::scout_states(conn)?;
        let by_id: HashMap<i64, &Rule> = rules.iter().map(|r| (r.id, r)).collect();
        let mut out = Notices::new();

        if !self.initialized {
            self.restore(conn, &by_id, &scouts, now, &mut out)?;
            self.initialized = true;
        }

        // Gelöschte, deaktivierte oder in der Bedingung geänderte Regeln beginnen von vorn.
        let known: Vec<(i64, RuleSignature)> = self.rules.drain().collect();
        for (id, signature) in known {
            let reason = match by_id.get(&id) {
                None => Some("rule_deleted"),
                Some(r) if !r.enabled => Some("rule_disabled"),
                Some(r) if r.signature() != signature => Some("rule_changed"),
                Some(_) => None,
            };
            match reason {
                Some(reason) => self.close_where(conn, now, reason, &mut out, |r, _| r == id)?,
                None => {
                    self.rules.insert(id, signature);
                }
            }
        }
        for rule in rules.iter().filter(|r| r.enabled) {
            self.rules
                .entry(rule.id)
                .or_insert_with(|| rule.signature());
        }

        // Alarme gelöschter Scouts hat die Datenbank schon mitgelöscht.
        let scout_ids: HashSet<i64> = scouts.iter().map(|s| s.id).collect();
        self.pairs.retain(|(_, scout), _| scout_ids.contains(scout));

        for scout in &scouts {
            self.eval_scout(conn, scout, &rules, now, &mut out)?;
        }
        Ok(out)
    }

    /// Übernimmt nach dem Start die laufenden Alarme aus der Datenbank.
    fn restore(
        &mut self,
        conn: &Connection,
        rules: &HashMap<i64, &Rule>,
        scouts: &[ScoutState],
        now: i64,
        out: &mut Notices,
    ) -> Result<()> {
        for event in store::active_events(conn)? {
            let rule = event.rule_id.and_then(|id| rules.get(&id).copied());
            let scout = scouts.iter().find(|s| s.id == event.scout_id);
            let reason = match (rule, scout) {
                (None, _) => Some("rule_deleted"),
                (Some(r), _) if !r.enabled => Some("rule_disabled"),
                (Some(r), Some(s)) if !r.scope.matches(s.id, &s.tags) => Some("out_of_scope"),
                _ => None,
            };
            let (Some(rule), None) = (rule, reason) else {
                store::end_event(conn, event.id, now, reason.unwrap_or("rule_changed"), None)?;
                if event.notified {
                    out.push((event.id, NoticeKind::Resolved));
                }
                continue;
            };
            self.rules.insert(rule.id, rule.signature());
            let pair = self
                .pairs
                .entry((rule.id, event.scout_id))
                .or_insert_with(|| Pair::new(now, rule));
            let value = event.value.unwrap_or(0.0);
            let previous = pair.subjects.insert(
                event.subject,
                Phase::Firing(Firing {
                    event_id: event.id,
                    last_ts: now,
                    value,
                    peak: event.peak.unwrap_or(value),
                    clear_since: None,
                    notified: event.notified,
                    dirty: false,
                }),
            );
            // Doppelt (sollte nicht vorkommen): den älteren beenden.
            if let Some(Phase::Firing(old)) = previous {
                store::end_event(conn, old.event_id, now, "rule_changed", None)?;
            }
        }
        Ok(())
    }

    /// Beendet alle Alarme der Paare, auf die `matches(regel, scout)` zutrifft, und vergisst sie.
    fn close_where(
        &mut self,
        conn: &Connection,
        now: i64,
        reason: &str,
        out: &mut Notices,
        matches: impl Fn(i64, i64) -> bool,
    ) -> Result<()> {
        let keys: Vec<(i64, i64)> = self
            .pairs
            .keys()
            .filter(|(r, s)| matches(*r, *s))
            .copied()
            .collect();
        for key in keys {
            let Some(pair) = self.pairs.remove(&key) else {
                continue;
            };
            for phase in pair.subjects.into_values() {
                if let Phase::Firing(f) = phase {
                    store::end_event(conn, f.event_id, now, reason, None)?;
                    if f.notified {
                        out.push((f.event_id, NoticeKind::Resolved));
                    }
                }
            }
        }
        Ok(())
    }

    fn eval_scout(
        &mut self,
        conn: &Connection,
        scout: &ScoutState,
        rules: &[Rule],
        now: i64,
        out: &mut Notices,
    ) -> Result<()> {
        let in_scope: Vec<&Rule> = rules
            .iter()
            .filter(|r| r.enabled && r.scope.matches(scout.id, &scout.tags))
            .collect();
        let active: HashSet<i64> = in_scope.iter().map(|r| r.id).collect();
        self.close_where(conn, now, "out_of_scope", out, |r, s| {
            s == scout.id && !active.contains(&r)
        })?;
        for rule in &in_scope {
            self.pairs
                .entry((rule.id, scout.id))
                .or_insert_with(|| Pair::new(now, rule));
        }

        let sample_rules: Vec<&Rule> = in_scope
            .iter()
            .copied()
            .filter(|r| r.metric.has_threshold() && r.metric != Metric::Disk)
            .collect();
        if let Some(from) = self.min_cursor(&sample_rules, scout.id) {
            let points = store::points(conn, scout.id, from, BATCH)?;
            let latest = points.last().map(|p| p.ts_ms);
            for rule in &sample_rules {
                let pair = self.pair(rule.id, scout.id);
                let cond = Cond::for_rule(rule);
                let cursor = pair.cursor;
                let series = points
                    .iter()
                    .filter(|p| p.ts_ms > cursor)
                    .filter_map(|p| p.get(rule.metric).map(|v| (p.ts_ms, v)));
                let target = Target {
                    rule,
                    scout_id: scout.id,
                    subject: "",
                    cond: &cond,
                };
                process(conn, &target, pair, series, out)?;
                if let Some(latest) = latest {
                    pair.cursor = pair.cursor.max(latest);
                }
            }
        }

        let disk_rules: Vec<&Rule> = in_scope
            .iter()
            .copied()
            .filter(|r| r.metric == Metric::Disk)
            .collect();
        if let Some(from) = self.min_cursor(&disk_rules, scout.id) {
            let points = store::disk_points(conn, scout.id, from, DISK_BATCH)?;
            let latest = points.last().map(|p| p.ts_ms);
            for rule in &disk_rules {
                let pair = self.pair(rule.id, scout.id);
                let cond = Cond::for_rule(rule);
                let cursor = pair.cursor;
                let mut mounts: Vec<&str> = points
                    .iter()
                    .filter(|p| p.ts_ms > cursor)
                    .filter(|p| rule.mount.as_deref().is_none_or(|m| m == p.mount))
                    .map(|p| p.mount.as_str())
                    .collect();
                mounts.sort_unstable();
                mounts.dedup();
                for mount in mounts {
                    let series = points
                        .iter()
                        .filter(|p| p.ts_ms > cursor && p.mount == mount)
                        .map(|p| (p.ts_ms, p.used_pct));
                    let target = Target {
                        rule,
                        scout_id: scout.id,
                        subject: mount,
                        cond: &cond,
                    };
                    process(conn, &target, pair, series, out)?;
                }
                if let Some(latest) = latest {
                    pair.cursor = pair.cursor.max(latest);
                    // Mounts, die nicht mehr gemeldet werden (ausgehängt), beenden ihren Alarm.
                    let gone: Vec<String> = pair
                        .subjects
                        .iter()
                        .filter(|(_, phase)| phase.last_ts() < latest - VANISHED_MS)
                        .map(|(mount, _)| mount.clone())
                        .collect();
                    for mount in gone {
                        if let Some(Phase::Firing(f)) = pair.subjects.remove(&mount) {
                            store::end_event(conn, f.event_id, latest, "vanished", None)?;
                            if f.notified {
                                out.push((f.event_id, NoticeKind::Resolved));
                            }
                        }
                    }
                }
            }
        }

        let (poll_ms, started_ms) = (self.poll_ms, self.started_ms);
        for rule in &in_scope {
            let pair = self.pair(rule.id, scout.id);
            match rule.metric {
                Metric::Offline => {
                    eval_offline(conn, rule, scout, pair, now, (poll_ms, started_ms), out)?
                }
                Metric::Error => eval_error(conn, rule, scout, pair, now, out)?,
                _ => {}
            }
        }

        // Laufende Alarme: Werte schreiben, Auslösen melden, Behobenes melden.
        for rule in &in_scope {
            let pair = self.pair(rule.id, scout.id);
            for phase in pair.subjects.values_mut() {
                let Phase::Firing(f) = phase else { continue };
                if f.dirty {
                    store::update_event(conn, f.event_id, f.value, f.peak, None)?;
                    f.dirty = false;
                }
                if !f.notified && rule.notify {
                    store::set_notified(conn, f.event_id)?;
                    f.notified = true;
                    out.push((f.event_id, NoticeKind::Firing));
                }
            }
        }
        Ok(())
    }

    fn min_cursor(&self, rules: &[&Rule], scout: i64) -> Option<i64> {
        rules
            .iter()
            .filter_map(|r| self.pairs.get(&(r.id, scout)).map(|p| p.cursor))
            .min()
    }

    fn pair(&mut self, rule: i64, scout: i64) -> &mut Pair {
        self.pairs.entry((rule, scout)).or_default()
    }
}

/// Regel, Scout und Gegenstand eines Automaten.
struct Target<'a> {
    rule: &'a Rule,
    scout_id: i64,
    subject: &'a str,
    cond: &'a Cond,
}

/// Führt eine Wertereihe durch den Automaten eines Gegenstands und schreibt Übergänge.
fn process(
    conn: &Connection,
    target: &Target<'_>,
    pair: &mut Pair,
    series: impl Iterator<Item = (i64, f64)>,
    out: &mut Notices,
) -> Result<()> {
    let Target {
        rule,
        scout_id,
        subject,
        cond,
    } = *target;
    let mut phase = pair.subjects.remove(subject);
    for (ts, v) in series {
        match step(&mut phase, cond, ts, v) {
            Some(Transition::Fire {
                started_ms,
                at_ms,
                value,
                peak,
            }) => {
                let id = store::insert_event(
                    conn,
                    &NewEvent {
                        rule,
                        scout_id,
                        subject,
                        started_ms,
                        fired_ms: at_ms,
                        value,
                        peak,
                        detail: None,
                    },
                )?;
                if let Some(Phase::Firing(f)) = &mut phase {
                    f.event_id = id;
                }
            }
            Some(Transition::Resolve {
                event_id,
                notified,
                at_ms,
                value,
            }) => {
                store::end_event(conn, event_id, at_ms, "resolved", Some(value))?;
                if notified {
                    out.push((event_id, NoticeKind::Resolved));
                }
            }
            None => {}
        }
    }
    if let Some(phase) = phase {
        pair.subjects.insert(subject.to_owned(), phase);
    }
    Ok(())
}

fn eval_offline(
    conn: &Connection,
    rule: &Rule,
    scout: &ScoutState,
    pair: &mut Pair,
    now: i64,
    (poll_ms, started_ms): (i64, i64),
    out: &mut Notices,
) -> Result<()> {
    let contact = scout.last_contact_ms.unwrap_or(scout.added_ms);
    let limit = rule.duration_ms().max(3 * poll_ms);
    let phase = pair.subjects.remove("");
    // Die Schonfrist nach dem Start gilt nur für neue Alarme. Ein nach dem Neustart übernommener
    // Alarm zählt allein mit dem letzten Kontakt – sonst wäre er sofort „behoben“ und feuerte nach
    // Ablauf der Frist erneut.
    let since = if matches!(phase, Some(Phase::Firing(_))) {
        contact
    } else {
        contact.max(started_ms)
    };
    let offline = now - since > limit;
    let minutes = ((now - contact).max(0) / 60_000) as f64;
    match (phase, offline) {
        (Some(Phase::Firing(mut f)), true) => {
            f.dirty |= f.value != minutes;
            f.value = minutes;
            f.peak = minutes;
            f.last_ts = now;
            pair.subjects.insert(String::new(), Phase::Firing(f));
        }
        (Some(Phase::Firing(f)), false) => {
            store::end_event(conn, f.event_id, now, "resolved", Some(f.value))?;
            if f.notified {
                out.push((f.event_id, NoticeKind::Resolved));
            }
        }
        (_, true) => {
            let id = store::insert_event(
                conn,
                &NewEvent {
                    rule,
                    scout_id: scout.id,
                    subject: "",
                    started_ms: contact,
                    fired_ms: now,
                    value: minutes,
                    peak: minutes,
                    detail: scout.last_error.as_deref(),
                },
            )?;
            pair.subjects.insert(
                String::new(),
                Phase::Firing(Firing {
                    event_id: id,
                    last_ts: now,
                    value: minutes,
                    peak: minutes,
                    clear_since: None,
                    notified: false,
                    dirty: false,
                }),
            );
        }
        (_, false) => {}
    }
    Ok(())
}

fn eval_error(
    conn: &Connection,
    rule: &Rule,
    scout: &ScoutState,
    pair: &mut Pair,
    now: i64,
    out: &mut Notices,
) -> Result<()> {
    let kind = rule.error_kind.unwrap_or(super::ErrorKind::Any);
    let error = scout.last_error.as_deref().filter(|e| kind.matches(e));
    let cond = Cond::for_error(rule);
    let mut phase = pair.subjects.remove("");
    match step(
        &mut phase,
        &cond,
        now,
        if error.is_some() { 1.0 } else { 0.0 },
    ) {
        Some(Transition::Fire {
            started_ms, at_ms, ..
        }) => {
            let id = store::insert_event(
                conn,
                &NewEvent {
                    rule,
                    scout_id: scout.id,
                    subject: "",
                    started_ms,
                    fired_ms: at_ms,
                    value: 1.0,
                    peak: 1.0,
                    detail: error,
                },
            )?;
            if let Some(Phase::Firing(f)) = &mut phase {
                f.event_id = id;
            }
        }
        Some(Transition::Resolve {
            event_id, notified, ..
        }) => {
            store::end_event(conn, event_id, now, "resolved", Some(0.0))?;
            if notified {
                out.push((event_id, NoticeKind::Resolved));
            }
        }
        None => {
            // Die Meldung kann sich ändern (z. B. erst Zeitüberschreitung, dann abgelehnt).
            if let (Some(Phase::Firing(f)), Some(error)) = (&phase, error) {
                store::update_event(conn, f.event_id, 1.0, 1.0, Some(error))?;
            }
        }
    }
    if let Some(phase) = phase {
        pair.subjects.insert(String::new(), phase);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use rusqlite::params;

    use super::*;
    use crate::alerts::store::{AlertEvent, EventQuery, EventState};
    use crate::alerts::{Comparison, ErrorKind, Scope, Severity};
    use crate::store::Store;

    const MIN: i64 = 60_000;

    fn cond(duration_min: i64) -> Cond {
        Cond {
            above: true,
            threshold: 90.0,
            hysteresis: 5.0,
            duration_ms: duration_min * MIN,
            clear_ms: 5 * MIN,
            max_gap_ms: MAX_GAP_MS,
        }
    }

    /// Schickt Werte im Minutentakt ab `start` durch den Automaten.
    fn run(
        phase: &mut Option<Phase>,
        c: &Cond,
        start: i64,
        values: &[f64],
    ) -> Vec<(i64, Transition)> {
        values
            .iter()
            .enumerate()
            .filter_map(|(i, &v)| {
                let ts = start + i as i64 * MIN;
                step(phase, c, ts, v).map(|t| (ts, t))
            })
            .collect()
    }

    #[test]
    fn fires_after_duration_and_resets_on_dip() {
        let c = cond(10);
        let mut phase = None;
        assert!(
            run(&mut phase, &c, 0, &[95.0; 10]).is_empty(),
            "erst nach 10 Min."
        );
        assert!(matches!(phase, Some(Phase::Pending { since: 0, .. })));
        let t = run(&mut phase, &c, 10 * MIN, &[97.0]);
        assert_eq!(
            t,
            [(
                10 * MIN,
                Transition::Fire {
                    started_ms: 0,
                    at_ms: 10 * MIN,
                    value: 97.0,
                    peak: 97.0
                }
            )]
        );

        // Ein Wert unter der Schwelle beginnt die Dauer neu.
        let mut phase = None;
        let mut values = vec![95.0; 6];
        values.push(80.0);
        values.extend([95.0; 10]);
        assert!(run(&mut phase, &c, 0, &values).is_empty());
        assert!(matches!(phase, Some(Phase::Pending { since, .. }) if since == 7 * MIN));
    }

    #[test]
    fn resolves_with_hysteresis_and_clear_time() {
        let c = cond(0);
        let mut phase = None;
        assert!(matches!(
            run(&mut phase, &c, 0, &[91.0])[..],
            [(0, Transition::Fire { .. })]
        ));
        // Zwischen 85 und 90: noch kein „behoben“, die Spitze bleibt.
        assert!(run(&mut phase, &c, MIN, &[89.0, 88.0, 99.0, 87.0]).is_empty());
        let Some(Phase::Firing(f)) = &phase else {
            panic!("{phase:?}")
        };
        assert_eq!((f.peak, f.value, f.clear_since), (99.0, 87.0, None));

        // Unter 85, aber Beruhigungszeit (5 Min.) unterbrochen
        assert!(run(&mut phase, &c, 10 * MIN, &[80.0, 80.0, 80.0, 86.0]).is_empty());
        // dann durchgehend: behoben nach 5 Min. ab dem ersten guten Wert
        let t = run(&mut phase, &c, 20 * MIN, &[80.0; 6]);
        assert!(
            matches!(t[..], [(at, Transition::Resolve { value: 80.0, .. })] if at == 25 * MIN),
            "{t:?}"
        );
        assert_eq!(phase, None);
    }

    #[test]
    fn below_and_gaps() {
        let c = Cond {
            above: false,
            threshold: 10.0,
            ..cond(2)
        };
        let mut phase = None;
        let t = run(&mut phase, &c, 0, &[5.0, 4.0, 3.0]);
        assert!(
            matches!(t[..], [(_, Transition::Fire { peak: 3.0, .. })]),
            "{t:?}"
        );

        // Eine Lücke von mehr als 5 Min. zählt nicht als erfüllte Dauer.
        let c = cond(10);
        let mut phase = None;
        assert!(step(&mut phase, &c, 0, 95.0).is_none());
        assert!(step(&mut phase, &c, 11 * MIN, 95.0).is_none(), "Lücke");
        assert!(step(&mut phase, &c, 15 * MIN, 95.0).is_none());
        assert!(step(&mut phase, &c, 19 * MIN, 95.0).is_none());
        assert!(
            matches!(step(&mut phase, &c, 21 * MIN, 95.0), Some(Transition::Fire { started_ms, .. }) if started_ms == 11 * MIN)
        );
    }

    // -----------------------------------------------------------------------------------------
    // Engine gegen eine echte Datenbank

    struct World {
        _dir: tempfile::TempDir,
        store: Store,
        engine: Engine,
    }

    const T0: i64 = 1_700_000_000_000;
    const POLL: i64 = 10_000;

    impl World {
        fn new() -> World {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(&dir.path().join("b.db")).unwrap();
            store.conn.execute("DELETE FROM alert_rules", []).unwrap();
            World {
                _dir: dir,
                store,
                engine: Engine::new(T0, POLL),
            }
        }

        fn scout(&self, tags: &[&str]) -> i64 {
            let tags: Vec<String> = tags.iter().map(|t| t.to_string()).collect();
            let id = self
                .store
                .add_scout(
                    &format!("s{}:1", tags.len() * 100 + rand_id()),
                    None,
                    None,
                    &tags,
                    0,
                )
                .unwrap();
            self.contact(id, T0);
            id
        }

        fn contact(&self, scout: i64, ts: i64) {
            self.store
                .conn
                .execute(
                    "UPDATE scouts SET last_contact_ms = ?2 WHERE id = ?1",
                    params![scout, ts],
                )
                .unwrap();
        }

        fn rule(&self, metric: Metric, threshold: f64, duration_min: u32, scope: Scope) -> i64 {
            store::insert_rule(
                &self.store.conn,
                &Rule {
                    id: 0,
                    name: format!("{metric:?}"),
                    metric,
                    mount: None,
                    error_kind: (metric == Metric::Error).then_some(ErrorKind::Any),
                    comparison: Comparison::Above,
                    threshold,
                    duration_min,
                    scope,
                    severity: Severity::Critical,
                    enabled: true,
                    notify: true,
                    created_ms: 0,
                    updated_ms: 0,
                },
                0,
            )
            .unwrap()
        }

        /// CPU-Werte im 10-s-Takt ab `from`.
        fn cpu(&self, scout: i64, from: i64, values: &[f64]) {
            for (i, v) in values.iter().enumerate() {
                self.store
                    .conn
                    .execute(
                        "INSERT INTO samples (scout_id, ts_ms, cpu_pct, cores, mem_total, mem_used,
                            mem_available, swap_total, swap_used, load1, net_rx, net_tx)
                         VALUES (?1, ?2, ?3, 4, 100, 50, 50, 0, 0, 1.0, 0, 0)",
                        params![scout, from + i as i64 * 10_000, v],
                    )
                    .unwrap();
            }
        }

        fn disk(&self, scout: i64, ts: i64, mount: &str, used_pct: i64) {
            self.store
                .conn
                .execute(
                    "INSERT INTO disk_samples (scout_id, ts_ms, mount, fs_type, total, used, available)
                     VALUES (?1, ?2, ?3, 'ext4', 100, ?4, ?5)",
                    params![scout, ts, mount, used_pct, 100 - used_pct],
                )
                .unwrap();
        }

        fn tick(&mut self, now: i64) -> Notices {
            let tx = self.store.conn.transaction().unwrap();
            let out = self.engine.tick(&tx, now).unwrap();
            tx.commit().unwrap();
            out
        }

        fn events(&self) -> Vec<AlertEvent> {
            let mut events = store::events(
                &self.store.conn,
                &EventQuery {
                    state: EventState::All,
                    limit: 100,
                    ..Default::default()
                },
            )
            .unwrap();
            events.sort_by_key(|e| e.id);
            events
        }
    }

    fn rand_id() -> usize {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        N.fetch_add(1, Ordering::Relaxed)
    }

    fn kinds(n: &Notices) -> Vec<NoticeKind> {
        n.iter().map(|(_, k)| *k).collect()
    }

    #[test]
    fn engine_fires_and_resolves_by_sample_time() {
        let mut w = World::new();
        let scout = w.scout(&[]);
        w.rule(Metric::Cpu, 90.0, 2, Scope::All);
        // 5 Min. Last; ausgewertet wird ab Mindestdauer + 1 Min. vor jetzt.
        w.cpu(scout, T0 - 5 * MIN, &[95.0; 31]);
        let out = w.tick(T0);
        assert_eq!(kinds(&out), [NoticeKind::Firing]);
        let e = &w.events()[0];
        assert_eq!(
            e.started_ms,
            T0 - 3 * MIN + 10_000,
            "erster Wert im Fenster"
        );
        assert_eq!(e.fired_ms, T0 - MIN + 10_000);
        assert_eq!((e.ended_ms, e.value, e.notified), (None, Some(95.0), true));
        assert!(w.tick(T0 + 10_000).is_empty(), "kein zweites Mal");

        // Wieder normal: behoben erst nach der Beruhigungszeit (1 Min. bei 2 Min. Dauer).
        w.cpu(scout, T0 + 10_000, &[20.0; 6]);
        assert!(w.tick(T0 + MIN).is_empty());
        w.cpu(scout, T0 + 70_000, &[20.0; 2]);
        let out = w.tick(T0 + 90_000);
        assert_eq!(kinds(&out), [NoticeKind::Resolved]);
        let e = &w.events()[0];
        assert_eq!(e.ended_ms, Some(T0 + 70_000), "Zeitstempel des Messwerts");
        assert_eq!(
            (e.end_reason.as_deref(), e.value),
            (Some("resolved"), Some(20.0))
        );
    }

    #[test]
    fn buffered_data_after_outage() {
        let mut w = World::new();
        let scout = w.scout(&[]);
        w.rule(Metric::Cpu, 90.0, 2, Scope::All);
        w.cpu(scout, T0 - MIN, &[10.0; 7]);
        assert!(w.tick(T0).is_empty());

        // 30 Min. Funkstille, dann kommt alles auf einmal: Last von 1 bis 15 Min., danach ruhig.
        let mut values = vec![10.0; 6];
        values.extend([95.0; 84]);
        values.extend([10.0; 90]);
        w.cpu(scout, T0 + 10_000, &values);
        let out = w.tick(T0 + 31 * MIN);
        assert!(
            out.is_empty(),
            "längst behoben: nur Verlauf, keine Nachricht"
        );
        let e = &w.events()[0];
        assert_eq!(
            e.started_ms,
            T0 + 70_000,
            "Beginn nach Messzeit, nicht Ankunft"
        );
        assert!(e.ended_ms.is_some() && !e.notified);

        // Läuft die Last bis zum Schluss, wird nachträglich gemeldet.
        w.cpu(scout, T0 + 32 * MIN, &[95.0; 30]);
        let out = w.tick(T0 + 40 * MIN);
        assert_eq!(kinds(&out), [NoticeKind::Firing]);
    }

    #[test]
    fn offline_with_startup_grace() {
        let mut w = World::new();
        let scout = w.scout(&[]);
        w.contact(scout, T0 - 60 * MIN);
        w.rule(Metric::Offline, 0.0, 5, Scope::All);
        assert!(w.tick(T0 + MIN).is_empty(), "nicht direkt nach dem Start");
        let out = w.tick(T0 + 6 * MIN);
        assert_eq!(kinds(&out), [NoticeKind::Firing]);
        let e = &w.events()[0];
        assert_eq!((e.started_ms, e.value), (T0 - 60 * MIN, Some(66.0)));
        assert!(w.tick(T0 + 7 * MIN).is_empty());
        w.contact(scout, T0 + 8 * MIN);
        assert_eq!(kinds(&w.tick(T0 + 8 * MIN)), [NoticeKind::Resolved]);
        assert_eq!(w.events()[0].ended_ms, Some(T0 + 8 * MIN));
    }

    #[test]
    fn scope_by_tag_and_scout() {
        let mut w = World::new();
        let prod = w.scout(&["prod"]);
        let dev = w.scout(&["dev"]);
        w.rule(Metric::Cpu, 50.0, 0, Scope::Tag("prod".into()));
        w.rule(Metric::Cpu, 80.0, 0, Scope::Scout(dev));
        w.cpu(prod, T0 - 30_000, &[60.0; 3]);
        w.cpu(dev, T0 - 30_000, &[60.0; 3]);
        assert_eq!(kinds(&w.tick(T0)), [NoticeKind::Firing]);
        assert_eq!(w.events()[0].scout_id, prod);

        // prod verliert den Tag: Alarm endet (mit Nachricht, weil gemeldet).
        w.store
            .update_scout(
                prod,
                &crate::store::ScoutPatch {
                    tags: Some(vec!["dev".into()]),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(kinds(&w.tick(T0 + 10_000)), [NoticeKind::Resolved]);
        assert_eq!(w.events()[0].end_reason.as_deref(), Some("out_of_scope"));
    }

    #[test]
    fn rule_changes_restart_evaluation() {
        let mut w = World::new();
        let scout = w.scout(&[]);
        let id = w.rule(Metric::Cpu, 50.0, 0, Scope::All);
        w.cpu(scout, T0 - 30_000, &[60.0; 3]);
        assert_eq!(kinds(&w.tick(T0)), [NoticeKind::Firing]);

        // Umbenennen und Schwere ändern nichts am laufenden Alarm …
        let mut rule = store::rule(&w.store.conn, id).unwrap().unwrap();
        rule.name = "neu".into();
        rule.severity = Severity::Warning;
        store::update_rule(&w.store.conn, &rule, 1).unwrap();
        assert!(w.tick(T0 + 10_000).is_empty());
        // … eine neue Schwelle schon.
        rule.threshold = 70.0;
        store::update_rule(&w.store.conn, &rule, 2).unwrap();
        assert_eq!(kinds(&w.tick(T0 + 20_000)), [NoticeKind::Resolved]);
        assert_eq!(w.events()[0].end_reason.as_deref(), Some("rule_changed"));

        // Löschen beendet ebenfalls; der Verlauf behält den Namen.
        rule.threshold = 10.0;
        store::update_rule(&w.store.conn, &rule, 3).unwrap();
        w.cpu(scout, T0 + 30_000, &[60.0]);
        assert_eq!(kinds(&w.tick(T0 + 30_000)), [NoticeKind::Firing]);
        store::delete_rule(&w.store.conn, id).unwrap();
        assert_eq!(kinds(&w.tick(T0 + 40_000)), [NoticeKind::Resolved]);
        let e = &w.events()[1];
        assert_eq!(
            (e.rule_id, e.rule_name.as_str(), e.end_reason.as_deref()),
            (None, "neu", Some("rule_deleted"))
        );
    }

    #[test]
    fn recreated_rule_gets_fresh_id_and_state() {
        let mut w = World::new();
        let scout = w.scout(&[]);
        let old = w.rule(Metric::Cpu, 50.0, 0, Scope::All);
        w.cpu(scout, T0 - 30_000, &[60.0; 3]);
        assert_eq!(kinds(&w.tick(T0)), [NoticeKind::Firing]);

        // Löschen und gleich lautend neu anlegen, bevor die Auswertung wieder läuft.
        store::delete_rule(&w.store.conn, old).unwrap();
        let new = w.rule(Metric::Cpu, 50.0, 0, Scope::All);
        assert_ne!(
            new, old,
            "IDs gelöschter Regeln werden nicht wiederverwendet"
        );
        w.cpu(scout, T0 + 5_000, &[60.0]);
        let mut notices = kinds(&w.tick(T0 + 10_000));
        notices.sort_by_key(|k| format!("{k:?}"));
        assert_eq!(notices, [NoticeKind::Firing, NoticeKind::Resolved]);
        let events = w.events();
        let ended: Vec<_> = events.iter().filter(|e| e.ended_ms.is_some()).collect();
        let active: Vec<_> = events.iter().filter(|e| e.ended_ms.is_none()).collect();
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].end_reason.as_deref(), Some("rule_deleted"));
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].rule_id, Some(new));
    }

    #[test]
    fn disk_per_mount_and_vanished_mounts() {
        let mut w = World::new();
        let scout = w.scout(&[]);
        w.rule(Metric::Disk, 90.0, 0, Scope::All);
        w.disk(scout, T0 - 10_000, "/", 50);
        w.disk(scout, T0 - 10_000, "/data", 95);
        assert_eq!(kinds(&w.tick(T0)), [NoticeKind::Firing]);
        assert_eq!(w.events()[0].subject.as_deref(), Some("/data"));
        // /data ist ausgehängt, nur / kommt noch.
        w.disk(scout, T0 + 5 * MIN, "/", 50);
        assert!(w.tick(T0 + 5 * MIN).is_empty());
        w.disk(scout, T0 + 11 * MIN, "/", 50);
        assert_eq!(kinds(&w.tick(T0 + 11 * MIN)), [NoticeKind::Resolved]);
        assert_eq!(w.events()[0].end_reason.as_deref(), Some("vanished"));
    }

    #[test]
    fn restart_keeps_running_alerts() {
        let mut w = World::new();
        let scout = w.scout(&[]);
        w.rule(Metric::Cpu, 50.0, 0, Scope::All);
        w.cpu(scout, T0 - 10_000, &[60.0]);
        assert_eq!(kinds(&w.tick(T0)), [NoticeKind::Firing]);

        w.engine = Engine::new(T0 + MIN, POLL);
        w.cpu(scout, T0 + MIN, &[70.0]);
        assert!(
            w.tick(T0 + MIN).is_empty(),
            "übernommen, nicht neu gemeldet"
        );
        assert_eq!(w.events().len(), 1);
        assert_eq!(w.events()[0].peak, Some(70.0));
        w.cpu(scout, T0 + 2 * MIN, &[10.0; 8]);
        assert_eq!(kinds(&w.tick(T0 + 4 * MIN)), [NoticeKind::Resolved]);
    }

    #[test]
    fn restart_keeps_running_offline_alerts() {
        let mut w = World::new();
        let scout = w.scout(&[]);
        w.contact(scout, T0 - 60 * MIN);
        w.rule(Metric::Offline, 0.0, 5, Scope::All);
        w.tick(T0 + MIN);
        assert_eq!(kinds(&w.tick(T0 + 6 * MIN)), [NoticeKind::Firing]);

        // Neustart: der Scout ist weiterhin offline, die Schonfrist gilt nicht für den Alarm.
        w.engine = Engine::new(T0 + 10 * MIN, POLL);
        assert!(
            w.tick(T0 + 10 * MIN).is_empty(),
            "übernommen, weder behoben noch neu gemeldet"
        );
        assert!(w.tick(T0 + 16 * MIN).is_empty());
        let events = w.events();
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!((events[0].ended_ms, events[0].value), (None, Some(76.0)));

        w.contact(scout, T0 + 17 * MIN);
        assert_eq!(kinds(&w.tick(T0 + 17 * MIN)), [NoticeKind::Resolved]);
    }

    #[test]
    fn failed_tick_rebuilds_state_from_database() {
        let mut w = World::new();
        let scout = w.scout(&[]);
        w.rule(Metric::Cpu, 50.0, 0, Scope::All);
        w.cpu(scout, T0 - 10_000, &[60.0]);
        // Benachrichtigt-Markierung schlägt fehl: Der Durchlauf wird zurückgerollt.
        w.store
            .conn
            .execute_batch(
                "CREATE TRIGGER fail BEFORE UPDATE OF notified ON alert_events
                 BEGIN SELECT RAISE(ABORT, 'Platte voll'); END;",
            )
            .unwrap();
        let failed = crate::alerts::tick_once(&mut w.engine, &mut w.store.conn, T0);
        assert!(failed.is_err());
        assert!(w.events().is_empty(), "zurückgerollt");

        w.store.conn.execute_batch("DROP TRIGGER fail").unwrap();
        let events =
            crate::alerts::tick_once(&mut w.engine, &mut w.store.conn, T0 + 10_000).unwrap();
        let notices: Vec<_> = events.iter().map(|(e, k)| (e.id, *k)).collect();
        let stored = w.events();
        assert_eq!(stored.len(), 1, "Alarm neu angelegt");
        assert_eq!(notices, [(stored[0].id, NoticeKind::Firing)]);
        assert!(stored[0].notified);
    }

    #[test]
    fn silent_rules_and_errors() {
        let mut w = World::new();
        let scout = w.scout(&[]);
        let id = w.rule(Metric::Error, 0.0, 0, Scope::All);
        let mut rule = store::rule(&w.store.conn, id).unwrap().unwrap();
        rule.error_kind = Some(ErrorKind::Certificate);
        rule.notify = false;
        store::update_rule(&w.store.conn, &rule, 1).unwrap();

        w.store
            .record_error(scout, "a:1: Zeitüberschreitung")
            .unwrap();
        assert!(w.tick(T0).is_empty());
        assert!(w.events().is_empty(), "anderer Fehler");
        w.store
            .record_error(
                scout,
                "a:1: TLS: Zertifikat des Scouts hat sich geändert: erwartet x, erhalten y",
            )
            .unwrap();
        assert!(w.tick(T0 + 10_000).is_empty(), "ohne Benachrichtigung");
        let e = &w.events()[0];
        assert!(e.detail.as_deref().unwrap().contains("Zertifikat") && !e.notified);
        w.store
            .conn
            .execute("UPDATE scouts SET last_error = NULL", [])
            .unwrap();
        assert!(w.tick(T0 + 20_000).is_empty());
        assert_eq!(w.events()[0].ended_ms, Some(T0 + 20_000));
    }
}
