// Alarme: Datenmodell, API (crates/basecamp/src/alerts/api.rs) und Texte für die UI.

import { formatNumber, formatPct } from "../format";
import { request } from "./api";

export type Metric = "cpu" | "mem" | "swap" | "disk" | "load" | "offline" | "error";
export type Severity = "warning" | "critical";
export type Comparison = "above" | "below";
export type ErrorKind = "any" | "certificate" | "protocol";
export type ScopeKind = "all" | "tag" | "scout";
export type ChannelKind = "webhook" | "ntfy" | "discord" | "slack" | "gotify";

/** Ein Alarm: laufend (`endedMs` = null) oder aus dem Verlauf */
export interface Alert {
  id: number;
  /** null, wenn die Regel inzwischen gelöscht ist */
  ruleId: number | null;
  ruleName: string;
  metric: Metric;
  severity: Severity;
  comparison: Comparison;
  threshold: number;
  durationMin: number;
  scoutId: string;
  scoutName: string;
  /** Mountpoint bei Disk-Regeln */
  subject: string | null;
  /** Beginn der Bedingung */
  startedMs: number;
  /** Mindestdauer erreicht */
  firedMs: number;
  endedMs: number | null;
  endReason: string | null;
  /** Letzter Wert; bei offline Minuten ohne Kontakt */
  value: number | null;
  peak: number | null;
  /** Fehlermeldung bei Fehler-Regeln */
  detail: string | null;
  notified: boolean;
  acknowledgedMs: number | null;
  acknowledgedBy: string | null;
}

export interface AlertRule {
  id: number;
  name: string;
  metric: Metric;
  /** Nur Disk; null = jeder Mount einzeln */
  mount: string | null;
  errorKind: ErrorKind | null;
  comparison: Comparison;
  threshold: number;
  durationMin: number;
  scope: ScopeKind;
  tag: string | null;
  scoutId: string | null;
  severity: Severity;
  enabled: boolean;
  notify: boolean;
  /** Laufende Alarme dieser Regel */
  active: number;
}

/** Ein Kanal ohne Geheimnisse: URL nur gekürzt, Token nur als „vorhanden“ */
export interface AlertChannel {
  id: number;
  name: string;
  kind: ChannelKind;
  urlMasked: string;
  hasToken: boolean;
  enabled: boolean;
  minSeverity: Severity;
  lastOkMs: number | null;
  lastError: string | null;
  lastErrorMs: number | null;
}

// ---------------------------------------------------------------------------------------------
// API

interface ApiAlert {
  id: number;
  rule_id: number | null;
  rule_name: string;
  metric: Metric;
  severity: Severity;
  comparison: Comparison;
  threshold: number;
  duration_min: number;
  scout_id: number;
  scout_name: string;
  subject: string | null;
  started_ms: number;
  fired_ms: number;
  ended_ms: number | null;
  end_reason: string | null;
  value: number | null;
  peak: number | null;
  detail: string | null;
  notified: boolean;
  acknowledged_ms: number | null;
  acknowledged_by: string | null;
}

interface ApiRule {
  id: number;
  name: string;
  metric: Metric;
  mount: string | null;
  error_kind: ErrorKind | null;
  comparison: Comparison;
  threshold: number;
  duration_min: number;
  scope: ScopeKind;
  tag: string | null;
  scout_id: number | null;
  severity: Severity;
  enabled: boolean;
  notify: boolean;
  active: number;
}

interface ApiChannel {
  id: number;
  name: string;
  kind: ChannelKind;
  url_masked: string;
  has_token: boolean;
  enabled: boolean;
  min_severity: Severity;
  last_ok_ms: number | null;
  last_error: string | null;
  last_error_ms: number | null;
}

function toAlert(a: ApiAlert): Alert {
  return {
    id: a.id,
    ruleId: a.rule_id,
    ruleName: a.rule_name,
    metric: a.metric,
    severity: a.severity,
    comparison: a.comparison,
    threshold: a.threshold,
    durationMin: a.duration_min,
    scoutId: String(a.scout_id),
    scoutName: a.scout_name,
    subject: a.subject,
    startedMs: a.started_ms,
    firedMs: a.fired_ms,
    endedMs: a.ended_ms,
    endReason: a.end_reason,
    value: a.value,
    peak: a.peak,
    detail: a.detail,
    notified: a.notified,
    acknowledgedMs: a.acknowledged_ms,
    acknowledgedBy: a.acknowledged_by,
  };
}

function toRule(r: ApiRule): AlertRule {
  return {
    id: r.id,
    name: r.name,
    metric: r.metric,
    mount: r.mount,
    errorKind: r.error_kind,
    comparison: r.comparison,
    threshold: r.threshold,
    durationMin: r.duration_min,
    scope: r.scope,
    tag: r.tag,
    scoutId: r.scout_id == null ? null : String(r.scout_id),
    severity: r.severity,
    enabled: r.enabled,
    notify: r.notify,
    active: r.active,
  };
}

