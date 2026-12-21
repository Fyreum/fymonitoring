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
