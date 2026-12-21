// Client für die REST-API des Basecamps (crates/basecamp/src/api.rs).

import type { Scope, Scout } from "./model";

export interface ApiBasecamp {
  build: number;
  protocol: number;
  fingerprint: string;
  poll_interval_secs: number;
  latest_scout_build: number | null;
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

async function getJson<T>(path: string, signal?: AbortSignal): Promise<T> {
  const res = await fetch(path, { signal, headers: { Accept: "application/json" } });
  const type = res.headers.get("content-type") ?? "";
  if (!type.includes("application/json")) {
    throw new ApiError(`${path}: keine JSON-Antwort (HTTP ${res.status})`, res.status);
  }
  const body: unknown = await res.json();
  if (!res.ok) {
    const message =
      body && typeof body === "object" && "error" in body ? String(body.error) : res.statusText;
    throw new ApiError(`${path}: ${message}`, res.status);
  }
  return body as T;
}

export const api = {
  basecamp: (signal?: AbortSignal) => getJson<ApiBasecamp>("/api/v1/basecamp", signal),
  scouts: (signal?: AbortSignal) => getJson<ApiScout[]>("/api/v1/scouts", signal),
  series: (fromMs: number, stepMs: number, signal?: AbortSignal) =>
    getJson<ApiSeries>(`/api/v1/series?from=${fromMs}&step=${stepMs}`, signal),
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
