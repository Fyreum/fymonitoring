// Deterministische Demo-Daten für die Web-UI ohne Basecamp (`npm run dev` ohne Backend, `?demo`).

import type { DiskInfo, Scope, Scout } from "./model";

export const LATEST_SCOUT_BUILD = 57;
export const SAMPLE_INTERVAL_S = 20;
export const HISTORY_S = 6 * 3600;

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
    build: 57,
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

function generate(nowS: number): Scout[] {
  const n = HISTORY_S / SAMPLE_INTERVAL_S + 1;
  const end = Math.floor(nowS / SAMPLE_INTERVAL_S) * SAMPLE_INTERVAL_S;
  const t = Array.from({ length: n }, (_, i) => end - (n - 1 - i) * SAMPLE_INTERVAL_S);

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

    return {
      id: `scout-${index + 1}`,
      name: def.name,
      hostname: def.hostname,
      address: `${def.hostname}:7443`,
      target: def.target,
      build: def.build,
      scope: def.scope,
      tags: def.tags,
      lastSeenMs: lastSeenS * 1000,
      error: def.offlineSinceMin ? "GET /v1/info: Verbindung abgelehnt" : null,
      cores: def.cores,
      memTotalBytes: def.memGb * GB,
      disks,
      series: { t, cpu, mem },
    };
  });
}

export function demoScouts(nowMs: number): Scout[] {
  return generate(nowMs / 1000);
}
