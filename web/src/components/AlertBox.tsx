import { CircleCheck, History, SlidersHorizontal } from "lucide-react";

import { useActiveAlerts } from "../data/useAlerts";
import { useNow } from "../data/useNow";
import { ALERT_BOX_ID, closePopovers, useShell } from "../shell";
import { ActiveAlertList } from "./AlertParts";
import { Button, Notice } from "./ui";

/**
 * Laufende Alarme als Popover: über der Glocke der Seitenleiste, bei eingeklappter Leiste unter
 * der Glocke der Kopfzeile, mobil als Blatt am unteren Rand.
 */
export function AlertBox({ demo, collapsed }: { demo: boolean; collapsed: boolean }) {
  const { alerts, source, error } = useActiveAlerts();
  const { openSettings } = useShell();
  const nowMs = useNow(alerts);
  const critical = alerts.filter((a) => a.severity === "critical").length;

  return (
    <div
      id={ALERT_BOX_ID}
      popover="auto"
      role="dialog"
      aria-label="Aktive Alarme"
      onClick={(e) => {
        if (e.defaultPrevented && (e.target as Element).closest("a")) closePopovers();
      }}
      className={`fixed inset-auto m-0 max-h-[min(600px,calc(100dvh-84px))] w-auto flex-col overflow-hidden rounded-tile border border-border bg-surface text-fg shadow-[var(--overlay-shadow)] open:flex max-lg:bottom-[calc(60px+env(safe-area-inset-bottom))] max-sm:inset-x-3 sm:left-2.5 sm:w-[420px] ${
        collapsed ? "lg:top-[60px] lg:right-2.5 lg:left-auto" : "lg:bottom-[60px]"
      }`}
    >
      <header className="flex items-baseline justify-between gap-3 px-4 pt-3.5 pb-3">
        <h2 className="text-[15px] font-semibold tracking-[-0.01em]">Aktive Alarme</h2>
        {alerts.length > 0 && (
          <p className="text-xs text-fg-secondary">
            {alerts.length}
            {critical > 0 && <span className="text-danger-fg"> · {critical} kritisch</span>}
          </p>
        )}
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 pb-3.5">
        {error && (
          <div className="pb-3">
            <Notice tone="danger">Alarme nicht abrufbar: {error}</Notice>
          </div>
        )}
        {alerts.length > 0 ? (
          <ActiveAlertList alerts={alerts} nowMs={nowMs} demo={demo} compact />
        ) : (
          !error && (
            <p className="flex items-center gap-2 py-3 text-sm text-fg-secondary">
              {source === "loading" ? (
                "Lade …"
              ) : (
                <>
                  <CircleCheck className="size-4 text-success-fg" aria-hidden="true" />
                  Keine aktiven Alarme.
                </>
              )}
            </p>
          )
        )}
      </div>
      <footer className="flex gap-1 border-t border-border p-1.5">
        <Button compact variant="ghost" onClick={() => openSettings("rules")}>
          <SlidersHorizontal className="size-4" aria-hidden="true" />
          Regeln
        </Button>
        <Button compact variant="ghost" onClick={() => openSettings("history")}>
          <History className="size-4" aria-hidden="true" />
          Verlauf
        </Button>
      </footer>
    </div>
  );
}
