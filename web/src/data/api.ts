// Client für die REST-API des Basecamps (crates/basecamp/src/api.rs).

import type { Scope, Scout, ScoutDetail, UpdateBlocker, UpdateInfo, UpdateState } from "./model";

export interface ApiUser {
  name: string;
}

/** `GET /api/v1/auth/session`: angemeldet als `user`, oder Einrichtung nötig (noch kein Konto) */
export interface ApiSession {
  user: ApiUser | null;
  setup_required: boolean;
}

export interface ApiBasecamp {
  build: number;
  protocol: number;
  fingerprint: string;
  poll_interval_secs: number;
  /** Neuester signierter Scout-Build über alle Targets */
  latest_scout_build: number | null;
  /** Signierte Scout-Builds je Target – Grundlage für Remote-Updates */
  scout_releases: { target: string; build: number }[];
  /** Targets, für die der Installer ein Scout-Binary vom Basecamp laden kann */
  scout_targets: string[];
  /** Scouts werden ohne Rückfrage aktualisiert */
  auto_update_scouts: boolean;
}

interface ApiUpdate {
  available_build: number | null;
  blocker: UpdateBlocker | null;
  state: UpdateState | null;
  target_build: number | null;
  error: string | null;
  changed_ms: number | null;
  failed_build: number | null;
}

/** `GET /api/v1/basecamp/config`: Werte aus `basecamp.toml`, nur lesbar */
export interface ApiBasecampConfig {
  config_path: string;
  /** false: Datei fehlt, es gelten die Defaults */
  config_file: boolean;
  listen: string;
  /** Eingebautes HTTPS */
  tls: "off" | "files" | "self_signed";
  /** Zertifikatsdatei bei `tls: "files"` */
  tls_cert: string | null;
  data_dir: string;
  scout_dir: string;
  poll_interval_secs: number;
  /** Aufbewahrung der Rohwerte in Tagen */
  retention_days: number;
  /** Aufbewahrung der Minuten- bzw. Stunden-Rollups in Tagen (wirksame Werte) */
  retention_minute_days: number;
  retention_hour_days: number;
  /** Datenbank samt WAL; null, wenn nicht lesbar */
  database_bytes: number | null;
  /** Alle Targets, die der Installer kennt */
  known_scout_targets: string[];
}

/** Ein Konto der Web-UI (`GET /api/v1/users`) */
export interface ApiAccount {
  name: string;
  created_ms: number;
  password_changed_ms: number;
  /** Gültige Sitzungen */
  sessions: number;
  last_seen_ms: number | null;
  /** Das angemeldete Konto selbst */
  current: boolean;
}

/** Eine Sitzung des angemeldeten Kontos (`GET /api/v1/auth/sessions`) */
export interface ApiSessionEntry {
  /** Zufällige, nicht geheime Kennung */
  id: string;
  created_ms: number;
  /** Wird höchstens stündlich aktualisiert */
  last_seen_ms: number;
  expires_ms: number;
  user_agent: string | null;
  ip: string | null;
  current: boolean;
}

interface ApiDisk {
  mount: string;
  fs_type: string;
  total_bytes: number;
  used_bytes: number;
  available_bytes: number;
}

interface ApiLatest {
  ts_ms: number;
  cpu_pct: number;
  cores: number;
  mem_total: number;
  mem_used: number;
  mem_available: number;
  swap_total: number;
  swap_used: number;
  load1: number | null;
  net_rx: number;
  net_tx: number;
}

export interface ApiScout {
  id: number;
  address: string;
  fingerprint: string | null;
  name: string;
  display_name: string | null;
  hostname: string | null;
  tags: string[];
  added_ms: number;
  scout_uid: string | null;
  build: number | null;
  protocol: number | null;
  target: string | null;
  scope: Scope | null;
  updates_enabled: boolean | null;
  sample_interval_secs: number | null;
  last_contact_ms: number | null;
  last_sample_ms: number | null;
  last_error: string | null;
  /** Public Key, gegen den der Scout Updates prüft; null = Build ohne Schlüssel */
  update_key: string | null;
  update: ApiUpdate;
  latest: ApiLatest | null;
  disks: ApiDisk[];
}

type Values = (number | null)[];

export interface ApiSeries {
  from: number;
  to: number;
  step_ms: number;
  /** Beginn der Zeitfenster in Sekunden (uPlot-Format) */
  t: number[];
  /** Woraus das Basecamp gelesen hat: Rohwerte oder Rollups je Minute, zehn Minuten, Stunde */
  source?: "raw" | "1m" | "10m" | "1h";
  scouts: Record<string, ApiScoutSeries>;
}

export interface ApiScoutSeries {
  cpu: Values;
  mem: Values;
  swap: Values;
  load1: Values;
  net_rx: Values;
  net_tx: Values;
  /** Belegung in Prozent je Mount, nur bei Abfrage eines einzelnen Scouts */
  disks?: Record<string, Values>;
  /** Höchstwerte je Zeitfenster, nur bei Abfrage eines einzelnen Scouts */
  cpu_max?: Values;
  mem_max?: Values;
}

