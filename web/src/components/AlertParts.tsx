import {
  AlertTriangle,
  BellOff,
  BellRing,
  Check,
  ChevronRight,
  LoaderCircle,
  OctagonAlert,
} from "lucide-react";
import { useCallback, useState } from "react";

import {
  alertsApi,
  alertTitle,
  alertValueText,
  END_REASONS,
  formatMetricValue,
  formatSpan,
  type Alert,
  type Severity,
} from "../data/alerts";
import { demoAlerts } from "../data/alertsMock";
import type { Mode } from "../data/basecamp";
import { useActiveAlerts } from "../data/useAlerts";
import { usePolling } from "../data/usePolling";
import { errorText } from "../data/validation";
import { formatDateTime } from "../format";
import { Link, paths } from "../router";
import { Button, Card, CardHeader } from "./ui";

const SEVERITY: Record<Severity, { label: string; badge: string; dot: string; tile: string }> = {
  critical: {
    label: "Kritisch",
    badge: "bg-danger/15 text-danger-fg",
    dot: "bg-danger",
    tile: "bg-danger/15 text-danger-fg",
  },
  warning: {
    label: "Warnung",
    badge: "bg-warning/15 text-warning-fg",
    dot: "bg-warning",
    tile: "bg-warning/15 text-warning-fg",
  },
};

export function SeverityBadge({ severity }: { severity: Severity }) {
  const s = SEVERITY[severity];
  return (
    <span
      className={`inline-flex shrink-0 items-center gap-1.5 rounded-full px-2 py-0.5 text-xs font-medium ${s.badge}`}
    >
      <span className={`size-1.5 rounded-full ${s.dot}`} aria-hidden="true" />
      {s.label}
    </span>
  );
}

/** Ende eines Alarms im Verlauf: „Behoben“ (grün) oder der Grund (neutral) */
export function EndBadge({ reason }: { reason: string | null }) {
  const resolved = reason == null || reason === "resolved";
  return (
    <span
      className={`inline-flex shrink-0 items-center gap-1.5 rounded-full px-2 py-0.5 text-xs font-medium ${
        resolved ? "bg-success/15 text-success-fg" : "bg-surface-raised text-fg-secondary"
      }`}
    >
      {resolved && <span className="size-1.5 rounded-full bg-success" aria-hidden="true" />}
      {END_REASONS[reason ?? "resolved"] ?? reason}
    </span>
  );
}

function SeverityTile({ severity }: { severity: Severity }) {
  const Icon = severity === "critical" ? OctagonAlert : AlertTriangle;
  return (
    <span
      className={`grid size-9 shrink-0 place-items-center rounded-tile ${SEVERITY[severity].tile}`}
    >
      <Icon className="size-[18px]" strokeWidth={1.75} aria-hidden="true" />
    </span>
  );
}

/** Zählt laufende Alarme für die Navigation; ohne Alarme nichts. */
export function AlertCountBadge({ corner = false }: { corner?: boolean }) {
  const { alerts } = useActiveAlerts();
  if (alerts.length === 0) return null;
  const critical = alerts.some((a) => a.severity === "critical");
  return (
    <span
      className={`grid h-[18px] min-w-[18px] place-items-center rounded-full px-1 font-mono text-[11px] leading-none font-semibold tabular-nums ${
        critical ? "bg-danger text-white" : "bg-warning text-black"
      } ${corner ? "absolute -top-1.5 left-[calc(50%+4px)]" : "ml-2"}`}
      aria-label={`${alerts.length} aktive Alarme`}
    >
      {alerts.length > 99 ? "99+" : alerts.length}
    </span>
  );
}

// ---------------------------------------------------------------------------------------------
// Laufende Alarme

