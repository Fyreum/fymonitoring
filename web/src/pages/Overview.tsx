import { Cpu, HardDrive, MemoryStick, Plus, RadioTower } from "lucide-react";
import { useMemo } from "react";
import type uPlot from "uplot";

import { ActiveAlertsCard } from "../components/AlertParts";
import { DiskCard } from "../components/DiskCard";
import { KpiTile } from "../components/KpiTile";
import { LoadCard } from "../components/LoadCard";
import { ResourceChartCard } from "../components/ResourceChartCard";
import { Button, Card, Segmented, UnreachableBanner } from "../components/ui";
import { sparklineOptions } from "../components/UPlotChart";
import type { Mode } from "../data/basecamp";
import { useCurrentFleet } from "../data/fleetContext";
import {
  diskPct,
  fleetAverage,
  fullestDisk,
  lastValue,
  type Scout,
  type ScoutStatus,
} from "../data/model";
import { RANGE_OPTIONS, RANGES, type Range } from "../data/ranges";
import { useFleet } from "../data/useFleet";
import { count, formatPct } from "../format";
import { useShell } from "../shell";

const cpuSpark = sparklineOptions("--chart-cpu", [0, 100]);
const memSpark = sparklineOptions("--chart-memory", [0, 100]);

/** Mittel der aktuellen Werte; null ohne einen einzigen Messwert */
function averageNow(scouts: Scout[], key: "cpu" | "mem"): number | null {
  const values = scouts.map((s) => lastValue(s.series[key])).filter((v) => v != null);
  return values.length > 0 ? values.reduce((a, b) => a + b, 0) / values.length : null;
}

interface Props {
  mode: Mode;
  range: Range;
  onRangeChange: (range: Range) => void;
}

/** Dashboard: Kennzahlen, Verlauf, Alarme und Engpässe. Die Scouts selbst stehen in der Seitenleiste. */
export function Overview({ mode, range, onRangeChange }: Props) {
  // Kennzahlen aus dem aktuellen Stand (wie die Seitenleiste), nur Kurven aus dem Zeitraum.
  const current = useCurrentFleet();
  const { rows, scouts } = current;
  const history = useFleet(mode, RANGES[range].seconds);
  const { openAddScout } = useShell();

  const onlineScouts = useMemo(
    () => rows.filter((r) => r.status !== "offline").map((r) => r.scout),
    [rows],
  );

  const sparks = useMemo(() => {
    const ids = new Set(onlineScouts.map((s) => s.id));
    const online = history.scouts.filter((s) => ids.has(s.id));
    const t = online[0]?.series.t ?? [];
    return {
      cpu: [t, fleetAverage(online, "cpu")] as uPlot.AlignedData,
      mem: [t, fleetAverage(online, "mem")] as uPlot.AlignedData,
    };
  }, [history.scouts, onlineScouts]);

  const fullest = useMemo(() => {
    let best: { scout: Scout; pct: number; mount: string } | null = null;
    for (const scout of scouts) {
      const d = fullestDisk(scout);
      if (d && (!best || diskPct(d) > best.pct)) best = { scout, pct: diskPct(d), mount: d.mount };
    }
    return best;
  }, [scouts]);

  const stateHint = useMemo(() => {
    const n = (status: ScoutStatus) => rows.filter((r) => r.status === status).length;
    const updates = scouts.filter((s) => s.update.availableBuild != null).length;
    const parts = [
      n("critical") > 0 && `${n("critical")} kritisch`,
      n("warning") > 0 && count(n("warning"), "Warnung", "Warnungen"),
      updates > 0 && count(updates, "Update", "Updates"),
    ].filter(Boolean);
    return parts.length > 0 ? parts.join(" · ") : "alle unauffällig";
  }, [rows, scouts]);

  const empty = current.source === "live" && scouts.length === 0;
  const activeHint = `über ${count(onlineScouts.length, "aktiven Scout", "aktive Scouts")}`;
  const error = current.error ?? history.error;

  return (
    <>
      <div className="mb-1 flex flex-wrap items-end justify-between gap-x-4 gap-y-3">
        <div>
          <p className="eyebrow">
            {current.source === "loading" ? (
              "Verbinde mit Basecamp …"
            ) : (
              <>
                {count(scouts.length, "Scout", "Scouts")} · {onlineScouts.length} online
                {current.source === "demo" && " · Demo-Daten"}
              </>
            )}
          </p>
          <h1 className="mt-1.5 text-2xl leading-tight font-semibold tracking-[-0.02em]">
            Übersicht
          </h1>
        </div>
        {!empty && (
          <Segmented<Range>
            label="Zeitraum"
            value={range}
            onChange={onRangeChange}
            options={RANGE_OPTIONS}
          />
        )}
      </div>

      {error && <UnreachableBanner error={error} />}

      {empty ? (
        <NoScouts onAdd={openAddScout} />
      ) : (
        <>
          <div className="grid grid-cols-2 gap-3 sm:gap-4 @4xl:grid-cols-4">
            <KpiTile
              label="Ø CPU"
              icon={Cpu}
              value={formatPct(averageNow(onlineScouts, "cpu"))}
              hint={activeHint}
              spark={{ makeOptions: cpuSpark, data: sparks.cpu }}
            />
            <KpiTile
              label="Ø RAM"
              icon={MemoryStick}
              value={formatPct(averageNow(onlineScouts, "mem"))}
              hint={activeHint}
              spark={{ makeOptions: memSpark, data: sparks.mem }}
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
                  {onlineScouts.length}
                  <span className="text-fg-muted"> / {scouts.length}</span>
                </>
              }
              hint={stateHint}
            />
          </div>

          {/* Schmal stehen die Alarme vor dem Chart, breit rechts daneben. */}
          <div className="grid grid-cols-1 gap-3 sm:gap-4 @4xl:grid-cols-3">
            <div className="min-w-0 @4xl:order-last">
              <ActiveAlertsCard demo={mode.kind === "demo"} />
            </div>
            <div className="min-w-0 @4xl:col-span-2">
              <ResourceChartCard scouts={history.scouts} rangeLabel={RANGES[range].label} />
            </div>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:gap-4 @3xl:grid-cols-2">
            <LoadCard rows={rows} />
            <DiskCard scouts={scouts} />
          </div>
        </>
      )}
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
