// Lädt die Scouts samt Zeitreihe vom Basecamp und aktualisiert sie im Abfragetakt.
// Ohne erreichbares Basecamp (z. B. `npm run dev` ohne Backend) oder mit `?demo` gibt es Demo-Daten.

import { useCallback, useEffect, useState } from "react";

import { api, toScouts, type ApiBasecamp, type ApiScout } from "./api";
import { demoScouts, LATEST_SCOUT_BUILD } from "./mock";
import type { Scout } from "./model";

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

type Mode = { kind: "loading" } | { kind: "demo" } | { kind: "live"; info: ApiBasecamp };

interface Snapshot {
  scouts: Scout[];
  nowMs: number;
}

const MAX_POINTS = 600;
const DEFAULT_SAMPLE_INTERVAL_S = 10;

/**
 * Fensterbreite der Zeitreihe: höchstens MAX_POINTS Punkte, aber mindestens 1,5 Messintervalle,
 * damit nicht jedes zweite Fenster leer bleibt und der Chart Lücken zeigt.
 */
function stepFor(rangeMs: number, scouts: ApiScout[]): number {
  const known = scouts.flatMap((s) => (s.sample_interval_secs ? [s.sample_interval_secs] : []));
  const intervalS = known.length > 0 ? Math.max(...known) : DEFAULT_SAMPLE_INTERVAL_S;
  const minStep = Math.ceil(intervalS * 1.5) * 1000;
  return Math.max(minStep, Math.ceil(rangeMs / MAX_POINTS / 1000) * 1000);
}

function demoForced(): boolean {
  return new URLSearchParams(window.location.search).has("demo");
}

function errorMessage(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

export function useFleet(rangeS: number): Fleet {
  const [mode, setMode] = useState<Mode>({ kind: "loading" });
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const refresh = useCallback(() => setReload((n) => n + 1), []);

  // Basecamp erkennen; schlägt das fehl, läuft die UI mit Demo-Daten.
  useEffect(() => {
    const showDemo = () => {
      const nowMs = Date.now();
      setSnapshot({ scouts: demoScouts(nowMs), nowMs });
      setMode({ kind: "demo" });
    };
    if (demoForced()) {
      showDemo();
      return;
    }
    const abort = new AbortController();
    api.basecamp(abort.signal).then(
      (info) => setMode({ kind: "live", info }),
      () => {
        if (!abort.signal.aborted) showDemo();
      },
    );
    return () => abort.abort();
  }, []);

  // Live-Daten im Abfragetakt des Basecamps nachladen; im Hintergrund-Tab wird pausiert.
  useEffect(() => {
    if (mode.kind !== "live") return;
    const abort = new AbortController();
    const intervalMs = Math.max(5, mode.info.poll_interval_secs) * 1000;
    let timer: number | undefined;
    let running = false;
    let loaded = false;

    const load = async () => {
      if (running) return;
      running = true;
      window.clearTimeout(timer);
      // Der erste Abruf läuft immer, auch in Hintergrund-Tabs und eingebetteten Frames.
      if (!loaded || !document.hidden) {
        try {
          const scouts = await api.scouts(abort.signal);
          const nowMs = Date.now();
          const rangeMs = rangeS * 1000;
          const series = await api.series(nowMs - rangeMs, stepFor(rangeMs, scouts), abort.signal);
          setSnapshot({ scouts: toScouts(scouts, series), nowMs });
          setError(null);
          loaded = true;
        } catch (e) {
          if (abort.signal.aborted) return;
          setError(errorMessage(e));
        }
      }
      running = false;
      if (!abort.signal.aborted) timer = window.setTimeout(load, intervalMs);
    };

    // Beim Zurückkehren in den Tab sofort aktualisieren statt bis zum nächsten Takt zu warten.
    const onVisible = () => {
      if (!document.hidden) void load();
    };

    void load();
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      abort.abort();
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", onVisible);
    };
    // `reload` startet den Takt neu und lädt dabei sofort.
  }, [mode, rangeS, reload]);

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
