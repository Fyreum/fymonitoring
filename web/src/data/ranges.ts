export type Range = "15m" | "1h" | "6h" | "24h" | "7d" | "30d" | "90d" | "1y";

interface RangeInfo {
  seconds: number;
  /** Untertitel der Charts, z. B. „letzte 7 Tage“ */
  label: string;
  /** Segment-Beschriftung ab Tablet-Breite */
  short: string;
  /** Segment-Beschriftung auf dem Handy, damit alle Zeiträume in eine Zeile passen */
  compact: string;
}

export const RANGES: Record<Range, RangeInfo> = {
  "15m": { seconds: 15 * 60, label: "letzte 15 Minuten", short: "15 Min", compact: "15m" },
  "1h": { seconds: 3600, label: "letzte Stunde", short: "1 Std", compact: "1h" },
  "6h": { seconds: 6 * 3600, label: "letzte 6 Stunden", short: "6 Std", compact: "6h" },
  "24h": { seconds: 24 * 3600, label: "letzte 24 Stunden", short: "24 Std", compact: "24h" },
  "7d": { seconds: 7 * 86400, label: "letzte 7 Tage", short: "7 Tage", compact: "7T" },
  "30d": { seconds: 30 * 86400, label: "letzte 30 Tage", short: "30 Tage", compact: "30T" },
  "90d": { seconds: 90 * 86400, label: "letzte 90 Tage", short: "90 Tage", compact: "90T" },
  "1y": { seconds: 365 * 86400, label: "letzte 12 Monate", short: "1 Jahr", compact: "1J" },
};

export const RANGE_OPTIONS = (Object.keys(RANGES) as Range[]).map((r) => ({
  value: r,
  label: RANGES[r].short,
  compactLabel: RANGES[r].compact,
  ariaLabel: RANGES[r].label,
}));
