// Suche, Reihenfolge und aktuelle Werte der Scouts für Seitenleiste und Übersicht.

import type { ScoutRow } from "./fleetContext";
import { diskPct, fullestDisk, lastValue, type Scout } from "./model";

/** Treffer in Name, Hostname, Adresse oder Tags */
export function matchesSearch(scout: Scout, q: string): boolean {
  const query = q.trim().toLowerCase();
  if (!query) return true;
  return [scout.name, scout.hostname, scout.address, ...scout.tags].some((v) =>
    v.toLowerCase().includes(query),
  );
}

/** Aktuelle Werte; offline zählen CPU und RAM als unbekannt. */
export function rowMetrics({ scout, status }: ScoutRow) {
  const offline = status === "offline";
  const disk = fullestDisk(scout);
  return {
    cpu: offline ? null : lastValue(scout.series.cpu),
    mem: offline ? null : lastValue(scout.series.mem),
    disk: disk ? diskPct(disk) : null,
    diskMount: disk?.mount ?? null,
  };
}

const collator = new Intl.Collator("de", { numeric: true, sensitivity: "base" });

/** Nach Name, damit die Reihenfolge bei neuen Messwerten nicht springt. */
export function sortByName(rows: ScoutRow[]): ScoutRow[] {
  return [...rows].sort((a, b) => collator.compare(a.scout.name, b.scout.name));
}
