import {
  Bell,
  CircleArrowUp,
  CircleUserRound,
  LayoutGrid,
  Monitor,
  Moon,
  PanelLeft,
  Plus,
  Settings,
  Sun,
  Table2,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ComponentPropsWithoutRef } from "react";

import { useCurrentFleet, type ScoutRow } from "../data/fleetContext";
import { THRESHOLDS } from "../data/model";
import { matchesSearch, rowMetrics, sortRows } from "../data/scoutFilters";
import { useActiveAlerts } from "../data/useAlerts";
import { formatRelative } from "../format";
import { Link, paths, useRoute } from "../router";
import { ALERT_BOX_ID, closePopovers, PROFILE_ID, SIDEBAR_ID, useShell } from "../shell";
import { useTheme, type ThemePreference } from "../theme";
import { AlertCountBadge } from "./AlertParts";
import { SearchField } from "./ScoutParts";
import { Button, MiniMeter, Segmented, StatusDot, statusLabel } from "./ui";

/** Logo-Kachel und Wortmarke, ohne Link (z. B. auf der Anmeldeseite) */
export function LogoMark() {
  return (
    <span className="flex items-center gap-2.5">
      <span className="grid size-7 place-items-center rounded-[9px] bg-primary text-on-primary">
        <svg viewBox="0 0 64 64" className="size-[18px]" aria-hidden="true">
          <path
            d="M10 36h10l6-14 10 24 6-14h12"
            fill="none"
            stroke="currentColor"
            strokeWidth="6"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      </span>
      <span className="text-[15px] font-semibold tracking-[-0.01em]">FyMonitoring</span>
    </span>
  );
}

function Logo() {
  return (
    <Link to={paths.overview()} aria-label="FyMonitoring – Übersicht" className="rounded-[9px]">
      <LogoMark />
    </Link>
  );
}

export function ThemeSwitch() {
  const { preference, setPreference } = useTheme();
  return (
    <Segmented<ThemePreference>
      label="Farbschema"
      value={preference}
      onChange={setPreference}
      options={[
        { value: "auto", label: <Monitor className="size-4" />, ariaLabel: "Automatisch" },
        { value: "light", label: <Sun className="size-4" />, ariaLabel: "Hell" },
        { value: "dark", label: <Moon className="size-4" />, ariaLabel: "Dunkel" },
      ]}
    />
  );
}

const ICON_BUTTON =
  "relative grid size-9 shrink-0 place-items-center rounded-full text-fg-secondary transition-colors duration-150 hover:bg-surface-hover hover:text-fg";

/** Runder Icon-Button; `label` ist zugänglicher Name und Tooltip. */
function IconButton({
  label,
  className = "",
  ...rest
}: ComponentPropsWithoutRef<"button"> & { label: string }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      className={`${ICON_BUTTON} ${className}`}
      {...rest}
    />
  );
}

const icon = { className: "size-[18px]", strokeWidth: 1.75, "aria-hidden": true } as const;

function AlertsButton() {
  const { alerts } = useActiveAlerts();
  return (
    <IconButton
      label={alerts.length > 0 ? `Alarme (${alerts.length} aktiv)` : "Alarme"}
      popoverTarget={ALERT_BOX_ID}
    >
      <Bell {...icon} />
      <AlertCountBadge />
    </IconButton>
  );
}

/** Kopfzeile, solange die Seitenleiste nicht fest sichtbar ist (mobil oder eingeklappt) */
export function TopBar({ collapsed, onExpand }: { collapsed: boolean; onExpand: () => void }) {
  return (
    <header
      className={`sticky top-0 z-20 border-b border-border bg-bg/85 backdrop-blur-md ${collapsed ? "" : "lg:hidden"}`}
    >
      <div className="flex h-14 items-center gap-1.5 px-2.5">
        <IconButton label="Seitenleiste öffnen" popoverTarget={SIDEBAR_ID} className="lg:hidden">
          <PanelLeft {...icon} />
        </IconButton>
        <IconButton label="Seitenleiste ausklappen" onClick={onExpand} className="max-lg:hidden">
          <PanelLeft {...icon} />
        </IconButton>
        <Logo />
        <div className="ml-auto">
          <AlertsButton />
        </div>
      </div>
    </header>
  );
}

