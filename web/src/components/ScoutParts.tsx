// Bausteine für Scouts in Seitenleiste und Tabelle.

import { CircleArrowUp, LoaderCircle, Lock, Search, X } from "lucide-react";

import { updateInProgress, type Scout, type ScoutStatus } from "../data/model";
import { formatRelative } from "../format";

export type StatusFilter = "all" | ScoutStatus;

export const STATUS_FILTERS: StatusFilter[] = ["all", "online", "warning", "critical", "offline"];

export function SearchField({
  value,
  onChange,
  placeholder = "Name, Host oder Tag",
  className = "",
}: {
  value: string;
  onChange: (v: string) => void;
  placeholder?: string;
  className?: string;
}) {
  return (
    <label className={`relative flex h-9 w-full min-w-0 items-center ${className}`}>
      <Search
        className="pointer-events-none absolute left-3 size-4 text-fg-muted"
        aria-hidden="true"
      />
      <input
        type="search"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        aria-label="Scouts durchsuchen (Name, Host oder Tag)"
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

/** `compact`: Update-Hinweis nur als Icon, für schmale Tabellenspalten */
export function Version({
  scout,
  nowMs,
  compact = false,
}: {
  scout: Scout;
  nowMs: number;
  compact?: boolean;
}) {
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
          {!compact && "Update läuft"}
        </span>
      ) : (
        available != null && (
          <span className="inline-flex items-center gap-1 rounded-full bg-warning/15 px-2 py-0.5 text-xs font-medium whitespace-nowrap text-warning-fg">
            <CircleArrowUp className="size-3.5" aria-hidden="true" />
            {!compact && "Update verfügbar"}
          </span>
        )
      )}
      <span className="sr-only">{title}</span>
    </span>
  );
}
