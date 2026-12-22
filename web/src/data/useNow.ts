import { useEffect, useState } from "react";

/** Aktuelle Zeit für relative Angaben („seit 12 Min.“); läuft mit und springt bei neuen Daten nach. */
export function useNow(data: unknown): number {
  const [nowMs, setNowMs] = useState(() => Date.now());
  useEffect(() => {
    const t = window.setInterval(() => setNowMs(Date.now()), 30_000);
    return () => window.clearInterval(t);
  }, []);
  useEffect(() => setNowMs(Date.now()), [data]);
  return nowMs;
}
