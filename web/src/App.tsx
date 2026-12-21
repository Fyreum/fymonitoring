import { CloudOff, Cpu, HardDrive, MemoryStick, Plus, RadioTower } from "lucide-react";
import { useMemo, useState } from "react";
import type uPlot from "uplot";

import { AddScoutDialog } from "./components/AddScoutDialog";
import { DiskCard } from "./components/DiskCard";
import { KpiTile } from "./components/KpiTile";
import { BottomNav, TopNav } from "./components/Navigation";
import { ResourceChartCard } from "./components/ResourceChartCard";
import { ScoutList, type ScoutRow, type StatusFilter } from "./components/ScoutList";
import { Button, Card, Segmented } from "./components/ui";
import { sparklineOptions } from "./components/UPlotChart";
import {
  diskPct,
  fleetAverage,
  fullestDisk,
  lastValue,
  rangeStart,
  scoutStatus,
  type Scout,
} from "./data/model";
import { useFleet, type Fleet } from "./data/useFleet";
import { formatPct } from "./format";

type Range = "15m" | "1h" | "6h";

const RANGES: Record<Range, { seconds: number; label: string; short: string }> = {
  "15m": { seconds: 15 * 60, label: "letzte 15 Minuten", short: "15 Min" },
  "1h": { seconds: 3600, label: "letzte Stunde", short: "1 Std" },
  "6h": { seconds: 6 * 3600, label: "letzte 6 Stunden", short: "6 Std" },
};

const cpuSpark = sparklineOptions("--chart-cpu", [0, 100]);
const memSpark = sparklineOptions("--chart-memory", [0, 100]);

function matchesQuery(scout: Scout, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return [scout.name, scout.hostname, ...scout.tags].some((v) => v.toLowerCase().includes(q));
}

export function App() {
  const [range, setRange] = useState<Range>("1h");
  const fleetData = useFleet(RANGES[range].seconds);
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
  const from = rangeStart(t, RANGES[range].seconds);

  const fleet = useMemo(() => {
    const cpu = fleetAverage(onlineScouts, "cpu");
    const mem = fleetAverage(onlineScouts, "mem");
    const tRange = t.slice(from);
    return {
      cpu: lastValue(cpu),
      mem: lastValue(mem),
      cpuData: [tRange, cpu.slice(from)] as uPlot.AlignedData,
      memData: [tRange, mem.slice(from)] as uPlot.AlignedData,
    };
  }, [onlineScouts, t, from]);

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
    <div className="min-h-dvh pb-28 md:pb-12">
      <TopNav />
      <main className="mx-auto flex max-w-[1440px] flex-col gap-3 px-4 pt-6 sm:gap-4 sm:px-6 sm:pt-8 lg:px-8">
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
            onChange={setRange}
            options={(Object.keys(RANGES) as Range[]).map((r) => ({
              value: r,
              label: RANGES[r].short,
            }))}
          />
        </div>

        {fleetData.error && (
          <p
            role="status"
            className="flex items-start gap-2 rounded-tile bg-danger/10 px-4 py-3 text-sm text-danger-fg"
          >
            <CloudOff className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            <span>
              Basecamp nicht erreichbar, angezeigt wird der letzte Stand.{" "}
              <span className="font-mono text-xs">{fleetData.error}</span>
            </span>
          </p>
        )}

        {fleetData.source === "live" && scouts.length === 0 && (
          <NoScouts onAdd={() => setAdding(true)} />
        )}

        <div className="grid grid-cols-2 gap-3 sm:gap-4 lg:grid-cols-4">
          <KpiTile
            label="Ø CPU"
            icon={Cpu}
            value={formatPct(fleet.cpu)}
            hint={`über ${onlineScouts.length} aktive Scouts`}
            spark={{ makeOptions: cpuSpark, data: fleet.cpuData }}
          />
          <KpiTile
            label="Ø RAM"
            icon={MemoryStick}
            value={formatPct(fleet.mem)}
            hint={`über ${onlineScouts.length} aktive Scouts`}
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
            <ResourceChartCard scouts={listedScouts} from={from} rangeLabel={RANGES[range].label} />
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
          latestBuild={fleetData.latestBuild}
          onAdd={() => setAdding(true)}
        />
      </main>
      <BottomNav />
      <AddScoutDialog
        open={adding}
        onClose={() => setAdding(false)}
        demo={fleetData.source === "demo"}
        onChanged={fleetData.refresh}
      />
    </div>
  );
}

function SourceLine({ fleet, total, online }: { fleet: Fleet; total: number; online: number }) {
  if (fleet.source === "loading") return <>Verbinde mit Basecamp …</>;
  return (
    <>
      {total} Scouts · {online} online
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
