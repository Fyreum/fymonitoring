// Filter und Sortierung der Scout-Verwaltung (Seite „Scouts“). Der Zustand steht in der URL,
// damit Ansichten teilbar sind und Neuladen sowie Zurück überstehen:
//
//   /scouts?status=warning&tags=prod,db&q=web&sort=cpu&dir=desc
//
// Defaults (alle Status, keine Tags, keine Suche, Name aufsteigend) fehlen in der URL.

import type { StatusFilter } from "../components/ScoutParts";
import type { ScoutRow } from "./fleetContext";
import { diskPct, fullestDisk, lastValue, type Scout, type ScoutStatus } from "./model";

export type SortKey = "name" | "status" | "cpu" | "mem" | "disk" | "load" | "version" | "seen";
export type SortDir = "asc" | "desc";

export interface ScoutFilters {
  status: StatusFilter;
  /** Scouts müssen alle diese Tags tragen */
  tags: string[];
  q: string;
  sort: SortKey;
  dir: SortDir;
}

export const SORT_LABELS: Record<SortKey, string> = {
  name: "Name",
  status: "Status",
  cpu: "CPU",
  mem: "RAM",
  disk: "Disk",
  load: "Load",
  version: "Version",
  seen: "Letzter Kontakt",
};

/**
 * Richtung beim ersten Klick auf eine Spalte: Auslastung und Kontakt absteigend (Auffälliges
 * bzw. Aktuelles zuerst), Status mit Kritischem zuerst, Version mit der ältesten zuerst.
 */
export const DEFAULT_DIR: Record<SortKey, SortDir> = {
  name: "asc",
  status: "asc",
  cpu: "desc",
  mem: "desc",
  disk: "desc",
  load: "desc",
  version: "asc",
  seen: "desc",
};

const STATUSES: StatusFilter[] = ["all", "online", "warning", "critical", "offline"];

export const DEFAULT_FILTERS: ScoutFilters = {
  status: "all",
  tags: [],
  q: "",
  sort: "name",
  dir: "asc",
};

function isSortKey(v: string | null): v is SortKey {
  return v != null && v in SORT_LABELS;
}

export function parseFilters(params: URLSearchParams): ScoutFilters {
  const status = params.get("status") as StatusFilter | null;
  const sortParam = params.get("sort");
  const sort = isSortKey(sortParam) ? sortParam : DEFAULT_FILTERS.sort;
  const dirParam = params.get("dir");
  return {
    status: status && STATUSES.includes(status) ? status : "all",
    tags: [
      ...new Set(
        (params.get("tags") ?? "")
          .split(",")
          .map((t) => t.trim().toLowerCase())
          .filter(Boolean),
      ),
    ],
    q: params.get("q") ?? "",
    sort,
    dir: dirParam === "asc" || dirParam === "desc" ? dirParam : DEFAULT_DIR[sort],
  };
}

export function filtersToParams(f: ScoutFilters): URLSearchParams {
  const params = new URLSearchParams();
  if (f.status !== "all") params.set("status", f.status);
  if (f.tags.length > 0) params.set("tags", f.tags.join(","));
  if (f.q) params.set("q", f.q);
  if (f.sort !== DEFAULT_FILTERS.sort) params.set("sort", f.sort);
  if (f.dir !== DEFAULT_DIR[f.sort]) params.set("dir", f.dir);
  return params;
}

export function hasActiveFilter(f: ScoutFilters): boolean {
  return f.status !== "all" || f.tags.length > 0 || f.q.trim() !== "";
}

export function matchesSearch(scout: Scout, q: string): boolean {
  const query = q.trim().toLowerCase();
  if (!query) return true;
  return [scout.name, scout.hostname, scout.address, ...scout.tags].some((v) =>
    v.toLowerCase().includes(query),
  );
}

export function hasAllTags(scout: Scout, tags: string[]): boolean {
  return tags.every((t) => scout.tags.includes(t));
}

/** Aktuelle Werte einer Zeile; offline zählen CPU, RAM und Load als unbekannt. */
export function rowMetrics({ scout, status }: ScoutRow) {
  const offline = status === "offline";
  const disk = fullestDisk(scout);
  return {
    cpu: offline ? null : lastValue(scout.series.cpu),
    mem: offline ? null : lastValue(scout.series.mem),
    load: offline ? null : scout.load1,
    disk: disk ? diskPct(disk) : null,
    diskMount: disk?.mount ?? null,
  };
}

/** Aufsteigend: Kritisches zuerst, Offline vor Online. */
const STATUS_RANK: Record<ScoutStatus, number> = { critical: 0, warning: 1, offline: 2, online: 3 };

const collator = new Intl.Collator("de", { numeric: true, sensitivity: "base" });

function sortValue(row: ScoutRow, key: SortKey): number | string | null {
  switch (key) {
    case "name":
      return row.scout.name;
    case "status":
      return STATUS_RANK[row.status];
    case "version":
      return row.scout.build;
    case "seen":
      return row.scout.lastSeenMs;
    default: {
      const m = rowMetrics(row);
      return key === "cpu" ? m.cpu : key === "mem" ? m.mem : key === "disk" ? m.disk : m.load;
    }
  }
}

/** Fehlende Werte stehen immer am Ende; bei Gleichstand entscheidet der Name. */
export function sortRows(rows: ScoutRow[], key: SortKey, dir: SortDir): ScoutRow[] {
  const sign = dir === "asc" ? 1 : -1;
  return [...rows].sort((a, b) => {
    const va = sortValue(a, key);
    const vb = sortValue(b, key);
    if (va == null || vb == null) {
      if (va != null) return -1;
      if (vb != null) return 1;
    } else if (va !== vb) {
      const cmp =
        typeof va === "string" && typeof vb === "string"
          ? collator.compare(va, vb)
          : (va as number) - (vb as number);
      if (cmp !== 0) return cmp * sign;
    }
    return collator.compare(a.scout.name, b.scout.name);
  });
}
