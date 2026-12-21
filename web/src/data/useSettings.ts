// Konten, eigene Sitzungen und Basecamp-Konfiguration für die Seite „Einstellungen“.
// Wird beim Öffnen und nach jeder Änderung geladen, nicht im Takt.

import { useCallback, useEffect, useState } from "react";

import {
  api,
  type ApiAccount,
  type ApiBasecamp,
  type ApiBasecampConfig,
  type ApiSessionEntry,
} from "./api";
import type { Mode } from "./basecamp";
import { demoAccounts, demoBasecamp, demoConfig, demoSessions } from "./mockSettings";
import { errorText } from "./validation";

export interface SettingsData {
  info: ApiBasecamp;
  config: ApiBasecampConfig;
  accounts: ApiAccount[];
  sessions: ApiSessionEntry[];
  /** Bezug für relative Zeitangaben */
  nowMs: number;
}

export type SettingsState =
  | { status: "loading" }
  | { status: "error"; error: string }
  | { status: "ready"; data: SettingsData };

export function useSettings(mode: Mode): { state: SettingsState; refresh: () => void } {
  const [state, setState] = useState<SettingsState>({ status: "loading" });
  const [reload, setReload] = useState(0);
  const refresh = useCallback(() => setReload((n) => n + 1), []);

  useEffect(() => {
    if (mode.kind === "loading") return;
    const nowMs = Date.now();
    if (mode.kind === "demo") {
      setState({
        status: "ready",
        data: {
          info: demoBasecamp(),
          config: demoConfig(),
          accounts: demoAccounts(nowMs),
          sessions: demoSessions(nowMs),
          nowMs,
        },
      });
      return;
    }
    const abort = new AbortController();
    Promise.all([
      api.basecamp(abort.signal),
      api.basecampConfig(abort.signal),
      api.users(abort.signal),
      api.sessions(abort.signal),
    ]).then(
      ([info, config, accounts, sessions]) =>
        setState({
          status: "ready",
          data: { info, config, accounts, sessions, nowMs: Date.now() },
        }),
      (err) => {
        // Bereits Geladenes bleibt stehen; nur ohne Daten zeigt die Seite den Fehler.
        if (!abort.signal.aborted) {
          setState((s) => (s.status === "ready" ? s : { status: "error", error: errorText(err) }));
        }
      },
    );
    return () => abort.abort();
  }, [mode, reload]);

  return { state, refresh };
}

/** Kurzbeschreibung eines Browsers aus dem User-Agent, z. B. „Firefox auf Windows“. */
export function describeUserAgent(ua: string | null): { label: string; mobile: boolean } {
  if (!ua) return { label: "Unbekanntes Gerät", mobile: false };
  const browser = (
    [
      [/Edg(A|iOS)?\//, "Edge"],
      [/OPR\/|Opera/, "Opera"],
      [/Firefox\/|FxiOS\//, "Firefox"],
      [/Chrome\/|CriOS\//, "Chrome"],
      [/Version\/[\d.]+.*Safari\//, "Safari"],
      [/^curl\//, "curl"],
    ] as const
  ).find(([re]) => re.test(ua))?.[1];
  const os = (
    [
      [/iPhone|iPad|iPod/, "iOS"],
      [/Android/, "Android"],
      [/Windows/, "Windows"],
      [/Mac OS X|Macintosh/, "macOS"],
      [/CrOS/, "ChromeOS"],
      [/Linux/, "Linux"],
    ] as const
  ).find(([re]) => re.test(ua))?.[1];
  const mobile = /Mobile|iPhone|Android/.test(ua);
  if (browser && os) return { label: `${browser} auf ${os}`, mobile };
  if (browser) return { label: browser, mobile };
  if (os) return { label: `Browser auf ${os}`, mobile };
  return { label: ua.split(/[\s/]/)[0] || "Unbekanntes Gerät", mobile };
}
