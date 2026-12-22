// Aktueller Stand aller Scouts, einmal geladen für Seitenleiste, Übersicht, Tabelle und
// Detailseite. Zeitreihen über längere Zeiträume laden die Seiten selbst.

import { createContext, useContext, useMemo, type ReactNode } from "react";

import type { Mode } from "./basecamp";
import { scoutStatus, type Scout, type ScoutStatus } from "./model";
import { useFleet, type Fleet } from "./useFleet";

/** Für aktuelle Werte und Status reicht ein kurzer Zeitraum. */
const RANGE_S = 15 * 60;

export interface ScoutRow {
  scout: Scout;
  status: ScoutStatus;
}

interface CurrentFleet extends Fleet {
  rows: ScoutRow[];
}

const FleetContext = createContext<CurrentFleet>({
  source: "loading",
  scouts: [],
  rows: [],
  nowMs: 0,
  error: null,
  refresh: () => {},
});

export function FleetProvider({ mode, children }: { mode: Mode; children: ReactNode }) {
  const { source, scouts, nowMs, error, refresh } = useFleet(mode, RANGE_S);
  const value = useMemo<CurrentFleet>(
    () => ({
      source,
      scouts,
      rows: scouts.map((scout) => ({ scout, status: scoutStatus(scout, nowMs) })),
      nowMs,
      error,
      refresh,
    }),
    [source, scouts, nowMs, error, refresh],
  );
  return <FleetContext.Provider value={value}>{children}</FleetContext.Provider>;
}

export function useCurrentFleet(): CurrentFleet {
  return useContext(FleetContext);
}