/**
 * Seitenleiste: oben die Scouts als Karten, unten Einstellungen, Profil und Alarme. Ab `lg` fest
 * am linken Rand, darunter dasselbe Element als Popover (Schublade) – der Browser liefert damit
 * Schließen per Escape und Klick daneben, und Profil sowie Alertbox zählen als verschachtelt.
 */
export function Sidebar({
  collapsed,
  onCollapse,
  userName,
}: {
  collapsed: boolean;
  onCollapse: () => void;
  userName: string;
}) {
  const { openSettings, openAddScout } = useShell();
  const route = useRoute();
  const { rows } = useCurrentFleet();
  const [query, setQuery] = useState("");

  return (
    <aside
      id={SIDEBAR_ID}
      popover="auto"
      aria-label="Seitenleiste"
      // Nach dem Navigieren die Schublade schließen (nicht bei Strg-Klick in einen neuen Tab).
      onClick={(e) => {
        if (e.defaultPrevented && (e.target as Element).closest("a")) closePopovers();
      }}
      className={`fixed inset-y-0 right-auto left-0 z-30 m-0 h-dvh max-h-none w-[min(300px,calc(100vw-48px))] -translate-x-full flex-col border-r border-border bg-bg text-fg transition-[translate,display,overlay] transition-discrete duration-200 backdrop:bg-black/55 open:flex open:translate-x-0 lg:w-[272px] lg:translate-x-0 lg:transition-none lg:backdrop:hidden starting:open:-translate-x-full lg:starting:open:translate-x-0 ${
        collapsed ? "" : "lg:flex"
      }`}
    >
      <div className="flex h-14 shrink-0 items-center gap-1.5 px-2.5">
        <IconButton
          label="Seitenleiste schließen"
          popoverTarget={SIDEBAR_ID}
          popoverTargetAction="hide"
          className="lg:hidden"
        >
          <PanelLeft {...icon} />
        </IconButton>
        <IconButton label="Seitenleiste einklappen" onClick={onCollapse} className="max-lg:hidden">
          <PanelLeft {...icon} />
        </IconButton>
        <Logo />
      </div>

      <nav aria-label="Hauptnavigation" className="flex min-h-0 flex-1 flex-col">
        <div className="flex flex-col gap-2 px-2.5 pb-2.5">
          <Link
            to={paths.overview()}
            aria-current={route.page === "overview" ? "page" : undefined}
            className="flex h-9 items-center gap-2.5 rounded-xl px-2.5 text-sm font-medium text-fg-secondary transition-colors duration-150 hover:bg-surface-hover hover:text-fg aria-[current]:bg-surface-raised aria-[current]:text-fg"
          >
            <LayoutGrid {...icon} />
            Übersicht
          </Link>
          <div className="flex items-center gap-0.5">
            <SearchField value={query} onChange={setQuery} placeholder="Suchen" />
            <Link
              to={paths.scouts()}
              aria-label="Alle Scouts als Tabelle"
              title="Alle Scouts als Tabelle"
              aria-current={route.page === "scouts" ? "page" : undefined}
              className={`${ICON_BUTTON} ml-1 aria-[current]:bg-surface-raised aria-[current]:text-fg`}
            >
              <Table2 {...icon} />
            </Link>
            <IconButton label="Scout hinzufügen" onClick={openAddScout}>
              <Plus {...icon} />
            </IconButton>
          </div>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-2.5 pb-3">
          <ScoutCards query={query} activeId={route.page === "scout" ? route.id : null} />
        </div>
      </nav>

      <div className="flex shrink-0 items-center gap-1 border-t border-border px-2.5 pt-2 pb-[calc(8px+env(safe-area-inset-bottom))]">
        <IconButton label="Einstellungen" onClick={() => openSettings()}>
          <Settings {...icon} />
        </IconButton>
        <IconButton label={`Profil: ${userName}`} popoverTarget={PROFILE_ID}>
          <CircleUserRound {...icon} />
        </IconButton>
        <span className="ml-auto truncate font-mono text-[11px] text-fg-secondary tabular-nums">
          {rows.length > 0 &&
            `${rows.filter((r) => r.status !== "offline").length}/${rows.length} online`}
        </span>
        <div className="ml-1">
          <AlertsButton />
        </div>
      </div>
    </aside>
  );
}