function toChannel(c: ApiChannel): AlertChannel {
  return {
    id: c.id,
    name: c.name,
    kind: c.kind,
    urlMasked: c.url_masked,
    hasToken: c.has_token,
    enabled: c.enabled,
    minSeverity: c.min_severity,
    lastOkMs: c.last_ok_ms,
    lastError: c.last_error,
    lastErrorMs: c.last_error_ms,
  };
}

/** Felder einer Regel für Anlegen und Ändern (beim Ändern genügen geänderte Felder) */
export interface RuleInput {
  name?: string;
  metric?: Metric;
  mount?: string | null;
  errorKind?: ErrorKind | null;
  comparison?: Comparison;
  threshold?: number;
  durationMin?: number;
  scope?: ScopeKind;
  tag?: string | null;
  scoutId?: string | null;
  severity?: Severity;
  enabled?: boolean;
  notify?: boolean;
}

function ruleBody(r: RuleInput) {
  return {
    name: r.name,
    metric: r.metric,
    mount: r.mount,
    error_kind: r.errorKind,
    comparison: r.comparison,
    threshold: r.threshold,
    duration_min: r.durationMin,
    scope: r.scope,
    tag: r.tag,
    scout_id: r.scoutId === undefined ? undefined : r.scoutId == null ? null : Number(r.scoutId),
    severity: r.severity,
    enabled: r.enabled,
    notify: r.notify,
  };
}

/** Kanal: `url`/`token` weglassen = unverändert, `token: null` entfernt das Token */
export interface ChannelInput {
  name?: string;
  kind?: ChannelKind;
  url?: string;
  token?: string | null;
  enabled?: boolean;
  minSeverity?: Severity;
}

function channelBody(c: ChannelInput) {
  return {
    name: c.name,
    kind: c.kind,
    url: c.url,
    token: c.token,
    enabled: c.enabled,
    min_severity: c.minSeverity,
  };
}

export interface AlertQuery {
  state?: "active" | "ended" | "all";
  scout?: string;
  rule?: number;
  limit?: number;
}

export const alertsApi = {
  alerts: async (q: AlertQuery, signal?: AbortSignal) => {
    const params = new URLSearchParams();
    if (q.state) params.set("state", q.state);
    if (q.scout) params.set("scout", q.scout);
    if (q.rule != null) params.set("rule", String(q.rule));
    if (q.limit != null) params.set("limit", String(q.limit));
    const list = await request<ApiAlert[]>(`/api/v1/alerts?${params}`, { signal });
    return list.map(toAlert);
  },
  acknowledge: async (id: number, ack: boolean) =>
    toAlert(
      await request<ApiAlert>(`/api/v1/alerts/${id}/ack`, { method: ack ? "POST" : "DELETE" }),
    ),
  rules: async (signal?: AbortSignal) =>
    (await request<ApiRule[]>("/api/v1/alert-rules", { signal })).map(toRule),
  createRule: async (rule: RuleInput) =>
    toRule(await request<ApiRule>("/api/v1/alert-rules", { method: "POST", body: ruleBody(rule) })),
  updateRule: async (id: number, patch: RuleInput) =>
    toRule(
      await request<ApiRule>(`/api/v1/alert-rules/${id}`, {
        method: "PATCH",
        body: ruleBody(patch),
      }),
    ),
  deleteRule: (id: number) => request<void>(`/api/v1/alert-rules/${id}`, { method: "DELETE" }),
  channels: async (signal?: AbortSignal) =>
    (await request<ApiChannel[]>("/api/v1/alert-channels", { signal })).map(toChannel),
  createChannel: async (channel: ChannelInput) =>
    toChannel(
      await request<ApiChannel>("/api/v1/alert-channels", {
        method: "POST",
        body: channelBody(channel),
      }),
    ),
  updateChannel: async (id: number, patch: ChannelInput) =>
    toChannel(
      await request<ApiChannel>(`/api/v1/alert-channels/${id}`, {
        method: "PATCH",
        body: channelBody(patch),
      }),
    ),
  deleteChannel: (id: number) =>
    request<void>(`/api/v1/alert-channels/${id}`, { method: "DELETE" }),
  /** Testnachricht; fehlende URL bzw. fehlendes Token kommen vom gespeicherten Kanal `id`. */
  testChannel: (test: { id?: number; kind?: ChannelKind; url?: string; token?: string | null }) =>
    request<void>("/api/v1/alert-channels/test", { method: "POST", body: test }),
};

// ---------------------------------------------------------------------------------------------
// Texte

export const METRICS: { value: Metric; label: string }[] = [
  { value: "cpu", label: "CPU-Auslastung" },
  { value: "mem", label: "RAM-Belegung" },
  { value: "swap", label: "Swap-Belegung" },
  { value: "disk", label: "Disk-Belegung" },
  { value: "load", label: "Load je Kern" },
  { value: "offline", label: "Scout offline" },
  { value: "error", label: "Abruffehler" },
];

export const ERROR_KINDS: { value: ErrorKind; label: string }[] = [
  { value: "certificate", label: "Zertifikat des Scouts geändert" },
  { value: "protocol", label: "Protokoll inkompatibel (Update nötig)" },
  { value: "any", label: "Jeder Abruffehler" },
];

