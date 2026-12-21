import { useMemo, type ReactNode } from "react";
import type uPlot from "uplot";

import { Card, CardHeader } from "./ui";
import {
  PERCENT,
  timeSeriesOptions,
  UPlotChart,
  type SeriesSpec,
  type ValueFormat,
} from "./UPlotChart";

interface Props {
  title: ReactNode;
  subtitle?: ReactNode;
  actions?: ReactNode;
  series: SeriesSpec[];
  /** uPlot-Daten: Zeitachse in Sekunden, danach eine Werteliste je Serie */
  data: uPlot.AlignedData;
  format?: ValueFormat;
  height?: number;
  className?: string;
}

/** Karte mit Zeitreihen-Chart; ohne einen einzigen Wert ein Hinweis statt leerer Achsen. */
export function TimeSeriesCard({
  title,
  subtitle,
  actions,
  series,
  data,
  format = PERCENT,
  height = 220,
  className = "",
}: Props) {
  // Neu aufbauen nur, wenn sich die Serien ändern, nicht bei jedem Nachladen.
  const seriesKey = JSON.stringify(series);
  const makeOptions = useMemo(
    () => timeSeriesOptions(JSON.parse(seriesKey) as SeriesSpec[], format),
    [seriesKey, format],
  );
  const hasData = data.slice(1).some((values) => values.some((v) => v != null));

  return (
    <Card className={`flex min-w-0 flex-col gap-4 ${className}`}>
      <CardHeader title={title} subtitle={subtitle} actions={actions} />
      {hasData ? (
        <UPlotChart makeOptions={makeOptions} data={data} height={height} />
      ) : (
        <p
          className="grid place-items-center text-center text-sm text-fg-secondary"
          style={{ minHeight: height }}
        >
          Keine Daten im gewählten Zeitraum.
        </p>
      )}
    </Card>
  );
}
