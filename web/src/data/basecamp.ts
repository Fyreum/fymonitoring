// Erkennt beim Start, ob ein Basecamp erreichbar ist und ob eine Sitzung besteht. Ohne Basecamp
// (z. B. `npm run dev` ohne Backend) oder mit `?demo` in der URL zeigt die UI Demo-Daten.

import { useCallback, useEffect, useMemo, useState } from "react";

import { api, UNAUTHORIZED_EVENT, type ApiBasecamp, type ApiUser } from "./api";

/** Was die Seiten brauchen: Demo-Daten oder das Basecamp, mit dem sie sprechen. */
export type Mode = { kind: "loading" } | { kind: "demo" } | { kind: "live"; info: ApiBasecamp };

export type SignedOutReason = "expired" | "signedOut";

export type Session =
  | { kind: "loading" }
  | { kind: "demo" }
  /** Basecamp erreichbar, aber nicht angemeldet; ohne Konto zeigt die UI die Einrichtung. */
  | { kind: "signedOut"; setupRequired: boolean; reason?: SignedOutReason }
  | { kind: "live"; info: ApiBasecamp; user: ApiUser };

function demoForced(): boolean {
  return new URLSearchParams(window.location.search).has("demo");
}

export function useSession() {
  const [session, setSession] = useState<Session>(() =>
    demoForced() ? { kind: "demo" } : { kind: "loading" },
  );

  const enter = useCallback(async (user: ApiUser, signal?: AbortSignal) => {
    const info = await api.basecamp(signal);
    setSession({ kind: "live", info, user });
  }, []);

  useEffect(() => {
    if (demoForced()) return;
    const abort = new AbortController();
    api
      .session(abort.signal)
      .then((s) =>
        s.user
          ? enter(s.user, abort.signal)
          : setSession({ kind: "signedOut", setupRequired: s.setup_required }),
      )
      .catch(() => {
        if (!abort.signal.aborted) setSession({ kind: "demo" });
      });
    return () => abort.abort();
  }, [enter]);

  // Sitzung abgelaufen oder auf dem Server beendet (z. B. `fybasecamp user passwd`).
  useEffect(() => {
    const expire = () =>
      setSession((s) =>
        s.kind === "live" ? { kind: "signedOut", setupRequired: false, reason: "expired" } : s,
      );
    window.addEventListener(UNAUTHORIZED_EVENT, expire);
    return () => window.removeEventListener(UNAUTHORIZED_EVENT, expire);
  }, []);

  const signOut = useCallback(async () => {
    try {
      await api.logout();
    } finally {
      setSession({ kind: "signedOut", setupRequired: false, reason: "signedOut" });
    }
  }, []);

  // Stabil, solange sich die Sitzung nicht ändert – Seiten hängen ihr Nachladen daran.
  const mode = useMemo<Mode>(
    () =>
      session.kind === "live"
        ? { kind: "live", info: session.info }
        : session.kind === "demo"
          ? { kind: "demo" }
          : { kind: "loading" },
    [session],
  );

  return { session, mode, signedIn: enter, signOut };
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
