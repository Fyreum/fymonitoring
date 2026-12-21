import { CircleArrowUp, LoaderCircle, Lock, Plus, Search, X } from "lucide-react";

import {
  diskPct,
  fullestDisk,
  lastValue,
  THRESHOLDS,
  updateInProgress,
  type Scout,
  type ScoutStatus,
} from "../data/model";
import { formatRelative } from "../format";
import { Link, navigate, paths, type BackTarget } from "../router";
import { Button, Card, Chip, StatusBadge, StatusDot, statusLabel, UsageBar } from "./ui";

export type StatusFilter = "all" | ScoutStatus;

export interface ScoutRow {
  scout: Scout;
  status: ScoutStatus;
}

interface Props {
  rows: ScoutRow[];
  /** Anzahl je Status über alle Scouts (unabhängig vom Statusfilter) */
  counts: Record<StatusFilter, number>;
  query: string;
  onQueryChange: (query: string) => void;
  status: StatusFilter;
  onStatusChange: (status: StatusFilter) => void;
  nowMs: number;
  onAdd: () => void;
}

export const STATUS_FILTERS: StatusFilter[] = ["all", "online", "warning", "critical", "offline"];

/** Von der Übersicht aus führt der Zurück-Link der Detailseite wieder hierher. */
const BACK_TO_OVERVIEW: BackTarget = { to: paths.overview(), label: "Übersicht" };

export function ScoutList({
  rows,
  counts,
  query,
  onQueryChange,
  status,
  onStatusChange,
  nowMs,
  onAdd,
}: Props) {
  const addButton = (className: string) => (
    <Button compact onClick={onAdd} className={className}>
      <Plus className="size-4" aria-hidden="true" />
      Hinzufügen
    </Button>
  );
  return (
    <Card className="flex min-w-0 flex-col gap-4 !p-0">
      <div className="flex flex-col gap-3 px-4 pt-4 sm:px-5 sm:pt-5 lg:flex-row lg:items-center lg:justify-between">
        <div className="flex items-center justify-between gap-3">
          <h2 className="text-[15px] font-semibold tracking-[-0.01em]">Scouts</h2>
          {addButton("lg:hidden")}
        </div>
        <div className="flex min-w-0 flex-col gap-3 sm:flex-row sm:items-center">
          <div className="-mx-4 flex gap-2 overflow-x-auto px-4 sm:mx-0 sm:px-0">
            {STATUS_FILTERS.map((f) => (
              <Chip
                key={f}
                active={status === f}
                onClick={() => onStatusChange(f)}
                count={counts[f]}
              >
                {f === "all" ? "Alle" : statusLabel(f)}
              </Chip>
            ))}
          </div>
          <SearchField value={query} onChange={onQueryChange} />
          {addButton("hidden lg:inline-flex")}
        </div>
      </div>

      {rows.length === 0 ? (
        <p className="px-5 pt-6 pb-10 text-center text-sm text-fg-secondary">
          Keine Scouts für diesen Filter.
        </p>
      ) : (
        <>
          <ScoutTable rows={rows} nowMs={nowMs} />
          <ul className="flex flex-col gap-2 px-3 pb-3 md:hidden">
            {rows.map((row) => (
              <ScoutCard key={row.scout.id} {...row} nowMs={nowMs} />
            ))}
          </ul>
        </>
      )}
    </Card>
  );
}

