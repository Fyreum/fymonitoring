// Client für die REST-API des Basecamps (crates/basecamp/src/api.rs).

import type { Scope, Scout } from "./model";

export interface ApiBasecamp {
  build: number;
  protocol: number;
  fingerprint: string;
  poll_interval_secs: number;
  latest_scout_build: number | null;
  /** Targets, für die der Installer ein Scout-Binary vom Basecamp laden kann */
  scout_targets: string[];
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
  scouts: Record<
    string,
    { cpu: Values; mem: Values; load1: Values; net_rx: Values; net_tx: Values }
  >;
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
  method?: "GET" | "POST" | "DELETE";
  body?: unknown;
  signal?: AbortSignal;
}

/** JSON-Anfrage; Fehlertexte des Basecamps (`{"error": …}`) landen in der ApiError. */
async function request<T>(path: string, { method = "GET", body, signal }: RequestOptions = {}) {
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

export const api = {
  basecamp: (signal?: AbortSignal) => request<ApiBasecamp>("/api/v1/basecamp", { signal }),
  scouts: (signal?: AbortSignal) => request<ApiScout[]>("/api/v1/scouts", { signal }),
  scout: (id: number, signal?: AbortSignal) =>
    request<ApiScout>(`/api/v1/scouts/${id}`, { signal }),
  addScout: (scout: NewScout) =>
    request<ApiScout>("/api/v1/scouts", { method: "POST", body: scout }),
  deleteScout: (id: number) => request<void>(`/api/v1/scouts/${id}`, { method: "DELETE" }),
  /** Sofort neu abfragen, statt die Wartezeit nach Fehlern abzuwarten */
  pollNow: (id: number) => request<void>(`/api/v1/scouts/${id}/poll`, { method: "POST" }),
  series: (fromMs: number, stepMs: number, signal?: AbortSignal) =>
    request<ApiSeries>(`/api/v1/series?from=${fromMs}&step=${stepMs}`, { signal }),
};

/** Führt Stammdaten und Zeitreihe zu den Scouts der UI zusammen. */
export function toScouts(scouts: ApiScout[], series: ApiSeries): Scout[] {
  const empty: Values = series.t.map(() => null);
  return scouts.map((s) => {
    const values = series.scouts[String(s.id)];
    return {
      id: String(s.id),
      name: s.name,
      hostname: s.hostname ?? s.address,
      address: s.address,
      target: s.target ?? "",
      build: s.build,
      scope: s.scope ?? "read_only",
      tags: s.tags,
      lastSeenMs: s.last_contact_ms,
      error: s.last_error,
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
  });
}
