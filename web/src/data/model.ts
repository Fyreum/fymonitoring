// Datenmodell der Web-UI und abgeleitete Werte (Status, Aggregate).
// Befüllt aus der Basecamp-API (api.ts) oder, ohne Basecamp, aus den Demo-Daten (mock.ts).

export type Scope = "update" | "read_only";
/** Warum ein verfügbares Update nicht eingespielt werden kann (siehe UpdateInfo). */
export type UpdateBlocker = "read_only" | "disabled" | "no_key" | "key_mismatch";
/** running: Übertragung · sent: installiert, Scout startet neu · done · failed */
export type UpdateState = "running" | "sent" | "done" | "failed";

/** Update-Stand eines Scouts, vom Basecamp berechnet. */
export interface UpdateInfo {
  /** Neuerer Build für das Target des Scouts, den das Basecamp verteilen kann */
  availableBuild: number | null;
  blocker: UpdateBlocker | null;
  /** Letztes Update */
  state: UpdateState | null;
  targetBuild: number | null;
  error: string | null;
  changedMs: number | null;
  /** Build, den der Scout nach wiederholten Abstürzen zurückgerollt hat */
  failedBuild: number | null;
}

/** Übertragung oder Neustart gerade im Gang? Hängengebliebene Zustände zählen nach 10 Min. nicht. */
export function updateInProgress(update: UpdateInfo, nowMs: number): boolean {
  return (
    (update.state === "running" || update.state === "sent") &&
    update.changedMs != null &&
    nowMs - update.changedMs < 10 * 60_000
  );
}
export type ScoutStatus = "online" | "warning" | "critical" | "offline";
export type Level = "ok" | "warning" | "critical";

export interface DiskInfo {
  mount: string;
  usedBytes: number;
  /** Für normale Benutzer frei; ohne die für root reservierten Blöcke. */
  availableBytes: number;
  totalBytes: number;
}

export interface Scout {
  id: string;
  /** Anzeigename; Default ist der Hostname, im Basecamp umbenennbar. */
  name: string;
  hostname: string;
  /** host:port, unter dem das Basecamp den Scout abfragt */
  address: string;
  target: string;
  /** null, solange der Scout noch nie erreicht wurde */
  build: number | null;
  scope: Scope;
  update: UpdateInfo;
  tags: string[];
  /** Letzter erfolgreicher Abruf durch das Basecamp; null = noch nie erreicht */
  lastSeenMs: number | null;
  /** Letzter Abruffehler des Basecamps, null wenn der letzte Abruf geklappt hat */
  error: string | null;
  /** Load (1 Min.) des letzten Messwerts */
  load1: number | null;
  cores: number;
  memTotalBytes: number;
  disks: DiskInfo[];
  /** Zeitreihe im uPlot-Format: Zeit in Sekunden, Werte in Prozent, null = keine Daten. */
  series: {
    t: number[];
    cpu: (number | null)[];
    mem: (number | null)[];
  };
}

export type Values = (number | null)[];

/** Letzter Messwert eines Scouts */
export interface LatestSample {
  cpuPct: number;
  memTotalBytes: number;
  memUsedBytes: number;
  memAvailableBytes: number;
  swapTotalBytes: number;
  swapUsedBytes: number;
  load1: number | null;
  netRxBytesPerSec: number;
  netTxBytesPerSec: number;
}

/** Alles, was die Detailseite über einen Scout zeigt */
export interface ScoutDetail {
  scout: Scout;
  /** Im Basecamp vergebener Name; null = Name vom Scout bzw. Hostname */
  displayName: string | null;
  /** Gepinnter Fingerprint; null = wird beim nächsten Kontakt übernommen */
  fingerprint: string | null;
  /** Ob der Scout selbst Updates zulässt (`allow_updates` in seiner Config) */
  updatesEnabled: boolean | null;
  sampleIntervalS: number | null;
  addedMs: number | null;
  lastSampleMs: number | null;
  latest: LatestSample | null;
  /** Dateisystem je Mount, z. B. ext4 */
  fsTypes: Record<string, string>;
  /** Alle Werte in Prozent außer Load (absolut) und Netz (Byte/s) */
  series: {
    t: number[];
    cpu: Values;
    /** Höchste CPU-Auslastung je Zeitfenster; null, wenn das Basecamp sie nicht liefert */
    cpuMax: Values | null;
    mem: Values;
    swap: Values;
    load1: Values;
    netRx: Values;
    netTx: Values;
    disks: Record<string, Values>;
  };
}

/** Schwellenwerte [Warnung, kritisch] in Prozent (siehe DESIGN.md 2.2). */
export const THRESHOLDS = {
  cpu: [75, 90],
  mem: [75, 90],
  disk: [85, 95],
} as const satisfies Record<string, readonly [number, number]>;

/** Ab so langer Funkstille gilt ein Scout als offline. */
export const OFFLINE_AFTER_MS = 2 * 60_000;

export function level(value: number, [warn, crit]: readonly [number, number]): Level {
  if (value >= crit) return "critical";
  if (value >= warn) return "warning";
  return "ok";
}

export function lastValue(values: (number | null)[]): number | null {
  for (let i = values.length - 1; i >= 0; i--) {
    const v = values[i];
    if (v != null) return v;
  }
  return null;
}

/** Belegung wie bei `df`: belegt / (belegt + frei), die root-Reserve zählt nicht als frei. */
export function diskPct(disk: DiskInfo): number {
  const usable = disk.usedBytes + disk.availableBytes;
  return usable > 0 ? (disk.usedBytes / usable) * 100 : 0;
}

/** Die am stärksten belegte Disk eines Scouts. */
export function fullestDisk(scout: Scout): DiskInfo | null {
  return scout.disks.reduce<DiskInfo | null>(
    (max, d) => (max == null || diskPct(d) > diskPct(max) ? d : max),
    null,
  );
}

export function scoutStatus(scout: Scout, nowMs: number): ScoutStatus {
  if (scout.lastSeenMs == null || nowMs - scout.lastSeenMs > OFFLINE_AFTER_MS) return "offline";
  const levels: Level[] = [
    level(lastValue(scout.series.cpu) ?? 0, THRESHOLDS.cpu),
    level(lastValue(scout.series.mem) ?? 0, THRESHOLDS.mem),
    ...scout.disks.map((d) => level(diskPct(d), THRESHOLDS.disk)),
  ];
  if (levels.includes("critical")) return "critical";
  if (levels.includes("warning")) return "warning";
  return "online";
}

/** Durchschnitt über alle Scouts je Zeitpunkt (alle Scouts teilen dieselbe Zeitachse). */
export function fleetAverage(scouts: Scout[], key: "cpu" | "mem"): (number | null)[] {
  const length = scouts[0]?.series.t.length ?? 0;
  const out: (number | null)[] = new Array(length);
  for (let i = 0; i < length; i++) {
    let sum = 0;
    let count = 0;
    for (const s of scouts) {
      const v = s.series[key][i];
      if (v != null) {
        sum += v;
        count++;
      }
    }
    out[i] = count > 0 ? sum / count : null;
  }
  return out;
}