export const CHANNEL_KINDS: { value: ChannelKind; label: string }[] = [
  { value: "ntfy", label: "ntfy" },
  { value: "discord", label: "Discord" },
  { value: "slack", label: "Slack" },
  { value: "gotify", label: "Gotify" },
  { value: "webhook", label: "Webhook" },
];

export function channelKindLabel(kind: ChannelKind): string {
  return CHANNEL_KINDS.find((k) => k.value === kind)?.label ?? kind;
}

export function hasThreshold(metric: Metric): boolean {
  return metric !== "offline" && metric !== "error";
}

export function isPercent(metric: Metric): boolean {
  return metric === "cpu" || metric === "mem" || metric === "swap" || metric === "disk";
}

const SHORT: Record<Metric, string> = {
  cpu: "CPU",
  mem: "RAM",
  swap: "Swap",
  disk: "Disk",
  load: "Load je Kern",
  offline: "Offline",
  error: "Abruffehler",
};

export function formatMetricValue(metric: Metric, value: number | null): string {
  if (value == null) return "–";
  return isPercent(metric) ? formatPct(value, true) : formatNumber(value, 2);
}

/** „CPU über 90 %“, „Disk /var über 90 %“, „offline“, „Zertifikat geändert“ */
export function alertTitle(
  a: Pick<Alert, "metric" | "comparison" | "threshold" | "subject" | "detail">,
) {
  if (a.metric === "offline") return "Offline";
  if (a.metric === "error") {
    if (a.detail?.includes("Zertifikat des Scouts hat sich geändert")) return "Zertifikat geändert";
    if (a.detail?.includes("spricht Protokoll")) return "Protokoll inkompatibel";
    return "Abruffehler";
  }
  const what = a.metric === "disk" && a.subject ? `Disk ${a.subject}` : SHORT[a.metric];
  return `${what} ${a.comparison === "above" ? "über" : "unter"} ${formatMetricValue(a.metric, a.threshold)}`;
}

/** Bedingung einer Regel in Worten, z. B. „CPU über 90 % seit mind. 10 Min.“ */
export function ruleCondition(r: AlertRule): string {
  if (r.metric === "offline")
    return `Kein Kontakt seit mind. ${formatSpan(r.durationMin * 60_000)}`;
  if (r.metric === "error") {
    const kind = ERROR_KINDS.find((k) => k.value === (r.errorKind ?? "any"))?.label;
    return r.durationMin > 0
      ? `${kind} seit mind. ${formatSpan(r.durationMin * 60_000)}`
      : `${kind}`;
  }
  const what = r.metric === "disk" ? `Disk ${r.mount ?? "(jeder Mount)"}` : SHORT[r.metric];
  const cmp = `${what} ${r.comparison === "above" ? "über" : "unter"} ${formatMetricValue(r.metric, r.threshold)}`;
  return r.durationMin > 0 ? `${cmp} seit mind. ${formatSpan(r.durationMin * 60_000)}` : cmp;
}

export function scopeLabel(r: AlertRule, scoutName: (id: string) => string | undefined): string {
  if (r.scope === "tag") return `Tag „${r.tag}“`;
  if (r.scope === "scout") return r.scoutId ? (scoutName(r.scoutId) ?? `Scout ${r.scoutId}`) : "–";
  return "Alle Scouts";
}

export const END_REASONS: Record<string, string> = {
  resolved: "Behoben",
  rule_changed: "Regel geändert",
  rule_disabled: "Regel deaktiviert",
  rule_deleted: "Regel gelöscht",
  out_of_scope: "Nicht mehr im Geltungsbereich",
  vanished: "Mount nicht mehr vorhanden",
};

/** Kurzer Zustand eines Alarms für die Anzeige, z. B. „Aktuell 96 %“ oder „seit 12 Min. offline“ */
export function alertValueText(a: Alert): string {
  if (a.metric === "offline")
    return a.value != null ? `${formatSpan(a.value * 60_000)} ohne Kontakt` : "";
  if (a.metric === "error") return a.detail ?? "";
  const current = `${a.endedMs == null ? "Aktuell" : "Zuletzt"} ${formatMetricValue(a.metric, a.value)}`;
  return a.peak != null && a.peak !== a.value
    ? `${current} · Spitze ${formatMetricValue(a.metric, a.peak)}`
    : current;
}

/** Zeitspanne: „unter 1 Min.“, „12 Min.“, „2 Std. 5 Min.“, „3 Tage“ */
export function formatSpan(ms: number): string {
  const min = Math.round(Math.max(0, ms) / 60_000);
  if (min < 1) return "unter 1 Min.";
  if (min < 60) return `${min} Min.`;
  if (min < 48 * 60) {
    const h = Math.floor(min / 60);
    const m = min % 60;
    return m ? `${h} Std. ${m} Min.` : `${h} Std.`;
  }
  return `${Math.round(min / 1440)} Tage`;
}
