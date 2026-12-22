import {
  AlertTriangle,
  BellOff,
  Check,
  CheckCheck,
  CircleCheck,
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
import { useNow } from "../data/useNow";
import { usePolling } from "../data/usePolling";
import { errorText } from "../data/validation";
import { formatDateTime } from "../format";
import { Link, paths } from "../router";
import { ALERT_BOX_ID } from "../shell";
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

/** Zahl der laufenden Alarme an der Glocke; ohne Alarme nichts. Der Button nennt sie im Namen. */
export function AlertCountBadge() {
  const { alerts } = useActiveAlerts();
  if (alerts.length === 0) return null;
  const critical = alerts.some((a) => a.severity === "critical");
  return (
    <span
      aria-hidden="true"
      className={`absolute -top-0.5 left-[calc(50%+2px)] grid h-[18px] min-w-[18px] place-items-center rounded-full px-1 font-mono text-[11px] leading-none font-semibold tabular-nums ring-2 ring-bg ${
        critical ? "bg-danger text-white" : "bg-warning text-black"
      }`}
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
  /** Für schmale Flächen (Alertbox, Übersicht): eine Zeile weniger, „Bestätigen“ als Icon */
  compact?: boolean;
}

export function ActiveAlertList({
  alerts,
  nowMs,
  demo,
  showScout = true,
  compact = false,
}: ListProps) {
  const { toggle, busy, error } = useAcknowledge(demo);
  return (
    <>
      {error && <p className="text-xs text-danger-fg">{error}</p>}
      <ul className="flex flex-col">
        {alerts.map((a) => {
          const acked = a.acknowledgedMs != null;
          if (compact) {
            return (
              <CompactAlert
                key={a.id}
                alert={a}
                nowMs={nowMs}
                busy={busy === a.id}
                onToggle={() => toggle(a)}
              />
            );
          }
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

function CompactAlert({
  alert: a,
  nowMs,
  busy,
  onToggle,
}: {
  alert: Alert;
  nowMs: number;
  busy: boolean;
  onToggle: () => void;
}) {
  const acked = a.acknowledgedMs != null;
  const action = acked ? "Bestätigung zurücknehmen" : "Bestätigen";
  const Icon = busy ? LoaderCircle : acked ? CheckCheck : Check;
  return (
    <li className="flex items-start gap-3 border-t border-border py-3 first:border-t-0 first:pt-0 last:pb-0">
      <SeverityTile severity={a.severity} />
      <div className="min-w-0 flex-1">
        <p className="text-sm font-medium text-fg">
          <span className="sr-only">{SEVERITY[a.severity].label}: </span>
          <Link to={paths.scout(a.scoutId)} className="hover:underline">
            {a.scoutName}
          </Link>
          <span className="text-fg-muted"> · </span>
          {alertTitle(a)}
        </p>
        <p className="mt-0.5 truncate text-[13px] text-fg-secondary" title={alertValueText(a)}>
          {alertValueText(a)}
        </p>
        <p className="mt-0.5 truncate text-xs text-fg-muted" title={`Regel „${a.ruleName}“`}>
          seit {formatSpan(nowMs - a.startedMs)}
          {acked && <> · bestätigt{a.acknowledgedBy && ` von ${a.acknowledgedBy}`}</>}
        </p>
      </div>
      <button
        type="button"
        onClick={onToggle}
        disabled={busy}
        aria-label={`${action}: ${a.scoutName}, ${alertTitle(a)}`}
        title={action}
        className={`grid size-8 shrink-0 place-items-center rounded-full transition-colors duration-150 hover:bg-surface-hover disabled:opacity-50 ${
          acked ? "text-success-fg" : "bg-surface-raised text-fg-secondary hover:text-fg"
        }`}
      >
        <Icon className={`size-4 ${busy ? "animate-spin" : ""}`} aria-hidden="true" />
      </button>
    </li>
  );
}

const OVERVIEW_ALERTS = 4;

/** Die wichtigsten laufenden Alarme auf der Übersicht; alle stehen in der Alertbox. */
export function ActiveAlertsCard({ demo }: { demo: boolean }) {
  const { alerts, source } = useActiveAlerts();
  const nowMs = useNow(alerts);
  const critical = alerts.filter((a) => a.severity === "critical").length;
  return (
    <Card className="flex h-full flex-col gap-4">
      <CardHeader
        title="Aktive Alarme"
        subtitle={
          alerts.length === 0 ? undefined : (
            <>
              {alerts.length} aktiv
              {critical > 0 && <span className="text-danger-fg"> · {critical} kritisch</span>}
            </>
          )
        }
        actions={alerts.length > OVERVIEW_ALERTS && <AllAlertsButton />}
      />
      {alerts.length === 0 ? (
        <p className="flex items-center gap-2 text-sm text-fg-secondary">
          {source === "loading" ? (
            "Lade …"
          ) : (
            <>
              <CircleCheck className="size-4 text-success-fg" aria-hidden="true" />
              Keine aktiven Alarme.
            </>
          )}
        </p>
      ) : (
        <ActiveAlertList
          alerts={alerts.slice(0, OVERVIEW_ALERTS)}
          nowMs={nowMs}
          demo={demo}
          compact
        />
      )}
    </Card>
  );
}

/** Öffnet die Alertbox der Seitenleiste */
function AllAlertsButton() {
  return (
    <button
      type="button"
      popoverTarget={ALERT_BOX_ID}
      className="text-[13px] font-medium text-link hover:underline"
    >
      Alle Alarme
    </button>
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
        actions={<AllAlertsButton />}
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
