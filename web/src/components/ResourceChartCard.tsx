import { useMemo, useState } from "react";
import type uPlot from "uplot";

import type { Scout } from "../data/model";
import { Card, CardHeader, Segmented } from "./ui";
import { percentTimeSeriesOptions, UPlotChart, type CssVar } from "./UPlotChart";

type Metric = "cpu" | "mem";

const METRIC_LABEL: Record<Metric, string> = { cpu: "CPU-Auslastung", mem: "RAM-Belegung" };
const SERIES_COLORS: CssVar[] = [
  "--chart-1",
  "--chart-2",
  "--chart-3",
  "--chart-4",
  "--chart-5",
  "--chart-6",
];
const MAX_SERIES = SERIES_COLORS.length;

interface Props {
  scouts: Scout[];
  /** Index, ab dem die Zeitachse angezeigt wird (gewählter Zeitraum) */
  from: number;
  rangeLabel: string;
}

export function ResourceChartCard({ scouts, from, rangeLabel }: Props) {
  const [metric, setMetric] = useState<Metric>("cpu");
  const shown = useMemo(() => scouts.slice(0, MAX_SERIES), [scouts]);

  // Neu aufbauen nur, wenn sich die Serien ändern, nicht bei jedem Nachladen der Live-Daten.
  const labelsKey = JSON.stringify(shown.map((s) => s.name));
  const makeOptions = useMemo(
    () =>
      percentTimeSeriesOptions(
        (JSON.parse(labelsKey) as string[]).map((label, i) => ({
          label,
          colorVar: SERIES_COLORS[i],
        })),
      ),
    [labelsKey],
  );

  const data = useMemo<uPlot.AlignedData>(() => {
    const t = shown[0]?.series.t.slice(from) ?? [];
    return [t, ...shown.map((s) => s.series[metric].slice(from))];
  }, [shown, from, metric]);

  return (
    <Card className="flex min-w-0 flex-col gap-4">
      <CardHeader
        title={METRIC_LABEL[metric]}
        subtitle={
          <>
            Je Scout, {rangeLabel}
            {scouts.length > MAX_SERIES && ` · erste ${MAX_SERIES} von ${scouts.length}`}
          </>
        }
        actions={
          <Segmented<Metric>
            label="Metrik"
            value={metric}
            onChange={setMetric}
            options={[
              { value: "cpu", label: "CPU" },
              { value: "mem", label: "RAM" },
            ]}
          />
        }
      />
      {shown.length > 0 ? (
        <UPlotChart makeOptions={makeOptions} data={data} height={240} />
      ) : (
        <p className="py-16 text-center text-sm text-fg-secondary">
          Keine Scouts für diesen Filter.
        </p>
      )}
    </Card>
  );
}