/** Bestätigen bzw. Bestätigung zurücknehmen; im Demo-Modus nur lokal. */
function useAcknowledge(demo: boolean) {
  const { replace } = useActiveAlerts();
  const [busy, setBusy] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const toggle = useCallback(
    async (alert: Alert) => {
      const ack = alert.acknowledgedMs == null;
      setError(null);
      if (demo) {
        replace({
          ...alert,
          acknowledgedMs: ack ? Date.now() : null,
          acknowledgedBy: ack ? "demo" : null,
        });
        return;
      }
      setBusy(alert.id);
      try {
        replace(await alertsApi.acknowledge(alert.id, ack));
      } catch (e) {
        setError(errorText(e));
      }
      setBusy(null);
    },
    [demo, replace],
  );
  return { toggle, busy, error };
}

interface ListProps {
  alerts: Alert[];
  nowMs: number;
  demo: boolean;
  /** Scout-Namen verlinken (nicht auf der Detailseite des Scouts selbst) */
  showScout?: boolean;
}

export function ActiveAlertList({ alerts, nowMs, demo, showScout = true }: ListProps) {
  const { toggle, busy, error } = useAcknowledge(demo);
  return (
    <>
      {error && <p className="text-xs text-danger-fg">{error}</p>}
      <ul className="flex flex-col">
        {alerts.map((a) => {
          const acked = a.acknowledgedMs != null;
          return (
            <li
              key={a.id}
              className="flex flex-col gap-3 border-t border-border py-3 first:border-t-0 first:pt-0 last:pb-0 sm:flex-row sm:items-center sm:justify-between"
            >
              <div className="flex min-w-0 items-start gap-3">
                <SeverityTile severity={a.severity} />
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <span className="text-sm font-medium text-fg">
                      {showScout && (
                        <>
                          <Link to={paths.scout(a.scoutId)} className="hover:underline">
                            {a.scoutName}
                          </Link>
                          <span className="text-fg-muted"> · </span>
                        </>
                      )}
                      {alertTitle(a)}
                    </span>
                    <SeverityBadge severity={a.severity} />
                    {acked && (
                      <span className="inline-flex items-center gap-1 rounded-full bg-surface-raised px-2 py-0.5 text-xs font-medium text-fg-secondary">
                        <Check className="size-3" aria-hidden="true" />
                        Bestätigt
                      </span>
                    )}
                  </div>
                  <p
                    className={`mt-1 text-[13px] text-fg-secondary ${a.metric === "error" ? "font-mono text-xs break-words" : ""}`}
                  >
                    {alertValueText(a)}
                  </p>
                  <p className="mt-0.5 text-xs text-fg-muted">
                    <span title={formatDateTime(a.startedMs)}>
                      seit {formatSpan(nowMs - a.startedMs)}
                    </span>
                    {" · "}Regel „{a.ruleName}“
                    {!a.notified && (
                      <span className="inline-flex items-center gap-1">
                        {" · "}
                        <BellOff className="size-3" aria-hidden="true" />
                        ohne Benachrichtigung
                      </span>
                    )}
                    {acked && a.acknowledgedBy && <> · bestätigt von {a.acknowledgedBy}</>}
                  </p>
                </div>
              </div>
              <Button
                compact
                variant={acked ? "ghost" : "secondary"}
                onClick={() => toggle(a)}
                disabled={busy === a.id}
                className="self-end sm:self-center"
              >
                {busy === a.id ? (
                  <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />
                ) : (
                  !acked && <Check className="size-4" aria-hidden="true" />
                )}
                {acked ? "Zurücknehmen" : "Bestätigen"}
              </Button>
            </li>
          );
        })}
      </ul>
    </>
  );
}

