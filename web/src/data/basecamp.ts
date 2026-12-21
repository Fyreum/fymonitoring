// Erkennt beim Start, ob ein Basecamp erreichbar ist. Ohne Basecamp (z. B. `npm run dev` ohne
// Backend) oder mit `?demo` in der URL zeigt die UI Demo-Daten.

import { useEffect, useState } from "react";

import { api, type ApiBasecamp } from "./api";

export type Mode = { kind: "loading" } | { kind: "demo" } | { kind: "live"; info: ApiBasecamp };

function demoForced(): boolean {
  return new URLSearchParams(window.location.search).has("demo");
}

export function useBasecamp(): Mode {
  const [mode, setMode] = useState<Mode>(() =>
    demoForced() ? { kind: "demo" } : { kind: "loading" },
  );

  useEffect(() => {
    if (demoForced()) return;
    const abort = new AbortController();
    api.basecamp(abort.signal).then(
      (info) => setMode({ kind: "live", info }),
      () => {
        if (!abort.signal.aborted) setMode({ kind: "demo" });
      },
    );
    return () => abort.abort();
  }, []);

  return mode;
}

/** Nachladetakt im Live-Betrieb: der Abfragetakt des Basecamps, mindestens 5 s. */
export function refreshIntervalMs(info: ApiBasecamp): number {
  return Math.max(5, info.poll_interval_secs) * 1000;
}

const MAX_POINTS = 600;
const DEFAULT_SAMPLE_INTERVAL_S = 10;

/**
 * Fensterbreite einer Zeitreihe: höchstens MAX_POINTS Punkte, aber mindestens 1,5 Messintervalle,
 * damit nicht jedes zweite Fenster leer bleibt und der Chart Lücken zeigt.
 */
export function stepFor(rangeMs: number, sampleIntervalsS: (number | null)[]): number {
  const known = sampleIntervalsS.filter((s): s is number => s != null && s > 0);
  const intervalS = known.length > 0 ? Math.max(...known) : DEFAULT_SAMPLE_INTERVAL_S;
  const minStep = Math.ceil(intervalS * 1.5) * 1000;
  return Math.max(minStep, Math.ceil(rangeMs / MAX_POINTS / 1000) * 1000);
}
