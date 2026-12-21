// Alle Scouts samt Zeitreihe für die Übersicht, im Abfragetakt des Basecamps nachgeladen.

import { useCallback, useEffect, useState } from "react";

import { api, toScouts } from "./api";
import { refreshIntervalMs, stepFor, type Mode } from "./basecamp";
import { demoScouts, LATEST_SCOUT_BUILD } from "./mock";
import type { Scout } from "./model";
import { usePolling } from "./usePolling";

export type FleetSource = "loading" | "live" | "demo";

export interface Fleet {
  source: FleetSource;
  scouts: Scout[];
  /** Neuester verfügbarer Scout-Build, null wenn unbekannt */
  latestBuild: number | null;
  /** Zeitpunkt der Daten; Bezug für Status und relative Zeitangaben */
  nowMs: number;
  /** Letzter Ladefehler im Live-Betrieb; die zuletzt geladenen Daten bleiben sichtbar. */
  error: string | null;
  /** Sofort neu laden, z. B. nach dem Hinzufügen eines Scouts */
  refresh: () => void;
}

interface Snapshot {
  scouts: Scout[];
  nowMs: number;
}

export function useFleet(mode: Mode, rangeS: number): Fleet {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [reload, setReload] = useState(0);
  const refresh = useCallback(() => setReload((n) => n + 1), []);

  useEffect(() => {
    if (mode.kind !== "demo") return;
    const nowMs = Date.now();
    setSnapshot({ scouts: demoScouts(nowMs, rangeS), nowMs });
  }, [mode.kind, rangeS]);

  const live = mode.kind === "live";
  const load = useCallback(
    async (signal: AbortSignal) => {
      const scouts = await api.scouts(signal);
      const nowMs = Date.now();
      const rangeMs = rangeS * 1000;
      const step = stepFor(
        rangeMs,
        scouts.map((s) => s.sample_interval_secs),
      );
      const series = await api.series({ fromMs: nowMs - rangeMs, stepMs: step }, signal);
      setSnapshot({ scouts: toScouts(scouts, series), nowMs });
    },
    // `reload` erzeugt eine neue Funktion und startet damit den Takt sofort neu.
    [rangeS, reload],
  );
  const error = usePolling(live ? load : null, live ? refreshIntervalMs(mode.info) : 0);

  return {
    source: mode.kind === "live" && snapshot == null ? "loading" : mode.kind,
    scouts: snapshot?.scouts ?? [],
    latestBuild:
      mode.kind === "live"
        ? mode.info.latest_scout_build
        : mode.kind === "demo"
          ? LATEST_SCOUT_BUILD
          : null,
    nowMs: snapshot?.nowMs ?? 0,
    error,
    refresh,
  };
}
