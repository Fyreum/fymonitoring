export type Range = "15m" | "1h" | "6h" | "24h" | "7d";

export const RANGES: Record<Range, { seconds: number; label: string; short: string }> = {
  "15m": { seconds: 15 * 60, label: "letzte 15 Minuten", short: "15 Min" },
  "1h": { seconds: 3600, label: "letzte Stunde", short: "1 Std" },
  "6h": { seconds: 6 * 3600, label: "letzte 6 Stunden", short: "6 Std" },
  "24h": { seconds: 24 * 3600, label: "letzte 24 Stunden", short: "24 Std" },
  "7d": { seconds: 7 * 86400, label: "letzte 7 Tage", short: "7 Tage" },
};

export const RANGE_OPTIONS = (Object.keys(RANGES) as Range[]).map((r) => ({
  value: r,
  label: RANGES[r].short,
}));
