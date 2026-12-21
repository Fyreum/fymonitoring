import { useEffect, useRef } from "react";
import uPlot from "uplot";

import {
  formatDate,
  formatDateTime,
  formatDay,
  formatMonth,
  formatNumber,
  formatPct,
  formatRate,
  formatTime,
} from "../format";
import { cssVar, useTheme } from "../theme";

export type CssVar = `--${string}`;
export type MakeOptions = (size: { width: number; height: number }) => uPlot.Options;

interface Props {
  /** Muss referenzstabil sein (useMemo/Modul-Konstante), sonst wird der Chart neu aufgebaut. */
  makeOptions: MakeOptions;
  data: uPlot.AlignedData;
  height: number;
  className?: string;
}

/**
 * Dünne React-Hülle um uPlot. Der Chart wird bei Theme-Wechsel neu aufgebaut,
 * weil uPlot Farben beim Erzeugen übernimmt; Daten werden ohne Neuaufbau aktualisiert.
 */
export function UPlotChart({ makeOptions, data, height, className }: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const plotRef = useRef<uPlot | null>(null);
  const dataRef = useRef(data);
  const { resolved } = useTheme();

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const plot = new uPlot(makeOptions({ width: el.clientWidth, height }), dataRef.current, el);
    plotRef.current = plot;

    const observer = new ResizeObserver((entries) => {
      const width = Math.floor(entries[0].contentRect.width);
      if (width > 0 && width !== plot.width) plot.setSize({ width, height });
    });
    observer.observe(el);

    return () => {
      observer.disconnect();
      plot.destroy();
      plotRef.current = null;
    };
    // `resolved` löst bewusst einen Neuaufbau mit den Farben des neuen Themes aus.
  }, [makeOptions, height, resolved]);

  useEffect(() => {
    if (dataRef.current === data) return;
    dataRef.current = data;
    plotRef.current?.setData(data);
  }, [data]);

  return <div ref={containerRef} className={`min-w-0 overflow-hidden ${className ?? ""}`} />;
}

const MONO_FONT = `"JetBrains Mono Variable", ui-monospace, monospace`;

function withAlpha(hex: string, alpha: number): string {
  const a = Math.round(alpha * 255)
    .toString(16)
    .padStart(2, "0");
  return /^#[0-9a-f]{6}$/i.test(hex) ? `${hex}${a}` : hex;
}

/** Letzter vorhandener Wert einer Serie (Legende ohne Cursor); das laufende Fenster ist oft leer. */
function latest(u: uPlot, sidx: number): number | null {
  const values = u.data[sidx];
  for (let i = values.length - 1; i >= 0; i--) {
    const v = values[i];
    if (v != null) return v;
  }
  return null;
}

/** Flächenfüllung als Verlauf von 28 % → 0 % der Serienfarbe (DESIGN.md 2.3). */
function gradientFill(color: string): uPlot.Series.Fill {
  return (u) => {
    const { top, height } = u.bbox;
    // Ohne einen einzigen Messwert (z. B. frisch eingetragener Scout) ist die Fläche noch
    // nicht vermessen; createLinearGradient würde mit NaN werfen und die ganze Seite abreißen.
    if (!Number.isFinite(top) || !Number.isFinite(height)) return "transparent";
    const gradient = u.ctx.createLinearGradient(0, top, 0, top + height);
    gradient.addColorStop(0, withAlpha(color, 0.28));
    gradient.addColorStop(1, withAlpha(color, 0));
    return gradient;
  };
}

/** Sparkline ohne Achsen und Cursor für KPI-Kacheln; ohne `yRange` ab 0 automatisch skaliert. */
export function sparklineOptions(colorVar: CssVar, yRange?: [number, number]): MakeOptions {
  return ({ width, height }) => {
    const color = cssVar(colorVar);
    return {
      width,
      height,
      padding: [4, 0, 2, 0],
      legend: { show: false },
      cursor: { show: false },
      scales: {
        x: { time: false },
        y: { range: yRange ?? fromZero },
      },
      axes: [{ show: false }, { show: false }],
      series: [
        {},
        { stroke: color, width: 1.5, fill: gradientFill(color), points: { show: false } },
      ],
    };
  };
}

export interface SeriesSpec {
  label: string;
  colorVar: CssVar;
  /** Gestrichelte Linie, z. B. für Referenzwerte */
  dash?: number[];
  /** Verlaufsfläche unter der Linie; Default: nur bei genau einer Serie */
  fill?: boolean;
  /** Blasse, dünne Linie, z. B. Höchstwerte hinter dem Mittelwert */
  faint?: boolean;
}

