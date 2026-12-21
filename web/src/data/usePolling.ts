import { useEffect, useState } from "react";

/**
 * Ruft `load` sofort und danach im Takt `intervalMs` auf. Im Hintergrund-Tab wird pausiert und
 * beim Zurückkehren sofort nachgeladen; der erste Abruf läuft immer (auch in eingebetteten Frames).
 * Eine neue `load`-Funktion (z. B. anderer Zeitraum) startet den Takt neu.
 *
 * Liefert den Fehler des letzten Abrufs, null nach einem erfolgreichen.
 */
export function usePolling(
  load: ((signal: AbortSignal) => Promise<void>) | null,
  intervalMs: number,
): string | null {
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!load) return;
    const abort = new AbortController();
    let timer: number | undefined;
    let running = false;
    let loaded = false;

    const tick = async () => {
      if (running) return;
      running = true;
      window.clearTimeout(timer);
      if (!loaded || !document.hidden) {
        try {
          await load(abort.signal);
          loaded = true;
          setError(null);
        } catch (e) {
          if (abort.signal.aborted) return;
          setError(e instanceof Error ? e.message : String(e));
        }
      }
      running = false;
      if (!abort.signal.aborted) timer = window.setTimeout(tick, intervalMs);
    };

    const onVisible = () => {
      if (!document.hidden) void tick();
    };

    void tick();
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      abort.abort();
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [load, intervalMs]);

  return error;
}