/** Kompakter Hinweis auf der Übersicht; ohne laufende Alarme nichts. */
export function ActiveAlertsBanner() {
  const { alerts } = useActiveAlerts();
  if (alerts.length === 0) return null;
  const critical = alerts.filter((a) => a.severity === "critical").length;
  const shown = alerts.slice(0, 3);
  return (
    <Link
      to={paths.alerts()}
      className={`group flex items-center gap-3 rounded-tile px-4 py-3 transition-colors duration-150 ${
        critical > 0 ? "bg-danger/10 hover:bg-danger/15" : "bg-warning/12 hover:bg-warning/20"
      }`}
    >
      <BellRing
        className={`size-5 shrink-0 ${critical > 0 ? "text-danger-fg" : "text-warning-fg"}`}
        strokeWidth={1.75}
        aria-hidden="true"
      />
      <div className="min-w-0 flex-1">
        <p className="text-sm font-medium text-fg">
          {alerts.length === 1 ? "1 aktiver Alarm" : `${alerts.length} aktive Alarme`}
          {critical > 0 && (
            <span className="font-normal text-danger-fg"> · {critical} kritisch</span>
          )}
        </p>
        <p className="mt-0.5 truncate text-[13px] text-fg-secondary">
          {shown.map((a) => `${a.scoutName}: ${alertTitle(a)}`).join(" · ")}
          {alerts.length > shown.length && ` · +${alerts.length - shown.length}`}
        </p>
      </div>
      <span className="hidden shrink-0 items-center gap-1 text-sm font-medium text-fg-secondary group-hover:text-fg sm:inline-flex">
        Alle Alarme
      </span>
      <ChevronRight className="size-4 shrink-0 text-fg-muted" aria-hidden="true" />
    </Link>
  );
}

/** Laufende Alarme eines Scouts auf seiner Detailseite; ohne Alarme nichts. */
export function ScoutActiveAlerts({
  scoutId,
  nowMs,
  demo,
}: {
  scoutId: string;
  nowMs: number;
  demo: boolean;
}) {
  const { alerts } = useActiveAlerts();
  const mine = alerts.filter((a) => a.scoutId === scoutId);
  if (mine.length === 0) return null;
  return (
    <Card className="flex flex-col gap-4">
      <CardHeader
        title={mine.length === 1 ? "1 aktiver Alarm" : `${mine.length} aktive Alarme`}
        actions={
          <Link to={paths.alerts()} className="text-[13px] font-medium text-link hover:underline">
            Alle Alarme
          </Link>
        }
      />
      <ActiveAlertList alerts={mine} nowMs={nowMs} demo={demo} showScout={false} />
    </Card>
  );
}

const SCOUT_HISTORY = 5;

/** Die letzten beendeten Alarme eines Scouts. */
export function ScoutAlertHistory({ mode, scoutId }: { mode: Mode; scoutId: string }) {
  const [history, setHistory] = useState<Alert[] | null>(null);
  const load = useCallback(
    async (signal: AbortSignal) => {
      if (mode.kind === "demo") {
        setHistory(
          demoAlerts(Date.now())
            .filter((a) => a.endedMs != null && a.scoutId === scoutId)
            .slice(0, SCOUT_HISTORY),
        );
        return;
      }
      setHistory(
        await alertsApi.alerts({ state: "ended", scout: scoutId, limit: SCOUT_HISTORY }, signal),
      );
    },
    [mode.kind, scoutId],
  );
  // Selten genug: Beendete Alarme ändern sich kaum.
  usePolling(mode.kind === "loading" ? null : load, 60_000);

  return (
    <Card className="flex flex-col gap-3">
      <CardHeader title="Alarm-Verlauf" subtitle="Zuletzt beendete Alarme dieses Scouts" />
      {history == null ? null : history.length === 0 ? (
        <p className="py-4 text-sm text-fg-secondary">Bisher keine Alarme.</p>
      ) : (
        <ul className="flex flex-col">
          {history.map((a) => (
            <li
              key={a.id}
              className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1 border-t border-border py-2.5 text-sm first:border-t-0"
            >
              <span className="flex min-w-0 items-center gap-2">
                <span
                  className={`size-2 shrink-0 rounded-full ${SEVERITY[a.severity].dot}`}
                  aria-hidden="true"
                />
                <span className="truncate text-fg">{alertTitle(a)}</span>
                <EndBadge reason={a.endReason} />
              </span>
              <span className="font-mono text-xs text-fg-muted tabular-nums">
                {formatDateTime(a.startedMs)} · {formatSpan((a.endedMs ?? 0) - a.startedMs)}
                {a.peak != null && a.metric !== "offline" && a.metric !== "error" && (
                  <> · Spitze {formatMetricValue(a.metric, a.peak)}</>
                )}
              </span>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}
