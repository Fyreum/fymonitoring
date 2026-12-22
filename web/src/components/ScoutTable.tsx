// Sortierbare Scout-Tabelle der Seite „Scouts“ (Desktop) und Karten mit Sortierauswahl (mobil).
// Umbrüche richten sich nach der Breite des Inhalts neben der Seitenleiste.

import { ArrowDown, ArrowDownWideNarrow, ArrowUp, ArrowUpNarrowWide } from "lucide-react";
import type { ReactNode } from "react";

import type { ScoutRow } from "../data/fleetContext";
import {
  DEFAULT_DIR,
  rowMetrics,
  SORT_LABELS,
  type SortDir,
  type SortKey,
} from "../data/scoutFilters";
import { THRESHOLDS, type Scout } from "../data/model";
import { formatNumber } from "../format";
import { Link, navigate, paths, type BackTarget } from "../router";
import { LastSeen, ScoutError, Tags, Version } from "./ScoutParts";
import { StatusBadge, StatusDot, statusLabel, UsageBar } from "./ui";

interface Props {
  rows: ScoutRow[];
  nowMs: number;
  sort: SortKey;
  dir: SortDir;
  onSort: (sort: SortKey, dir: SortDir) => void;
  /** Zurück-Link der Detailseite: diese Ansicht samt Filter */
  back: BackTarget;
}

/** Klick auf die aktive Spalte dreht die Richtung, sonst gilt deren Standardrichtung. */
function nextSort(current: SortKey, dir: SortDir, key: SortKey): [SortKey, SortDir] {
  if (key !== current) return [key, DEFAULT_DIR[key]];
  return [key, dir === "asc" ? "desc" : "asc"];
}

function SortHeader({
  label,
  sortKey,
  props,
  className = "",
  align = "left",
}: {
  label: string;
  sortKey: SortKey;
  props: Props;
  className?: string;
  align?: "left" | "right";
}) {
  const active = props.sort === sortKey;
  const Icon = props.dir === "asc" ? ArrowUp : ArrowDown;
  return (
    <th
      aria-sort={active ? (props.dir === "asc" ? "ascending" : "descending") : "none"}
      className={`py-2 font-medium ${className}`}
    >
      <button
        type="button"
        onClick={() => props.onSort(...nextSort(props.sort, props.dir, sortKey))}
        className={`eyebrow -mx-1.5 inline-flex items-center gap-1 rounded-md px-1.5 py-1 transition-colors duration-150 hover:!text-fg ${
          align === "right" ? "flex-row-reverse" : ""
        } ${active ? "!text-fg" : ""}`}
      >
        {label}
        <Icon
          className={`size-3 ${active ? "" : "invisible"}`}
          strokeWidth={2}
          aria-hidden="true"
        />
      </button>
    </th>
  );
}

function Load({ scout, value }: { scout: Scout; value: number | null }) {
  if (value == null) return <span className="font-mono text-xs text-fg-muted">–</span>;
  return (
    <span
      className="font-mono text-xs whitespace-nowrap text-fg-secondary tabular-nums"
      title={scout.cores ? `Load (1 Min.) bei ${scout.cores} Kernen` : "Load (1 Min.)"}
    >
      {formatNumber(value, 2)}
      {scout.cores > 0 && <span className="text-fg-muted"> / {scout.cores}</span>}
    </span>
  );
}