export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message);
  }
}

interface RequestOptions {
  method?: "GET" | "POST" | "PATCH" | "DELETE";
  body?: unknown;
  signal?: AbortSignal;
}

/**
 * Wird ausgelöst, wenn das Basecamp eine Anfrage mit 401 ablehnt (Sitzung abgelaufen oder auf
 * dem Server beendet). Die App zeigt dann wieder die Anmeldung.
 */
export const UNAUTHORIZED_EVENT = "fy:unauthorized";

const AUTH_PATH = "/api/v1/auth/";
/** Hier bedeutet 401 „falsche Anmeldedaten“, nicht „Sitzung abgelaufen“. */
const PUBLIC_AUTH = ["session", "login", "setup", "logout"].map((p) => AUTH_PATH + p);

/** JSON-Anfrage; Fehlertexte des Basecamps (`{"error": …}`) landen in der ApiError. */
export async function request<T>(
  path: string,
  { method = "GET", body, signal }: RequestOptions = {},
) {
  const res = await fetch(path, {
    method,
    signal,
    headers: {
      Accept: "application/json",
      ...(body !== undefined && { "Content-Type": "application/json" }),
    },
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  const isJson = (res.headers.get("content-type") ?? "").includes("application/json");
  const data: unknown = isJson ? await res.json() : undefined;
  if (!res.ok) {
    // Ein falsches Passwort beim Login ist auch 401, aber kein Grund zum Abmelden.
    if (res.status === 401 && !PUBLIC_AUTH.includes(path)) {
      window.dispatchEvent(new Event(UNAUTHORIZED_EVENT));
    }
    const message =
      data && typeof data === "object" && "error" in data ? String(data.error) : res.statusText;
    throw new ApiError(message || `HTTP ${res.status}`, res.status);
  }
  if (method === "GET" && !isJson) {
    throw new ApiError(`${path}: keine JSON-Antwort (HTTP ${res.status})`, res.status);
  }
  return data as T;
}

export interface NewScout {
  address: string;
  fingerprint?: string;
  name?: string;
  tags?: string[];
}

/** Fehlende Felder bleiben unverändert; `null` setzt Name bzw. Fingerprint zurück. */
export interface ScoutPatch {
  address?: string;
  name?: string | null;
  tags?: string[];
  fingerprint?: string | null;
}

export interface SeriesQuery {
  fromMs: number;
  stepMs: number;
  /** Nur dieser Scout, dann samt Disks je Mount */
  scout?: number;
}

export const api = {
  session: (signal?: AbortSignal) => request<ApiSession>(`${AUTH_PATH}session`, { signal }),
  login: (username: string, password: string) =>
    request<ApiSession>(`${AUTH_PATH}login`, { method: "POST", body: { username, password } }),
  /** Legt das erste Konto an; den Code zeigt das Basecamp beim Start im Log. */
  setup: (code: string, username: string, password: string) =>
    request<ApiSession>(`${AUTH_PATH}setup`, {
      method: "POST",
      body: { code, username, password },
    }),
  logout: () => request<void>(`${AUTH_PATH}logout`, { method: "POST" }),
  /** Meldet alle anderen Sitzungen des Kontos ab. */
  changePassword: (current: string, next: string) =>
    request<void>(`${AUTH_PATH}password`, { method: "POST", body: { current, new: next } }),
  basecamp: (signal?: AbortSignal) => request<ApiBasecamp>("/api/v1/basecamp", { signal }),
  basecampConfig: (signal?: AbortSignal) =>
    request<ApiBasecampConfig>("/api/v1/basecamp/config", { signal }),
  users: (signal?: AbortSignal) => request<ApiAccount[]>("/api/v1/users", { signal }),
  /** `current`: Passwort des angemeldeten Kontos zur Bestätigung */
  addUser: (name: string, password: string, current: string) =>
    request<ApiAccount>("/api/v1/users", { method: "POST", body: { name, password, current } }),
  /** POST statt DELETE, weil die Bestätigung `current` als Body mitgeht. */
  deleteUser: (name: string, current: string) =>
    request<void>(`/api/v1/users/${encodeURIComponent(name)}/delete`, {
      method: "POST",
      body: { current },
    }),
  /** Setzt das Passwort eines anderen Kontos und beendet dessen Sitzungen. */
  resetPassword: (name: string, password: string, current: string) =>
    request<void>(`/api/v1/users/${encodeURIComponent(name)}/password`, {
      method: "POST",
      body: { password, current },
    }),
  sessions: (signal?: AbortSignal) =>
    request<ApiSessionEntry[]>(`${AUTH_PATH}sessions`, { signal }),
  endSession: (id: string) =>
    request<void>(`${AUTH_PATH}sessions/${encodeURIComponent(id)}`, { method: "DELETE" }),
  /** Beendet alle Sitzungen des Kontos außer der eigenen. */
  endOtherSessions: () => request<{ ended: number }>(`${AUTH_PATH}sessions`, { method: "DELETE" }),
  scouts: (signal?: AbortSignal) => request<ApiScout[]>("/api/v1/scouts", { signal }),
  scout: (id: number, signal?: AbortSignal) =>
    request<ApiScout>(`/api/v1/scouts/${id}`, { signal }),
  addScout: (scout: NewScout) =>
    request<ApiScout>("/api/v1/scouts", { method: "POST", body: scout }),
  updateScout: (id: number, patch: ScoutPatch) =>
    request<ApiScout>(`/api/v1/scouts/${id}`, { method: "PATCH", body: patch }),
  deleteScout: (id: number) => request<void>(`/api/v1/scouts/${id}`, { method: "DELETE" }),
  /** Sofort neu abfragen, statt die Wartezeit nach Fehlern abzuwarten */
  pollNow: (id: number) => request<void>(`/api/v1/scouts/${id}/poll`, { method: "POST" }),
  /**
   * Spielt den neuesten Scout-Build ein. Antwortet, sobald der Scout das Binary geprüft und
   * installiert hat; er startet dann neu.
   */
  updateNow: (id: number) => request<ApiScout>(`/api/v1/scouts/${id}/update`, { method: "POST" }),
  series: ({ fromMs, stepMs, scout }: SeriesQuery, signal?: AbortSignal) =>
    request<ApiSeries>(
      `/api/v1/series?from=${fromMs}&step=${stepMs}${scout != null ? `&scout=${scout}` : ""}`,
      { signal },
    ),
};

/** Führt Stammdaten und Zeitreihe zu den Scouts der UI zusammen. */
export function toScouts(scouts: ApiScout[], series: ApiSeries): Scout[] {
  return scouts.map((s) => toScout(s, series));
}

function toUpdate(u: ApiUpdate | undefined): UpdateInfo {
  return {
    availableBuild: u?.available_build ?? null,
    blocker: u?.blocker ?? null,
    state: u?.state ?? null,
    targetBuild: u?.target_build ?? null,
    error: u?.error ?? null,
    changedMs: u?.changed_ms ?? null,
    failedBuild: u?.failed_build ?? null,
  };
}

function toScout(s: ApiScout, series: ApiSeries): Scout {
  const empty: Values = series.t.map(() => null);
  const values = series.scouts[String(s.id)];
  return {
    id: String(s.id),
    name: s.name,
    hostname: s.hostname ?? s.address,
    address: s.address,
    target: s.target ?? "",
    build: s.build,
    scope: s.scope ?? "read_only",
    update: toUpdate(s.update),
    tags: s.tags,
    lastSeenMs: s.last_contact_ms,
    error: s.last_error,
    load1: s.latest?.load1 ?? null,
    cores: s.latest?.cores ?? 0,
    memTotalBytes: s.latest?.mem_total ?? 0,
    disks: s.disks.map((d) => ({
      mount: d.mount,
      usedBytes: d.used_bytes,
      availableBytes: d.available_bytes,
      totalBytes: d.total_bytes,
    })),
    series: { t: series.t, cpu: values?.cpu ?? empty, mem: values?.mem ?? empty },
  };
}

/** Stammdaten, letzter Messwert und alle Zeitreihen eines Scouts für die Detailseite. */
export function toDetail(s: ApiScout, series: ApiSeries): ScoutDetail {
  const empty: Values = series.t.map(() => null);
  const values = series.scouts[String(s.id)];
  const latest = s.latest;
  return {
    scout: toScout(s, series),
    displayName: s.display_name,
    fingerprint: s.fingerprint,
    updatesEnabled: s.updates_enabled,
    sampleIntervalS: s.sample_interval_secs,
    addedMs: s.added_ms,
    lastSampleMs: s.last_sample_ms,
    latest: latest && {
      cpuPct: latest.cpu_pct,
      memTotalBytes: latest.mem_total,
      memUsedBytes: latest.mem_used,
      memAvailableBytes: latest.mem_available,
      swapTotalBytes: latest.swap_total,
      swapUsedBytes: latest.swap_used,
      load1: latest.load1,
      netRxBytesPerSec: latest.net_rx,
      netTxBytesPerSec: latest.net_tx,
    },
    fsTypes: Object.fromEntries(s.disks.map((d) => [d.mount, d.fs_type])),
    series: {
      t: series.t,
      cpu: values?.cpu ?? empty,
      cpuMax: values?.cpu_max ?? null,
      mem: values?.mem ?? empty,
      swap: values?.swap ?? empty,
      load1: values?.load1 ?? empty,
      netRx: values?.net_rx ?? empty,
      netTx: values?.net_tx ?? empty,
      disks: values?.disks ?? {},
    },
  };
}
