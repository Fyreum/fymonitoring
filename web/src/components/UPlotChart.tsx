import { useEffect, useRef } from "react";
import uPlot from "uplot";

import { formatPct, formatTime } from "../format";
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

/** Sparkline ohne Achsen und Cursor für KPI-Kacheln. */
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
        y: yRange ? { range: yRange } : { auto: true },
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
}

/** Zeitreihen-Chart für Prozentwerte (0–100) mit Live-Legende. */
export function percentTimeSeriesOptions(series: SeriesSpec[]): MakeOptions {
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
      scales: { x: { time: true }, y: { range: [0, 100] } },
      axes: [
        {
          stroke: axisColor,
          font,
          size: 28,
          gap: 6,
          space: 72,
          grid: { show: false },
          ticks: { show: false },
          values: (_u, splits) => splits.map((s) => formatTime(s * 1000)),
        },
        {
          stroke: axisColor,
          font,
          size: 48,
          gap: 6,
          space: 36,
          grid: { stroke: gridColor, width: 1 },
          ticks: { show: false },
          values: (_u, splits) => splits.map((s) => `${s} %`),
        },
      ],
      series: [
        {
          label: "Zeit",
          value: (u, v, _s, idx) => {
            const t = idx == null ? latest(u, 0) : v;
            return t == null ? "–" : formatTime(t * 1000, true);
          },
        },
        ...series.map<uPlot.Series>((s) => {
          const color = cssVar(s.colorVar);
          return {
            label: s.label,
            stroke: color,
            width: 1.5,
            fill: single ? gradientFill(color) : undefined,
            points: { show: false },
            // Ohne Cursor zeigt die Legende den jeweils letzten Wert.
            value: (u, v, sidx, idx) => formatPct(idx == null ? latest(u, sidx) : v, true),
          };
        }),
      ],
    };
  };
}
