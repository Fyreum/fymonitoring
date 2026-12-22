const LOCALE = "de-DE";

const pctFormat = new Intl.NumberFormat(LOCALE, { maximumFractionDigits: 0 });
const pctFormatPrecise = new Intl.NumberFormat(LOCALE, { maximumFractionDigits: 1 });
const numberFormat = new Intl.NumberFormat(LOCALE, { maximumFractionDigits: 1 });
const timeFormat = new Intl.DateTimeFormat(LOCALE, { hour: "2-digit", minute: "2-digit" });
const timeFormatSeconds = new Intl.DateTimeFormat(LOCALE, {
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
});

export function formatPct(value: number | null, precise = false): string {
  if (value == null) return "–";
  return `${(precise ? pctFormatPrecise : pctFormat).format(value)} %`;
}

/** Dezimale Einheiten wie `df -H`: 1 GB = 1000³ Byte. */
export function formatBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB", "PB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit++;
  }
  return `${numberFormat.format(value)} ${units[unit]}`;
}

export function formatTime(ms: number, seconds = false): string {
  return (seconds ? timeFormatSeconds : timeFormat).format(ms);
}

export function formatRelative(ms: number, nowMs: number): string {
  const diffS = Math.max(0, Math.round((nowMs - ms) / 1000));
  if (diffS < 60) return "gerade eben";
  const min = Math.round(diffS / 60);
  if (min < 60) return `vor ${min} Min.`;
  const h = Math.round(min / 60);
  if (h < 48) return `vor ${h} Std.`;
  return `vor ${Math.round(h / 24)} Tagen`;
}

const dateTimeFormat = new Intl.DateTimeFormat(LOCALE, {
  day: "2-digit",
  month: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
});
const dayFormat = new Intl.DateTimeFormat(LOCALE, { day: "2-digit", month: "2-digit" });
const fullDateFormat = new Intl.DateTimeFormat(LOCALE, { dateStyle: "medium" });
const monthFormat = new Intl.DateTimeFormat(LOCALE, { month: "short", year: "2-digit" });

/** „21.12., 14:30“ */
export function formatDateTime(ms: number): string {
  return dateTimeFormat.format(ms);
}

/** „21.12.“ */
export function formatDay(ms: number): string {
  return dayFormat.format(ms);
}

/** „21.12.2026“ */
export function formatDate(ms: number): string {
  return fullDateFormat.format(ms);
}

/** „Dez. 26“ */
export function formatMonth(ms: number): string {
  return monthFormat.format(ms);
}

export function formatNumber(value: number | null, maximumFractionDigits = 1): string {
  if (value == null) return "–";
  return new Intl.NumberFormat(LOCALE, { maximumFractionDigits }).format(value);
}

/** Datenrate in Byte/s mit dezimalen Einheiten, z. B. „1,2 MB/s“. */
export function formatRate(bytesPerSec: number | null): string {
  return bytesPerSec == null ? "–" : `${formatBytes(bytesPerSec)}/s`;
}

/** Sekunden als kurze Dauer: „10 s“, „5 Min.“, „2 Std.“ */
export function formatDuration(seconds: number): string {
  if (seconds < 60) return `${seconds} s`;
  if (seconds < 3600) return `${formatNumber(seconds / 60)} Min.`;
  return `${formatNumber(seconds / 3600)} Std.`;
}

/** Anzahl mit Einzahl oder Mehrzahl: `count(1, "Scout", "Scouts")` → „1 Scout“ */
export function count(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}
