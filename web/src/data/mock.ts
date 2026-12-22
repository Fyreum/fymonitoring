// Deterministische Demo-Daten für die Web-UI ohne Basecamp (`npm run dev` ohne Backend, `?demo`).

import {
  diskPct,
  lastValue,
  type DiskInfo,
  type Scope,
  type Scout,
  type ScoutDetail,
  type UpdateInfo,
} from "./model";

export const LATEST_SCOUT_BUILD = 57;
const SAMPLE_INTERVAL_S = 20;
/** Wie die API: höchstens so viele Punkte je Zeitraum */
const MAX_POINTS = 600;

const GB = 1000 ** 3;

function mulberry32(seed: number): () => number {
  let a = seed;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

interface WalkSpec {
  /** Zielwert in Abhängigkeit vom Fortschritt 0..1 */
  base: (progress: number) => number;
  volatility: number;
  /** Wahrscheinlichkeit eines Ausreißers je Messpunkt */
  spikes?: number;
}

function walk(rand: () => number, n: number, spec: WalkSpec): number[] {
  const out: number[] = new Array(n);
  let v = spec.base(0);
  for (let i = 0; i < n; i++) {
    const target = spec.base(i / (n - 1));
    v += (rand() - 0.5) * spec.volatility + (target - v) * 0.08;
    let sample = v;
    if (spec.spikes && rand() < spec.spikes) sample += 10 + rand() * 25;
    out[i] = Math.round(Math.min(100, Math.max(0, sample)) * 10) / 10;
  }
  return out;
}

const constant = (x: number) => () => x;

interface ScoutDef {
  name: string;
  hostname: string;
  target: string;
  build: number;
  scope: Scope;
  tags: string[];
  cores: number;
  memGb: number;
  disks: [mount: string, totalGb: number, usedRatio: number][];
  cpu: WalkSpec;
  mem: WalkSpec;
  /** Seit so vielen Minuten keine Daten mehr */
  offlineSinceMin?: number;
  /** `allow_updates` in der Scout-Konfiguration; Default: wie der Scope */
  updatesEnabled?: boolean;
  /** Dieser Build wurde nach Abstürzen zurückgerollt */
  failedBuild?: number;
}

const DEFS: ScoutDef[] = [
  {
    name: "web-01",
    hostname: "web-01.prod.internal",
    target: "x86_64-unknown-linux-musl",
    build: 57,
    scope: "update",
    tags: ["prod", "web"],
    cores: 4,
    memGb: 8,
    disks: [
      ["/", 80, 0.54],
      ["/var/log", 20, 0.71],
    ],
    cpu: { base: (p) => 34 + 10 * Math.sin(p * Math.PI * 3), volatility: 6, spikes: 0.01 },
    mem: { base: constant(61), volatility: 1.2 },
  },
  {
    name: "web-02",
    hostname: "web-02.prod.internal",
    target: "x86_64-unknown-linux-musl",
    build: 56,
    failedBuild: 57,
    scope: "update",
    tags: ["prod", "web"],
    cores: 4,
    memGb: 8,
    disks: [
      ["/", 80, 0.49],
      ["/var/log", 20, 0.66],
    ],
    cpu: { base: (p) => 30 + 9 * Math.sin(p * Math.PI * 3 + 0.4), volatility: 6, spikes: 0.01 },
    mem: { base: constant(58), volatility: 1.2 },
  },
  {
    name: "db-01",
    hostname: "db-01.prod.internal",
    target: "x86_64-unknown-linux-musl",
    build: 57,
    scope: "update",
    tags: ["prod", "db"],
    cores: 8,
    memGb: 32,
    disks: [
      ["/", 40, 0.41],
      ["/var/lib/postgresql", 500, 0.88],
    ],
    cpu: { base: constant(46), volatility: 9, spikes: 0.02 },
    mem: { base: (p) => 80 + 4 * p, volatility: 0.8 },
  },
  {
    name: "worker-01",
    hostname: "worker-01.prod.internal",
    target: "x86_64-unknown-linux-musl",
    build: 55,
    scope: "update",
    tags: ["prod", "jobs"],
    cores: 16,
    memGb: 64,
    disks: [["/", 200, 0.37]],
    cpu: { base: (p) => (p > 0.9 ? 93 : 52), volatility: 10, spikes: 0.03 },
    mem: { base: constant(47), volatility: 2 },
  },
  {
    name: "backup-nas",
    hostname: "nas.home.lan",
    target: "x86_64-unknown-linux-musl",
    build: 57,
    scope: "read_only",
    tags: ["homelab", "storage"],
    cores: 4,
    memGb: 16,
    disks: [
      ["/", 60, 0.33],
      ["/mnt/tank", 8000, 0.962],
    ],
    cpu: { base: (p) => (p > 0.3 && p < 0.45 ? 64 : 7), volatility: 3 },
    mem: { base: constant(36), volatility: 0.6 },
  },
  {
    name: "pi-garage",
    hostname: "pi-garage.home.lan",
    target: "aarch64-unknown-linux-musl",
    build: 52,
    scope: "read_only",
    tags: ["homelab", "iot"],
    cores: 4,
    memGb: 4,
    disks: [["/", 32, 0.63]],
    cpu: { base: constant(14), volatility: 4 },
    mem: { base: constant(41), volatility: 0.8 },
    offlineSinceMin: 47,
  },
];

/** Zeitachse wie von der API: gleich breite Fenster, am Fensterraster ausgerichtet. */
function timeAxis(nowS: number, rangeS: number): number[] {
  const step =
    Math.ceil(Math.max(SAMPLE_INTERVAL_S, rangeS / MAX_POINTS) / SAMPLE_INTERVAL_S) *
    SAMPLE_INTERVAL_S;
  const n = Math.floor(rangeS / step) + 1;
  const end = Math.floor(nowS / step) * step;
  return Array.from({ length: n }, (_, i) => end - (n - 1 - i) * step);
}

/** Update-Stand wie vom Basecamp: neuerer Build, Hinderungsgrund, letzter Versuch. */
function demoUpdate(def: ScoutDef, nowMs: number): UpdateInfo {
  const available = def.build < LATEST_SCOUT_BUILD ? LATEST_SCOUT_BUILD : null;
  const updatesEnabled = def.updatesEnabled ?? def.scope === "update";
  const blocker =
    available == null
      ? null
      : def.scope === "read_only"
        ? "read_only"
        : !updatesEnabled
          ? "disabled"
          : null;
  const failed = def.failedBuild;
  return {
    availableBuild: available,
    blocker,
    state: failed ? "failed" : null,
    targetBuild: failed ?? null,
    error: failed
      ? `b${failed} ist auf dem Scout wiederholt abgestürzt und wurde zurückgerollt; es läuft weiter b${def.build}`
      : null,
    changedMs: failed ? nowMs - 3 * 3_600_000 : null,
    failedBuild: failed ?? null,
  };
}

function generate(nowS: number, rangeS: number): Scout[] {
  // Kurze Zeiträume sind das Ende der letzten Stunde, damit Seitenleiste (15 Min.) und Charts
  // dieselben aktuellen Werte zeigen.
  const t = timeAxis(nowS, Math.max(rangeS, 3600));
  const first = Math.max(0, t.length - timeAxis(nowS, rangeS).length);
  const n = t.length;
  const end = t[n - 1];

  return DEFS.map((def, index) => {
    const rand = mulberry32(index * 7919 + 17);
    let cpu: (number | null)[] = walk(rand, n, def.cpu);
    let mem: (number | null)[] = walk(rand, n, def.mem);
    let lastSeenS = end;

    if (def.offlineSinceMin) {
      lastSeenS = end - def.offlineSinceMin * 60;
      const cut = t.findIndex((x) => x > lastSeenS);
      cpu = cpu.map((v, i) => (i < cut ? v : null));
      mem = mem.map((v, i) => (i < cut ? v : null));
    }

    const disks: DiskInfo[] = def.disks.map(([mount, totalGb, ratio]) => {
      const usedBytes = Math.round(totalGb * ratio * GB);
      return {
        mount,
        totalBytes: totalGb * GB,
        usedBytes,
        availableBytes: totalGb * GB - usedBytes,
      };
    });

    const cpuNow = lastValue(cpu);
    return {
      id: `scout-${index + 1}`,
      name: def.name,
      hostname: def.hostname,
      address: `${def.hostname}:7443`,
      target: def.target,
      build: def.build,
      scope: def.scope,
      update: demoUpdate(def, end * 1000),
      tags: def.tags,
      lastSeenMs: lastSeenS * 1000,
      error: def.offlineSinceMin ? "GET /v1/info: Verbindung abgelehnt" : null,
      load1: cpuNow == null ? null : round((cpuNow / 100) * def.cores * 0.85, 2),
      cores: def.cores,
      memTotalBytes: def.memGb * GB,
      disks,
      series: { t: t.slice(first), cpu: cpu.slice(first), mem: mem.slice(first) },
    };
  });
}

export function demoScouts(nowMs: number, rangeS: number): Scout[] {
  return generate(nowMs / 1000, rangeS);
}

const round = (v: number, digits: number) => Math.round(v * 10 ** digits) / 10 ** digits;

/** Detaildaten eines Demo-Scouts; Load, Netz, Swap und Disk-Verlauf aus der CPU abgeleitet. */
export function demoDetail(nowMs: number, rangeS: number, id: string): ScoutDetail | null {
  const scouts = generate(nowMs / 1000, rangeS);
  const index = scouts.findIndex((s) => s.id === id);
  if (index < 0) return null;
  const scout = scouts[index];
  const def = DEFS[index];
  const rand = mulberry32(index * 104_729 + 7);
  const { t, cpu, mem } = scout.series;
  const n = t.length;
  const online = (i: number) => cpu[i] != null;

  const load1 = cpu.map((c) =>
    c == null ? null : round((c / 100) * def.cores * 0.85 + rand() * 0.3, 2),
  );
  const netRx = cpu.map((c) =>
    c == null ? null : Math.round((c + 2) * 9_000 * (0.8 + rand() * 0.4)),
  );
  const netTx = netRx.map((rx) => (rx == null ? null : Math.round(rx * (0.25 + rand() * 0.1))));
  // Spitzen je Fenster: je breiter das Fenster, desto eher ist ein kurzer Ausreißer dabei.
  const stepS = n > 1 ? t[1] - t[0] : 0;
  const spikeSize = Math.min(35, 4 + stepS / 60);
  const cpuMax = cpu.map((c) =>
    c == null ? null : round(Math.min(100, c + rand() * spikeSize + (rand() < 0.05 ? 25 : 0)), 1),
  );
  const swapBase = (index * 3) % 9;
  const swap = cpu.map((c) => (c == null ? null : round(swapBase + rand() * 0.6, 1)));
  // Disks wachsen im ersten Monat um ~0,4 Prozentpunkte pro Tag auf den heutigen Stand zu,
  // davor langsamer – sonst wären sie in der Jahresansicht anfangs leer.
  const days = rangeS / 86_400;
  const growth = Math.min(days, 30) * 0.4 + Math.max(0, days - 30) * 0.05;
  const disks = Object.fromEntries(
    scout.disks.map((d) => {
      const now = diskPct(d);
      const values = t.map((_, i) =>
        online(i) ? round(Math.max(0, now - (growth * (n - 1 - i)) / Math.max(1, n - 1)), 1) : null,
      );
      return [d.mount, values];
    }),
  );

  const cpuNow = lastValue(cpu);
  const memNow = lastValue(mem) ?? 0;
  const memTotal = scout.memTotalBytes;
  const swapTotal = 4 * GB;
  return {
    scout,
    displayName: def.name,
    fingerprint: `sha256:${Array.from({ length: 32 }, () =>
      Math.floor(rand() * 256)
        .toString(16)
        .padStart(2, "0"),
    ).join("")}`,
    updatesEnabled: def.updatesEnabled ?? scout.scope === "update",
    sampleIntervalS: 10,
    addedMs: nowMs - (30 + index * 11) * 86_400_000,
    lastSampleMs: scout.lastSeenMs,
    latest:
      cpuNow == null
        ? null
        : {
            cpuPct: cpuNow,
            memTotalBytes: memTotal,
            memUsedBytes: Math.round((memNow / 100) * memTotal),
            memAvailableBytes: Math.round((1 - memNow / 100) * memTotal),
            swapTotalBytes: swapTotal,
            swapUsedBytes: Math.round(((lastValue(swap) ?? 0) / 100) * swapTotal),
            load1: lastValue(load1),
            netRxBytesPerSec: lastValue(netRx) ?? 0,
            netTxBytesPerSec: lastValue(netTx) ?? 0,
          },
    fsTypes: Object.fromEntries(
      scout.disks.map((d) => [
        d.mount,
        d.mount === "/mnt/tank" ? "zfs" : d.mount === "/" ? "ext4" : "xfs",
      ]),
    ),
    series: { t, cpu, cpuMax, mem, swap, load1, netRx, netTx, disks },
  };
}