export function SearchField({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  return (
    <label className="relative flex h-9 w-full items-center sm:w-64">
      <Search
        className="pointer-events-none absolute left-3 size-4 text-fg-muted"
        aria-hidden="true"
      />
      <input
        type="search"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder="Name, Host oder Tag"
        aria-label="Scouts durchsuchen"
        className="h-full w-full rounded-full border border-border bg-surface-sunken pr-9 pl-9 text-sm text-fg placeholder:text-fg-muted focus:border-border-strong focus:outline-none [&::-webkit-search-cancel-button]:hidden"
      />
      {value && (
        <button
          type="button"
          onClick={() => onChange("")}
          aria-label="Suche leeren"
          className="absolute right-2 grid size-6 place-items-center rounded-full text-fg-muted hover:bg-surface-hover hover:text-fg"
        >
          <X className="size-3.5" />
        </button>
      )}
    </label>
  );
}

function metrics(scout: Scout) {
  const disk = fullestDisk(scout);
  return {
    cpu: lastValue(scout.series.cpu),
    mem: lastValue(scout.series.mem),
    disk: disk ? diskPct(disk) : null,
    diskMount: disk?.mount,
  };
}

interface RowContext {
  nowMs: number;
}

function ScoutTable({ rows, nowMs }: { rows: ScoutRow[] } & RowContext) {
  return (
    <div className="hidden pb-2 md:block">
      <table className="w-full table-fixed border-collapse text-left text-sm">
        <thead>
          <tr className="eyebrow">
            <th className="w-[26%] py-2 pr-3 pl-5 font-medium">Scout</th>
            <th className="hidden w-[16%] px-3 py-2 font-medium xl:table-cell">Tags</th>
            <th className="px-3 py-2 font-medium">CPU</th>
            <th className="px-3 py-2 font-medium">RAM</th>
            <th className="px-3 py-2 font-medium">Disk</th>
            <th className="w-[17%] px-3 py-2 font-medium">Version</th>
            <th className="w-[12%] py-2 pr-5 pl-3 text-right font-medium">Zuletzt</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(({ scout, status }) => {
            const m = metrics(scout);
            const offline = status === "offline";
            return (
              <tr
                key={scout.id}
                // Ganze Zeile klickbar; Tastatur und Screenreader nutzen den Link im Namen.
                onClick={(e) => {
                  if ((e.target as Element).closest("a, button")) return;
                  navigate(paths.scout(scout.id), { back: BACK_TO_OVERVIEW });
                }}
                className="cursor-pointer border-t border-border transition-colors duration-150 hover:bg-surface-hover"
              >
                <td className="py-3 pr-3 pl-5">
                  <div className="flex min-w-0 items-center gap-3">
                    <StatusDot status={status} />
                    <div className="min-w-0">
                      <Link
                        to={paths.scout(scout.id)}
                        back={BACK_TO_OVERVIEW}
                        className="block truncate font-medium text-fg hover:underline"
                      >
                        {scout.name}
                      </Link>
                      <div className="truncate font-mono text-xs text-fg-muted">
                        {scout.hostname}
                      </div>
                      <ScoutError scout={scout} />
                    </div>
                    <span className="sr-only">{statusLabel(status)}</span>
                  </div>
                </td>
                <td className="hidden px-3 py-3 xl:table-cell">
                  <Tags tags={scout.tags} />
                </td>
                <td className="px-3 py-3">
                  <UsageBar
                    value={offline ? null : m.cpu}
                    thresholds={THRESHOLDS.cpu}
                    label="CPU"
                  />
                </td>
                <td className="px-3 py-3">
                  <UsageBar
                    value={offline ? null : m.mem}
                    thresholds={THRESHOLDS.mem}
                    label="RAM"
                  />
                </td>
                <td className="px-3 py-3">
                  <UsageBar
                    value={m.disk}
                    thresholds={THRESHOLDS.disk}
                    label={`Disk ${m.diskMount ?? ""}`}
                  />
                </td>
                <td className="px-3 py-3">
                  <Version scout={scout} nowMs={nowMs} />
                </td>
                <td className="py-3 pr-5 pl-3 text-right text-[13px] whitespace-nowrap text-fg-secondary">
                  <LastSeen scout={scout} nowMs={nowMs} />
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

function ScoutCard({ scout, status, nowMs }: ScoutRow & RowContext) {
  const m = metrics(scout);
  const offline = status === "offline";
  return (
    <li>
      <Link
        to={paths.scout(scout.id)}
        back={BACK_TO_OVERVIEW}
        aria-label={`${scout.name}, ${statusLabel(status)}`}
        className="flex flex-col gap-3 rounded-tile bg-surface-raised p-4 transition-colors duration-150 active:bg-surface-hover"
      >
        <div className="flex items-start justify-between gap-3">
          <div className="min-w-0">
            <div className="truncate font-medium">{scout.name}</div>
            <div className="truncate font-mono text-xs text-fg-muted">{scout.hostname}</div>
            <ScoutError scout={scout} />
          </div>
          <StatusBadge status={status} />
        </div>
        <dl className="grid grid-cols-[3rem_1fr] items-center gap-x-3 gap-y-2 text-xs text-fg-secondary">
          <dt>CPU</dt>
          <dd>
            <UsageBar value={offline ? null : m.cpu} thresholds={THRESHOLDS.cpu} label="CPU" />
          </dd>
          <dt>RAM</dt>
          <dd>
            <UsageBar value={offline ? null : m.mem} thresholds={THRESHOLDS.mem} label="RAM" />
          </dd>
          <dt>Disk</dt>
          <dd>
            <UsageBar value={m.disk} thresholds={THRESHOLDS.disk} label="Disk" />
          </dd>
        </dl>
        <div className="flex items-center justify-between gap-3 text-xs text-fg-secondary">
          <Version scout={scout} nowMs={nowMs} />
          <LastSeen scout={scout} nowMs={nowMs} />
        </div>
      </Link>
    </li>
  );
}

export function Tags({ tags }: { tags: string[] }) {
  return (
    <div className="flex flex-wrap gap-1">
      {tags.map((t) => (
        <span
          key={t}
          className="rounded-full bg-surface-raised px-2 py-0.5 font-mono text-[11px] text-fg-secondary"
        >
          {t}
        </span>
      ))}
    </div>
  );
}

export function ScoutError({ scout }: { scout: Scout }) {
  if (!scout.error) return null;
  return (
    <div title={scout.error} className="mt-0.5 truncate text-xs text-danger-fg">
      {scout.error}
    </div>
  );
}

export function LastSeen({ scout, nowMs }: { scout: Scout; nowMs: number }) {
  if (scout.lastSeenMs == null) return <span>nie</span>;
  return <span>{formatRelative(scout.lastSeenMs, nowMs)}</span>;
}

export function Version({ scout, nowMs }: { scout: Scout; nowMs: number }) {
  if (scout.build == null) {
    return (
      <span className="inline-flex rounded-full bg-surface-raised px-2 py-0.5 font-mono text-xs text-fg-muted">
        –<span className="sr-only">Version unbekannt</span>
      </span>
    );
  }
  const available = scout.update.availableBuild;
  const running = updateInProgress(scout.update, nowMs);
  const readOnly = scout.scope === "read_only";
  const title = [
    running
      ? `Update auf b${scout.update.targetBuild} läuft`
      : available != null
        ? `Update auf b${available} verfügbar`
        : "Aktuell",
    readOnly ? "nur lesen, keine Remote-Updates" : null,
  ]
    .filter(Boolean)
    .join(" · ");

  return (
    <span title={title} className="inline-flex flex-wrap items-center gap-1">
      <span className="inline-flex items-center gap-1 rounded-full bg-surface-raised px-2 py-0.5 font-mono text-xs text-fg-secondary">
        b{scout.build}
        {readOnly && <Lock className="size-3" aria-hidden="true" />}
      </span>
      {running ? (
        <span className="inline-flex items-center gap-1 rounded-full bg-surface-raised px-2 py-0.5 text-xs font-medium whitespace-nowrap text-fg-secondary">
          <LoaderCircle className="size-3.5 animate-spin" aria-hidden="true" />
          Update läuft
        </span>
      ) : (
        available != null && (
          <span className="inline-flex items-center gap-1 rounded-full bg-warning/15 px-2 py-0.5 text-xs font-medium whitespace-nowrap text-warning-fg">
            <CircleArrowUp className="size-3.5" aria-hidden="true" />
            Update verfügbar
          </span>
        )
      )}
      <span className="sr-only">{title}</span>
    </span>
  );
}