function ScoutCards({ query, activeId }: { query: string; activeId: string | null }) {
  const { rows, source, nowMs, error } = useCurrentFleet();
  const { openAddScout } = useShell();
  const shown = useMemo(
    () =>
      sortRows(
        rows.filter((r) => matchesSearch(r.scout, query)),
        "name",
        "asc",
      ),
    [rows, query],
  );

  if (source === "loading") {
    if (error)
      return <p className="px-2.5 py-4 text-[13px] text-fg-secondary">Keine Verbindung.</p>;
    return (
      <div className="flex flex-col gap-1.5" role="status" aria-label="Lade Scouts">
        {[0, 1, 2].map((i) => (
          <div key={i} className="h-[92px] animate-pulse rounded-tile bg-surface-raised" />
        ))}
      </div>
    );
  }
  if (rows.length === 0) {
    return (
      <div className="flex flex-col items-start gap-3 px-2.5 py-4">
        <p className="text-[13px] text-fg-secondary">Noch keine Scouts.</p>
        <Button compact onClick={openAddScout}>
          <Plus className="size-4" aria-hidden="true" />
          Scout hinzufügen
        </Button>
      </div>
    );
  }
  if (shown.length === 0) {
    return <p className="px-2.5 py-4 text-[13px] text-fg-secondary">Keine Treffer.</p>;
  }
  return (
    <ul className="flex flex-col gap-1.5" aria-label="Scouts">
      {shown.map((row) => (
        <ScoutCard key={row.scout.id} row={row} nowMs={nowMs} active={row.scout.id === activeId} />
      ))}
    </ul>
  );
}

const STATUS_TEXT = {
  online: "sr-only",
  warning: "text-warning-fg",
  critical: "text-danger-fg",
  offline: "text-fg-secondary",
} as const;

function ScoutCard({ row, nowMs, active }: { row: ScoutRow; nowMs: number; active: boolean }) {
  const { scout, status } = row;
  const m = rowMetrics(row);
  const ref = useRef<HTMLLIElement>(null);

  // Bei direktem Aufruf einer Detailseite kann die Karte außerhalb des sichtbaren Teils liegen.
  useEffect(() => {
    if (active) ref.current?.scrollIntoView({ block: "nearest" });
  }, [active]);

  return (
    <li ref={ref} className="relative">
      <Link
        to={paths.scout(scout.id)}
        aria-current={active ? "page" : undefined}
        className={`flex flex-col gap-2 rounded-tile border px-3 py-2.5 transition-colors duration-150 ${
          active
            ? "border-border-strong bg-surface-raised"
            : "border-transparent bg-surface hover:bg-surface-hover"
        }`}
      >
        <div>
          <div className="flex items-center gap-2">
            <StatusDot status={status} />
            <span className="truncate text-sm font-medium">{scout.name}</span>
            {scout.update.availableBuild != null && (
              <span title={`Update auf b${scout.update.availableBuild} verfügbar`}>
                <CircleArrowUp
                  className="size-3.5 shrink-0 text-warning-fg"
                  aria-label="Update verfügbar"
                />
              </span>
            )}
            <span className={`ml-auto shrink-0 text-xs font-medium ${STATUS_TEXT[status]}`}>
              {statusLabel(status)}
            </span>
          </div>
          <p className="mt-0.5 truncate pl-4 font-mono text-[11px] text-fg-muted">
            {scout.hostname}
          </p>
        </div>
        {status === "offline" ? (
          <p className="truncate pl-4 text-xs text-fg-secondary" title={scout.error ?? undefined}>
            {scout.lastSeenMs == null
              ? "Noch nie erreicht"
              : `Zuletzt erreicht ${formatRelative(scout.lastSeenMs, nowMs)}`}
          </p>
        ) : (
          <div className="grid grid-cols-3 gap-3">
            <MiniMeter label="CPU" value={m.cpu} thresholds={THRESHOLDS.cpu} />
            <MiniMeter label="RAM" value={m.mem} thresholds={THRESHOLDS.mem} />
            <MiniMeter
              label="Disk"
              title={m.diskMount ? `Disk ${m.diskMount}` : undefined}
              value={m.disk}
              thresholds={THRESHOLDS.disk}
            />
          </div>
        )}
      </Link>
    </li>
  );
}