/** Wertebereich und Beschriftung der y-Achse */
export interface ValueFormat {
  axis: (value: number) => string;
  legend: (value: number | null) => string;
  range: uPlot.Scale.Range;
  /** Breite der y-Achse in px */
  axisSize: number;
}

/** Ab 0, oben 10 % Luft; ohne Daten 0–1, damit uPlot nicht mit NaN rechnet. */
const fromZero: uPlot.Scale.Range = (_u, _min, max) => [0, max != null && max > 0 ? max * 1.1 : 1];

export const PERCENT: ValueFormat = {
  axis: (v) => `${v} %`,
  legend: (v) => formatPct(v, true),
  range: [0, 100],
  axisSize: 48,
};

export const RATE: ValueFormat = {
  axis: (v) => formatRate(v),
  legend: formatRate,
  range: fromZero,
  axisSize: 72,
};

export const NUMBER: ValueFormat = {
  axis: (v) => formatNumber(v, 2),
  legend: (v) => formatNumber(v, 2),
  range: fromZero,
  axisSize: 40,
};

const DAY_S = 86_400;

/** Zeitachse: bis anderthalb Tage Uhrzeiten, bis gut ein halbes Jahr Kalendertage, darüber Monate. */
function timeAxisValues(u: uPlot, splits: number[]): string[] {
  const { min, max } = u.scales.x;
  const span = min != null && max != null ? max - min : 0;
  const format = span > 200 * DAY_S ? formatMonth : span > 1.5 * DAY_S ? formatDay : formatTime;
  return splits.map((s) => format(s * 1000));
}

/**
 * Zeitpunkt in der Legende: bei Tagesfenstern (z. B. Jahresansicht) nur das Datum, über
 * anderthalb Tage Datum und Uhrzeit, sonst Uhrzeit mit Sekunden.
 */
function legendTime(u: uPlot, t: number): string {
  const ts = u.data[0];
  const step = ts.length > 1 ? ts[1] - ts[0] : 0;
  if (step >= DAY_S) return formatDate(t * 1000);
  const { min, max } = u.scales.x;
  const long = min != null && max != null && max - min > 1.5 * DAY_S;
  return long ? formatDateTime(t * 1000) : formatTime(t * 1000, true);
}

/** Zeitreihen-Chart mit Live-Legende; ohne Cursor zeigt die Legende die letzten Werte. */
export function timeSeriesOptions(
  series: SeriesSpec[],
  format: ValueFormat = PERCENT,
): MakeOptions {
  return ({ width, height }) => {
    const axisColor = cssVar("--fg-muted");
    const gridColor = cssVar("--border");
    const font = `11px ${MONO_FONT}`;
    const single = series.length === 1;

    return {
      width,
      height,
      padding: [12, 8, 0, 0],
      cursor: { drag: { x: true, y: false }, points: { size: 7, width: 2 } },
      legend: { show: true, live: true },
      scales: { x: { time: true }, y: { range: format.range } },
      axes: [
        {
          stroke: axisColor,
          font,
          size: 28,
          gap: 6,
          space: 72,
          grid: { show: false },
          ticks: { show: false },
          values: timeAxisValues,
        },
        {
          stroke: axisColor,
          font,
          size: format.axisSize,
          gap: 6,
          space: 36,
          grid: { stroke: gridColor, width: 1 },
          ticks: { show: false },
          values: (_u, splits) => splits.map(format.axis),
        },
      ],
      series: [
        {
          label: "Zeit",
          value: (u, v, _s, idx) => {
            const t = idx == null ? latest(u, 0) : v;
            return t == null ? "–" : legendTime(u, t);
          },
        },
        ...series.map<uPlot.Series>((s) => {
          const color = cssVar(s.colorVar);
          return {
            label: s.label,
            stroke: s.faint ? withAlpha(color, 0.4) : color,
            width: s.faint ? 1 : 1.5,
            dash: s.dash,
            fill: (s.fill ?? single) ? gradientFill(color) : undefined,
            points: { show: false },
            value: (u, v, sidx, idx) => format.legend(idx == null ? latest(u, sidx) : v),
          };
        }),
      ],
    };
  };
}

/** Prozentwerte (0–100), z. B. CPU und RAM je Scout in der Übersicht. */
export function percentTimeSeriesOptions(series: SeriesSpec[]): MakeOptions {
  return timeSeriesOptions(series, PERCENT);
}
