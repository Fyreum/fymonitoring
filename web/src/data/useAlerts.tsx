// Laufende Alarme für Navigation, Übersicht und Detailseite (ein gemeinsamer Abruf) sowie Regeln,
// Kanäle und Verlauf für die Einstellungen. Im Demo-Modus aus alertsMock.ts, Änderungen bleiben
// dann lokal.

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";

import { api } from "./api";
import { alertsApi, type Alert, type AlertChannel, type AlertRule } from "./alerts";
import { demoAlerts, demoChannels, demoRules } from "./alertsMock";
import { refreshIntervalMs, type Mode } from "./basecamp";
import { demoScouts } from "./mock";
import { usePolling } from "./usePolling";

export type AlertsSource = "loading" | "live" | "demo";

interface ActiveAlerts {
  source: AlertsSource;
  /** Laufende Alarme, kritische zuerst, dann die neuesten */
  alerts: Alert[];
  error: string | null;
  refresh: () => void;
  /** Ersetzt einen Alarm sofort (z. B. nach dem Bestätigen), ohne auf den nächsten Abruf zu warten */
  replace: (alert: Alert) => void;
}

const ActiveAlertsContext = createContext<ActiveAlerts>({
  source: "loading",
  alerts: [],
  error: null,
  refresh: () => {},
  replace: () => {},
});

function sortActive(alerts: Alert[]): Alert[] {
  return [...alerts].sort(
    (a, b) =>
      (a.severity === b.severity ? 0 : a.severity === "critical" ? -1 : 1) ||
      b.startedMs - a.startedMs,
  );
}

export function ActiveAlertsProvider({ mode, children }: { mode: Mode; children: ReactNode }) {
  const [alerts, setAlerts] = useState<Alert[] | null>(null);
  const [reload, setReload] = useState(0);
  const refresh = useCallback(() => setReload((n) => n + 1), []);

  useEffect(() => {
    if (mode.kind !== "demo") return;
    setAlerts(sortActive(demoAlerts(Date.now()).filter((a) => a.endedMs == null)));
  }, [mode.kind]);

  const live = mode.kind === "live";
  const load = useCallback(
    async (signal: AbortSignal) => {
      setAlerts(sortActive(await alertsApi.alerts({ state: "active", limit: 500 }, signal)));
    },
    // `reload` startet den Takt sofort neu.
    [reload],
  );
  const error = usePolling(live ? load : null, live ? refreshIntervalMs(mode.info) : 0);

  const replace = useCallback((alert: Alert) => {
    setAlerts((list) => list && list.map((a) => (a.id === alert.id ? alert : a)));
  }, []);

  const value = useMemo<ActiveAlerts>(
    () => ({
      source: mode.kind === "demo" ? "demo" : alerts == null ? "loading" : "live",
      alerts: alerts ?? [],
      error,
      refresh,
      replace,
    }),
    [mode.kind, alerts, error, refresh, replace],
  );
  return <ActiveAlertsContext.Provider value={value}>{children}</ActiveAlertsContext.Provider>;
}

export function useActiveAlerts(): ActiveAlerts {
  return useContext(ActiveAlertsContext);
}

// ---------------------------------------------------------------------------------------------
// Regeln, Kanäle und Verlauf

export interface HistoryFilter {
  scout: string;
  rule: string;
  limit: number;
}

export const HISTORY_PAGE = 50;

export interface ScoutOption {
  id: string;
  name: string;
  tags: string[];
}

export interface AlertSettingsData {
  source: AlertsSource;
  rules: AlertRule[];
  channels: AlertChannel[];
  /** Beendete Alarme nach Filter, neueste zuerst */
  history: Alert[];
  scouts: ScoutOption[];
  error: string | null;
  refresh: () => void;
  /** Nur im Demo-Modus: lokale Änderungen */
  setRules: (update: (rules: AlertRule[]) => AlertRule[]) => void;
  setChannels: (update: (channels: AlertChannel[]) => AlertChannel[]) => void;
}

interface Loaded {
  rules: AlertRule[];
  channels: AlertChannel[];
  history: Alert[];
  scouts: ScoutOption[];
}

export function useAlertSettings(mode: Mode, filter: HistoryFilter): AlertSettingsData {
  const [data, setData] = useState<Loaded | null>(null);
  const [reload, setReload] = useState(0);
  const refresh = useCallback(() => setReload((n) => n + 1), []);

  useEffect(() => {
    if (mode.kind !== "demo") return;
    const now = Date.now();
    setData((prev) => ({
      rules: prev?.rules ?? demoRules(),
      channels: prev?.channels ?? demoChannels(now),
      history: demoAlerts(now)
        .filter((a) => a.endedMs != null)
        .filter((a) => !filter.scout || a.scoutId === filter.scout)
        .filter((a) => !filter.rule || String(a.ruleId) === filter.rule)
        .slice(0, filter.limit),
      scouts: demoScouts(now, 3600).map((s) => ({ id: s.id, name: s.name, tags: s.tags })),
    }));
  }, [mode.kind, filter.scout, filter.rule, filter.limit]);

  const live = mode.kind === "live";
  const load = useCallback(
    async (signal: AbortSignal) => {
      const [rules, channels, history, scouts] = await Promise.all([
        alertsApi.rules(signal),
        alertsApi.channels(signal),
        alertsApi.alerts(
          {
            state: "ended",
            scout: filter.scout || undefined,
            rule: filter.rule ? Number(filter.rule) : undefined,
            limit: filter.limit,
          },
          signal,
        ),
        api.scouts(signal),
      ]);
      setData({
        rules,
        channels,
        history,
        scouts: scouts.map((s) => ({ id: String(s.id), name: s.name, tags: s.tags })),
      });
    },
    [filter.scout, filter.rule, filter.limit, reload],
  );
  const error = usePolling(live ? load : null, live ? refreshIntervalMs(mode.info) : 0);

  const setRules = useCallback(
    (update: (rules: AlertRule[]) => AlertRule[]) =>
      setData((d) => d && { ...d, rules: update(d.rules) }),
    [],
  );
  const setChannels = useCallback(
    (update: (channels: AlertChannel[]) => AlertChannel[]) =>
      setData((d) => d && { ...d, channels: update(d.channels) }),
    [],
  );

  return {
    source: mode.kind === "demo" ? "demo" : data == null ? "loading" : "live",
    rules: data?.rules ?? [],
    channels: data?.channels ?? [],
    history: data?.history ?? [],
    scouts: data?.scouts ?? [],
    error,
    refresh,
    setRules,
    setChannels,
  };
}