export function ScoutTable(props: Props) {
  const { rows, nowMs, back } = props;
  return (
    <div className="hidden pb-2 @2xl:block">
      <table className="w-full table-fixed border-collapse text-left text-sm">
        <thead>
          <tr>
            <SortHeader label="Scout" sortKey="name" props={props} className="pr-3 pl-5" />
            <SortHeader
              label="Status"
              sortKey="status"
              props={props}
              className="hidden w-[11%] px-3 @4xl:table-cell @6xl:w-[9%]"
            />
            <SortHeader
              label="CPU"
              sortKey="cpu"
              props={props}
              className="w-[16%] px-3 @4xl:w-[11%]"
            />
            <SortHeader
              label="RAM"
              sortKey="mem"
              props={props}
              className="w-[16%] px-3 @4xl:w-[11%]"
            />
            <SortHeader
              label="Disk"
              sortKey="disk"
              props={props}
              className="w-[16%] px-3 @4xl:w-[12%]"
            />
            <SortHeader
              label="Load"
              sortKey="load"
              props={props}
              className="hidden w-[10%] px-3 @4xl:table-cell @6xl:w-[8%]"
            />
            <SortHeader
              label="Version"
              sortKey="version"
              props={props}
              className="w-[12%] px-3 @4xl:w-[8%]"
            />
            <SortHeader
              label="Zuletzt"
              sortKey="seen"
              props={props}
              align="right"
              className="w-[16%] px-3 text-right @4xl:w-[12%] @6xl:w-[10%]"
            />
            <th className="eyebrow hidden w-[12%] py-2 pr-5 pl-3 font-medium @6xl:table-cell">
              Tags
            </th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => {
            const { scout, status } = row;
            const m = rowMetrics(row);
            return (
              <tr
                key={scout.id}
                // Ganze Zeile klickbar; Tastatur und Screenreader nutzen den Link im Namen.
                onClick={(e) => {
                  if ((e.target as Element).closest("a, button")) return;
                  navigate(paths.scout(scout.id), { back });
                }}
                className="cursor-pointer border-t border-border transition-colors duration-150 hover:bg-surface-hover"
              >
                <td className="py-3 pr-3 pl-5">
                  <div className="flex min-w-0 items-center gap-3">
                    <StatusDot status={status} />
                    <div className="min-w-0">
                      <Link
                        to={paths.scout(scout.id)}
                        back={back}
                        className="block truncate font-medium text-fg hover:underline"
                      >
                        {scout.name}
                      </Link>
                      <div className="truncate font-mono text-xs text-fg-muted">
                        {scout.hostname}
                      </div>
                      <ScoutError scout={scout} />
                    </div>
                    <span className="sr-only @4xl:hidden">{statusLabel(status)}</span>
                  </div>
                </td>
                <td className="hidden px-3 py-3 @4xl:table-cell">
                  <StatusBadge status={status} />
                </td>
                <td className="px-3 py-3">
                  <UsageBar value={m.cpu} thresholds={THRESHOLDS.cpu} label="CPU" />
                </td>
                <td className="px-3 py-3">
                  <UsageBar value={m.mem} thresholds={THRESHOLDS.mem} label="RAM" />
                </td>
                <td className="px-3 py-3">
                  <UsageBar
                    value={m.disk}
                    thresholds={THRESHOLDS.disk}
                    label={`Disk ${m.diskMount ?? ""}`}
                  />
                  {m.diskMount && (
                    <div className="mt-1 truncate font-mono text-[11px] text-fg-muted">
                      {m.diskMount}
                    </div>
                  )}
                </td>
                <td className="hidden px-3 py-3 @4xl:table-cell">
                  <Load scout={scout} value={m.load} />
                </td>
                <td className="px-3 py-3">
                  <Version scout={scout} nowMs={nowMs} compact />
                </td>
                <td className="px-3 py-3 text-right text-[13px] whitespace-nowrap text-fg-secondary">
                  <LastSeen scout={scout} nowMs={nowMs} />
                </td>
                <td className="hidden py-3 pr-5 pl-3 @6xl:table-cell">
                  <Tags tags={scout.tags} />
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

const SORT_KEYS = Object.keys(SORT_LABELS) as SortKey[];

/** Sortierung für die Kartenansicht: Auswahl + Richtung. */
export function SortControl({ sort, dir, onSort }: Pick<Props, "sort" | "dir" | "onSort">) {
  const DirIcon = dir === "asc" ? ArrowUpNarrowWide : ArrowDownWideNarrow;
  return (
    <div className="flex items-center gap-2">
      <label className="flex items-center gap-2 text-[13px] text-fg-secondary">
        Sortieren
        <select
          value={sort}
          onChange={(e) => {
            const key = e.target.value as SortKey;
            onSort(key, DEFAULT_DIR[key]);
          }}
          className="h-9 rounded-full border border-border bg-surface-sunken pr-8 pl-3 text-sm text-fg focus:border-border-strong focus:outline-none"
        >
          {SORT_KEYS.map((key) => (
            <option key={key} value={key}>
              {SORT_LABELS[key]}
            </option>
          ))}
        </select>
      </label>
      <button
        type="button"
        onClick={() => onSort(sort, dir === "asc" ? "desc" : "asc")}
        aria-label={dir === "asc" ? "Aufsteigend, umkehren" : "Absteigend, umkehren"}
        title={dir === "asc" ? "Aufsteigend" : "Absteigend"}
        className="grid size-9 place-items-center rounded-full bg-surface-raised text-fg-secondary transition-colors duration-150 hover:bg-surface-hover hover:text-fg"
      >
        <DirIcon className="size-4" aria-hidden="true" />
      </button>
    </div>
  );
}

function CardMetric({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt>{label}</dt>
      <dd className="min-w-0">{children}</dd>
    </>
  );
}

/** Karten für kleine Bildschirme */
export function ScoutCards({ rows, nowMs, back }: Props) {
  return (
    <ul className="flex flex-col gap-2 px-3 pb-3 @2xl:hidden">
      {rows.map((row) => {
        const { scout, status } = row;
        const m = rowMetrics(row);
        return (
          <li key={scout.id}>
            <Link
              to={paths.scout(scout.id)}
              back={back}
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
                <CardMetric label="CPU">
                  <UsageBar value={m.cpu} thresholds={THRESHOLDS.cpu} label="CPU" />
                </CardMetric>
                <CardMetric label="RAM">
                  <UsageBar value={m.mem} thresholds={THRESHOLDS.mem} label="RAM" />
                </CardMetric>
                <CardMetric label="Disk">
                  <UsageBar
                    value={m.disk}
                    thresholds={THRESHOLDS.disk}
                    label={`Disk ${m.diskMount ?? ""}`}
                  />
                </CardMetric>
                <CardMetric label="Load">
                  <Load scout={scout} value={m.load} />
                </CardMetric>
              </dl>
              {scout.tags.length > 0 && (
                // Eigene Pills: Tags aus der Tabelle wären auf der Karte (surface-raised) unsichtbar.
                <div className="flex flex-wrap gap-1">
                  {scout.tags.map((t) => (
                    <span
                      key={t}
                      className="rounded-full bg-surface px-2 py-0.5 font-mono text-[11px] text-fg-secondary"
                    >
                      {t}
                    </span>
                  ))}
                </div>
              )}
              <div className="flex items-center justify-between gap-3 text-xs text-fg-secondary">
                <Version scout={scout} nowMs={nowMs} />
                <LastSeen scout={scout} nowMs={nowMs} />
              </div>
            </Link>
          </li>
        );
      })}
    </ul>
  );
}
