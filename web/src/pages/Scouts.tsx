import { Plus, X } from "lucide-react";
import { useMemo } from "react";

import { SearchField, STATUS_FILTERS, type StatusFilter } from "../components/ScoutParts";
import { ScoutCards, ScoutTable, SortControl } from "../components/ScoutTable";
import { Button, Card, Chip, statusLabel, UnreachableBanner } from "../components/ui";
import { useCurrentFleet } from "../data/fleetContext";
import {
  DEFAULT_FILTERS,
  filtersToParams,
  hasActiveFilter,
  hasAllTags,
  matchesSearch,
  parseFilters,
  sortRows,
  type ScoutFilters,
} from "../data/scoutFilters";
import { paths, setSearchParams, useSearchParams, type BackTarget } from "../router";
import { count } from "../format";
import { useShell } from "../shell";

/** Verwaltung aller Scouts: sortierbare Tabelle mit Filtern, Zustand in der URL. */
export function ScoutsPage() {
  const fleet = useCurrentFleet();
  const { rows: allRows, nowMs } = fleet;
  const { openAddScout } = useShell();
  const params = useSearchParams();
  const filters = useMemo(() => parseFilters(params), [params]);

  const update = (patch: Partial<ScoutFilters>) =>
    setSearchParams(filtersToParams({ ...filters, ...patch }));

  // Suche und Tags bestimmen die Zähler der Status-Chips, der Statusfilter nur die Liste.
  const searched = useMemo(
    () =>
      allRows.filter((r) => matchesSearch(r.scout, filters.q) && hasAllTags(r.scout, filters.tags)),
    [allRows, filters.q, filters.tags],
  );
  const counts = useMemo(() => {
    const c: Record<StatusFilter, number> = {
      all: 0,
      online: 0,
      warning: 0,
      critical: 0,
      offline: 0,
    };
    for (const r of searched) {
      c.all++;
      c[r.status]++;
    }
    return c;
  }, [searched]);
  const rows = useMemo(
    () =>
      sortRows(
        filters.status === "all" ? searched : searched.filter((r) => r.status === filters.status),
        filters.sort,
        filters.dir,
      ),
    [searched, filters.status, filters.sort, filters.dir],
  );

  // Alle vorhandenen Tags samt Anzahl; gewählte bleiben sichtbar, auch wenn kein Scout sie hat.
  // Zähler je Tag: so viele Scouts zeigt die Liste (ohne Statusfilter), wenn der Tag zusätzlich
  // gewählt wird – bei gewählten Tags also die aktuelle Trefferzahl.
  const tags = useMemo(() => {
    const all = new Set(allRows.flatMap((r) => r.scout.tags));
    for (const t of filters.tags) all.add(t);
    return [...all]
      .sort((a, b) => a.localeCompare(b, "de"))
      .map((tag) => {
        const selected = filters.tags.includes(tag) ? filters.tags : [...filters.tags, tag];
        const n = allRows.filter(
          (r) => matchesSearch(r.scout, filters.q) && hasAllTags(r.scout, selected),
        ).length;
        return [tag, n] as const;
      });
  }, [allRows, filters.tags, filters.q]);

  const toggleTag = (tag: string) =>
    update({
      tags: filters.tags.includes(tag)
        ? filters.tags.filter((t) => t !== tag)
        : [...filters.tags, tag],
    });

  const back: BackTarget = useMemo(
    () => ({ to: paths.scouts(filtersToParams(filters).toString()), label: "Scouts" }),
    [filters],
  );

  const online = allRows.filter((r) => r.status !== "offline").length;
  const filtered = hasActiveFilter(filters);
  const tableProps = {
    rows,
    nowMs,
    sort: filters.sort,
    dir: filters.dir,
    onSort: (sort: ScoutFilters["sort"], dir: ScoutFilters["dir"]) => update({ sort, dir }),
    back,
  };

  return (
    <>
      <div className="mb-1 flex flex-wrap items-end justify-between gap-4">
        <div>
          <p className="eyebrow">
            {fleet.source === "loading" ? (
              "Verbinde mit Basecamp …"
            ) : (
              <>
                {count(allRows.length, "Scout", "Scouts")} · {online} online
                {fleet.source === "demo" && " · Demo-Daten"}
              </>
            )}
          </p>
          <h1 className="mt-1.5 text-2xl leading-tight font-semibold tracking-[-0.02em]">Scouts</h1>
        </div>
        <Button variant="primary" onClick={openAddScout}>
          <Plus className="size-4" aria-hidden="true" />
          Scout hinzufügen
        </Button>
      </div>

      {fleet.error && <UnreachableBanner error={fleet.error} />}

      <Card className="flex min-w-0 flex-col gap-4 !p-0">
        <div className="flex flex-col gap-3 px-4 pt-4 sm:px-5 sm:pt-5">
          <div className="flex min-w-0 flex-col gap-3 @4xl:flex-row @4xl:items-center @4xl:justify-between">
            <div
              role="group"
              aria-label="Status"
              className="-mx-4 flex gap-2 overflow-x-auto px-4 sm:mx-0 sm:px-0"
            >
              {STATUS_FILTERS.map((f) => (
                <Chip
                  key={f}
                  active={filters.status === f}
                  onClick={() => update({ status: f })}
                  count={counts[f]}
                >
                  {f === "all" ? "Alle" : statusLabel(f)}
                </Chip>
              ))}
            </div>
            <SearchField value={filters.q} onChange={(q) => update({ q })} className="sm:w-64" />
          </div>
          {tags.length > 0 && (
            <div className="flex flex-wrap items-center gap-2" role="group" aria-label="Tags">
              <span className="eyebrow mr-1" title="Scouts mit allen gewählten Tags">
                Tags
              </span>
              {tags.map(([tag, n]) => (
                <Chip
                  key={tag}
                  active={filters.tags.includes(tag)}
                  onClick={() => toggleTag(tag)}
                  count={n}
                >
                  <span className="font-mono text-xs">{tag}</span>
                </Chip>
              ))}
            </div>
          )}
          <div className="flex min-h-9 flex-wrap items-center justify-between gap-3">
            <p className="text-[13px] text-fg-secondary" aria-live="polite">
              {filtered
                ? `${rows.length} von ${count(allRows.length, "Scout", "Scouts")}`
                : count(rows.length, "Scout", "Scouts")}
            </p>
            {filtered && (
              <Button
                compact
                variant="ghost"
                onClick={() => update({ status: "all", tags: [], q: DEFAULT_FILTERS.q })}
                className="-mr-2"
              >
                <X className="size-4" aria-hidden="true" />
                Filter zurücksetzen
              </Button>
            )}
          </div>
          {rows.length > 1 && (
            <div className="@2xl:hidden">
              <SortControl {...tableProps} />
            </div>
          )}
        </div>

        {fleet.source === "loading" ? (
          <p className="px-5 pt-6 pb-10 text-center text-sm text-fg-secondary">Lade Scouts …</p>
        ) : allRows.length === 0 ? (
          <div className="flex flex-col items-center gap-3 px-5 pt-6 pb-10 text-center">
            <p className="text-sm text-fg-secondary">
              Noch keine Scouts. Nach dem Eintragen erscheinen sie hier mit ihren Messwerten.
            </p>
            <Button compact onClick={openAddScout}>
              <Plus className="size-4" aria-hidden="true" />
              Scout hinzufügen
            </Button>
          </div>
        ) : rows.length === 0 ? (
          <p className="px-5 pt-6 pb-10 text-center text-sm text-fg-secondary">
            Keine Scouts für diesen Filter.
          </p>
        ) : (
          <>
            <ScoutTable {...tableProps} />
            <ScoutCards {...tableProps} />
          </>
        )}
      </Card>
    </>
  );
}
