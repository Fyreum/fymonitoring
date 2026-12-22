import { Cpu, HardDrive, MemoryStick, Plus, RadioTower } from "lucide-react";
import { useMemo, useState } from "react";
import type uPlot from "uplot";

import { AddScoutDialog } from "../components/AddScoutDialog";
import { ActiveAlertsBanner } from "../components/AlertParts";
import { DiskCard } from "../components/DiskCard";
import { KpiTile } from "../components/KpiTile";
import { ResourceChartCard } from "../components/ResourceChartCard";
import { ScoutList, type ScoutRow, type StatusFilter } from "../components/ScoutList";
import { Button, Card, Segmented, UnreachableBanner } from "../components/ui";
import { sparklineOptions } from "../components/UPlotChart";
import {
  diskPct,
  fleetAverage,
  fullestDisk,
  lastValue,
  scoutStatus,
  type Scout,
} from "../data/model";
import type { Mode } from "../data/basecamp";
import { RANGE_OPTIONS, RANGES, type Range } from "../data/ranges";
import { useFleet, type Fleet } from "../data/useFleet";
import { count, formatPct } from "../format";

const cpuSpark = sparklineOptions("--chart-cpu", [0, 100]);
const memSpark = sparklineOptions("--chart-memory", [0, 100]);

function matchesQuery(scout: Scout, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return [scout.name, scout.hostname, ...scout.tags].some((v) => v.toLowerCase().includes(q));
}

interface Props {
  mode: Mode;
  range: Range;
  onRangeChange: (range: Range) => void;
}

export function Overview({ mode, range, onRangeChange }: Props) {
  const fleetData = useFleet(mode, RANGES[range].seconds);
  const { scouts, nowMs } = fleetData;
  const [query, setQuery] = useState("");
  const [status, setStatus] = useState<StatusFilter>("all");
  const [adding, setAdding] = useState(false);

  const allRows = useMemo<ScoutRow[]>(
    () => scouts.map((scout) => ({ scout, status: scoutStatus(scout, nowMs) })),
    [scouts, nowMs],
  );

  // Suchtreffer bestimmen Zähler, KPIs und Charts; der Statusfilter nur die Liste.
  const searched = useMemo(
    () => allRows.filter((r) => matchesQuery(r.scout, query)),
    [allRows, query],
  );
  const listed = useMemo(
    () => (status === "all" ? searched : searched.filter((r) => r.status === status)),
    [searched, status],
  );
  const listedScouts = useMemo(() => listed.map((r) => r.scout), [listed]);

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

  const onlineScouts = useMemo(
    () => searched.filter((r) => r.status !== "offline").map((r) => r.scout),
    [searched],
  );

  const t = scouts[0]?.series.t ?? [];

  const fleet = useMemo(() => {
    const cpu = fleetAverage(onlineScouts, "cpu");
    const mem = fleetAverage(onlineScouts, "mem");

    return {
      cpu: lastValue(cpu),
      mem: lastValue(mem),
      cpuData: [t, cpu] as uPlot.AlignedData,
      memData: [t, mem] as uPlot.AlignedData,
    };
  }, [onlineScouts, t]);

  const fullest = useMemo(() => {
    let best: { scout: Scout; pct: number; mount: string } | null = null;
    for (const { scout } of searched) {
      const d = fullestDisk(scout);
      if (d && (!best || diskPct(d) > best.pct)) best = { scout, pct: diskPct(d), mount: d.mount };
    }
    return best;
  }, [searched]);

  const online = counts.all - counts.offline;

  return (
    <>
      <div className="mb-2 flex flex-wrap items-end justify-between gap-4">
        <div>
          <p className="eyebrow">
            <SourceLine fleet={fleetData} total={counts.all} online={online} />
          </p>
          <h1 className="mt-2 text-[26px] leading-tight font-semibold tracking-[-0.02em] sm:text-[28px]">
            Übersicht
          </h1>
        </div>
        <Segmented<Range>
          label="Zeitraum"
          value={range}
          onChange={onRangeChange}
          options={RANGE_OPTIONS}
        />
      </div>

      {fleetData.error && <UnreachableBanner error={fleetData.error} />}
      <ActiveAlertsBanner />

      {fleetData.source === "live" && scouts.length === 0 && (
        <NoScouts onAdd={() => setAdding(true)} />
      )}

      <div className="grid grid-cols-2 gap-3 sm:gap-4 lg:grid-cols-4">
        <KpiTile
          label="Ø CPU"
          icon={Cpu}
          value={formatPct(fleet.cpu)}
          hint={`über ${count(onlineScouts.length, "aktiven Scout", "aktive Scouts")}`}
          spark={{ makeOptions: cpuSpark, data: fleet.cpuData }}
        />
        <KpiTile
          label="Ø RAM"
          icon={MemoryStick}
          value={formatPct(fleet.mem)}
          hint={`über ${count(onlineScouts.length, "aktiven Scout", "aktive Scouts")}`}
          spark={{ makeOptions: memSpark, data: fleet.memData }}
        />
        <KpiTile
          label="Vollste Disk"
          icon={HardDrive}
          value={formatPct(fullest?.pct ?? null)}
          hint={
            fullest ? (
              <>
                {fullest.scout.name} <span className="font-mono text-xs">{fullest.mount}</span>
              </>
            ) : (
              "keine Daten"
            )
          }
        />
        <KpiTile
          label="Scouts online"
          icon={RadioTower}
          value={
            <>
              {online}
              <span className="text-fg-muted"> / {counts.all}</span>
            </>
          }
          hint={
            counts.warning + counts.critical > 0
              ? `${counts.critical} kritisch · ${counts.warning} Warnung`
              : "alle unauffällig"
          }
        />
      </div>

      <div className="grid grid-cols-1 gap-3 sm:gap-4 lg:grid-cols-3">
        <div className="min-w-0 lg:col-span-2">
          <ResourceChartCard scouts={listedScouts} rangeLabel={RANGES[range].label} />
        </div>
        <DiskCard scouts={listedScouts} />
      </div>

      <ScoutList
        rows={listed}
        counts={counts}
        query={query}
        onQueryChange={setQuery}
        status={status}
        onStatusChange={setStatus}
        nowMs={nowMs}
        onAdd={() => setAdding(true)}
      />
      <AddScoutDialog
        open={adding}
        onClose={() => setAdding(false)}
        demo={fleetData.source === "demo"}
        onChanged={fleetData.refresh}
      />
    </>
  );
}

function SourceLine({ fleet, total, online }: { fleet: Fleet; total: number; online: number }) {
  if (fleet.source === "loading") return <>Verbinde mit Basecamp …</>;
  return (
    <>
      {count(total, "Scout", "Scouts")} · {online} online
      {fleet.source === "demo" && " · Demo-Daten"}
    </>
  );
}

function NoScouts({ onAdd }: { onAdd: () => void }) {
  return (
    <Card className="flex flex-col items-start gap-4 sm:flex-row sm:items-center sm:justify-between">
      <div>
        <h2 className="text-[15px] font-semibold tracking-[-0.01em]">Noch keine Scouts</h2>
        <p className="mt-1 text-sm text-fg-secondary">
          Installiere einen Scout auf einem Server und trage ihn hier ein. Danach erscheinen seine
          Messwerte in der Übersicht.
        </p>
      </div>
      <Button variant="primary" onClick={onAdd}>
        <Plus className="size-4" aria-hidden="true" />
        Scout hinzufügen
      </Button>
    </Card>
  );
}
