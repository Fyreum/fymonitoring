// Ein Scout mit allen Zeitreihen für die Detailseite, im Abfragetakt des Basecamps nachgeladen.

import { useCallback, useEffect, useState } from "react";

import { api, ApiError, toDetail } from "./api";
import { refreshIntervalMs, stepFor, type Mode } from "./basecamp";
import { demoDetail } from "./mock";
import type { ScoutDetail } from "./model";
import { usePolling } from "./usePolling";

export type DetailState =
  | { status: "loading" }
  | { status: "notFound" }
  | { status: "ready"; detail: ScoutDetail; nowMs: number };

export interface ScoutDetailData {
  state: DetailState;
  /** Letzter Ladefehler; die zuletzt geladenen Daten bleiben sichtbar. */
  error: string | null;
  /** Sofort neu laden, z. B. nach dem Bearbeiten */
  refresh: () => void;
}

/** Die Seite wird je Scout neu aufgebaut (`key`), deshalb ändert sich `id` hier nicht. */
export function useScoutDetail(mode: Mode, id: string, rangeS: number): ScoutDetailData {
  const [state, setState] = useState<DetailState>({ status: "loading" });
  const [reload, setReload] = useState(0);
  const refresh = useCallback(() => setReload((n) => n + 1), []);

  useEffect(() => {
    if (mode.kind !== "demo") return;
    const nowMs = Date.now();
    const detail = demoDetail(nowMs, rangeS, id);
    setState(detail ? { status: "ready", detail, nowMs } : { status: "notFound" });
  }, [mode.kind, rangeS, id]);

  const live = mode.kind === "live";
  const load = useCallback(
    async (signal: AbortSignal) => {
      const numericId = Number(id);
      if (!Number.isInteger(numericId)) {
        setState({ status: "notFound" });
        return;
      }
      try {
        const scout = await api.scout(numericId, signal);
        const nowMs = Date.now();
        const rangeMs = rangeS * 1000;
        const series = await api.series(
          {
            fromMs: nowMs - rangeMs,
            stepMs: stepFor(rangeMs, [scout.sample_interval_secs]),
            scout: numericId,
          },
          signal,
        );
        setState({ status: "ready", detail: toDetail(scout, series), nowMs });
      } catch (e) {
        if (e instanceof ApiError && e.status === 404) {
          setState({ status: "notFound" });
          return;
        }
        throw e;
      }
    },
    // `reload` erzeugt eine neue Funktion und startet damit den Takt sofort neu.
    [id, rangeS, reload],
  );
  const error = usePolling(live ? load : null, live ? refreshIntervalMs(mode.info) : 0);

  return { state, error, refresh };
}
