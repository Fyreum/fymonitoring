import {
  AlertTriangle,
  ArrowLeft,
  Cpu,
  Gauge,
  HardDrive,
  MemoryStick,
  Network,
  Pencil,
  RotateCw,
  Trash2,
} from "lucide-react";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import type uPlot from "uplot";

import { ScoutActiveAlerts, ScoutAlertHistory } from "../components/AlertParts";
import { KpiTile } from "../components/KpiTile";
import { RemoveScoutDialog, EditScoutDialog } from "../components/ScoutDialogs";
import { ScoutUpdate } from "../components/ScoutUpdate";
import { TimeSeriesCard } from "../components/TimeSeriesCard";
import {
  Button,
  Card,
  CardHeader,
  Segmented,
  StatusBadge,
  UnreachableBanner,
  UsageBar,
} from "../components/ui";
import {
  NUMBER,
  PERCENT,
  RATE,
  sparklineOptions,
  type SeriesSpec,
  type ValueFormat,
} from "../components/UPlotChart";
import { api } from "../data/api";
import type { Mode } from "../data/basecamp";
import { useCurrentFleet } from "../data/fleetContext";
import {
  diskPct,
  lastValue,
  scoutStatus,
  THRESHOLDS,
  type ScoutDetail,
  type Values,
} from "../data/model";
import { RANGE_OPTIONS, RANGES, type Range } from "../data/ranges";
import { useScoutDetail } from "../data/useScoutDetail";
import { errorText } from "../data/validation";
import {
  formatBytes,
  formatDate,
  formatDateTime,
  formatDuration,
  formatNumber,
  formatPct,
  formatRate,
  formatRelative,
} from "../format";
import { Link, navigate, paths, useBackTarget, type BackTarget } from "../router";

/** Ohne Herkunft (Seitenleiste, direkter Aufruf) führt der Zurück-Link zur Übersicht. */
const BACK_DEFAULT: BackTarget = { to: paths.overview(), label: "Übersicht" };

interface Props {
  mode: Mode;
  id: string;
  range: Range;
  onRangeChange: (range: Range) => void;
}

export function ScoutDetailPage({ mode, id, range, onRangeChange }: Props) {
  const { state, error, refresh } = useScoutDetail(mode, id, RANGES[range].seconds);
  const fleet = useCurrentFleet();
  const name = state.status === "ready" ? state.detail.scout.name : null;

  useEffect(() => {
    document.title = name ? `${name} · FyMonitoring` : "FyMonitoring";
  }, [name]);

  return (
    <>
      <BackLink />
      {state.status === "loading" && (
        <p className="py-16 text-center text-sm text-fg-secondary">Lade Scout …</p>
      )}
      {state.status === "notFound" && <NotFound />}
      {state.status === "ready" && (
        <DetailView
          mode={mode}
          detail={state.detail}
          nowMs={state.nowMs}
          loadError={error}
          range={range}
          onRangeChange={onRangeChange}
          onChanged={() => {
            refresh();
            fleet.refresh();
          }}
        />
      )}
    </>
  );
}

function BackLink() {
  const back = useBackTarget(BACK_DEFAULT);
  return (
    <Link
      to={back.to}
      className="inline-flex w-fit items-center gap-1.5 rounded-full text-[13px] font-medium text-fg-secondary hover:text-fg"
    >
      <ArrowLeft className="size-4" aria-hidden="true" />
      {back.label}
    </Link>
  );
}

function NotFound() {
  return (
    <Card className="mt-4 flex flex-col items-start gap-2">
      <h1 className="text-[17px] font-semibold">Scout nicht gefunden</h1>
      <p className="text-sm text-fg-secondary">
        Vielleicht wurde er inzwischen entfernt. Alle eingetragenen Scouts stehen in der
        Seitenleiste.
      </p>
    </Card>
  );
}

const cpuSpark = sparklineOptions("--chart-cpu", [0, 100]);
const memSpark = sparklineOptions("--chart-memory", [0, 100]);
const loadSpark = sparklineOptions("--chart-disk");
const netSpark = sparklineOptions("--chart-net");

/**
 * Load-Achse nach der Load selbst skalieren, nicht nach der Kernlinie: bei 16 Kernen und
 * Load 0,3 wäre die Kurve sonst ein Strich am Boden. Die Kernlinie erscheint, sobald die
 * Load in ihre Nähe kommt.
 */
const LOAD: ValueFormat = {
  ...NUMBER,
  range: (u) => {
    let max = 0;
    for (const v of u.data[1] ?? []) if (v != null && v > max) max = v;
    return [0, Math.max(1, max * 1.25)];
  },
};

const CPU_SERIES: SeriesSpec = { label: "CPU", colorVar: "--chart-cpu", fill: true };
const CPU_MAX_SERIES: SeriesSpec = { label: "Spitze", colorVar: "--chart-cpu", faint: true };
/** Ab diesem Zeitraum zeigt der CPU-Chart die Spitzen je Fenster als blasse Linie. */
const SHOW_MAX_FROM_S = 86_400;

const RAM_SERIES: SeriesSpec = { label: "RAM", colorVar: "--chart-memory", fill: true };
const SWAP_SERIES: SeriesSpec = { label: "Swap", colorVar: "--chart-4", dash: [4, 4] };

const DISK_COLORS = [
  "--chart-1",
  "--chart-2",
  "--chart-3",
  "--chart-4",
  "--chart-5",
  "--chart-6",
] as const;

function DetailView({
  mode,
  detail,
  nowMs,
  loadError,
  range,
  onRangeChange,
  onChanged,
}: {
  mode: Mode;
  detail: ScoutDetail;
  nowMs: number;
  loadError: string | null;
  range: Range;
  onRangeChange: (range: Range) => void;
  onChanged: () => void;
}) {
  const { scout, series, latest } = detail;
  // Status und aktuelle Werte wie in der Seitenleiste: bei langen Zeiträumen ist der letzte Punkt
  // der Kurve ein Mittel über Stunden oder Tage.
  const { rows } = useCurrentFleet();
  const row = rows.find((r) => r.scout.id === scout.id);
  const now = row?.scout ?? scout;
  const status = row?.status ?? scoutStatus(scout, nowMs);
  const demo = mode.kind === "demo";
  const [dialog, setDialog] = useState<"edit" | "remove" | null>(null);
  const back = useBackTarget(BACK_DEFAULT);

  const charts = useMemo(() => {
    const { t } = series;
    const hasSwap =
      (latest?.swapTotalBytes ?? 0) > 0 || series.swap.some((v) => v != null && v > 0);
    const mounts = Object.keys(series.disks);
    const showMax = series.cpuMax != null && RANGES[range].seconds >= SHOW_MAX_FROM_S;
    return {
      cpu: [t, series.cpu] as uPlot.AlignedData,
      cpuChart: (showMax ? [t, series.cpu, series.cpuMax] : [t, series.cpu]) as uPlot.AlignedData,
      cpuSeries: showMax ? [CPU_SERIES, CPU_MAX_SERIES] : [CPU_SERIES],
      memory: (hasSwap ? [t, series.mem, series.swap] : [t, series.mem]) as uPlot.AlignedData,
      memorySeries: hasSwap ? [RAM_SERIES, SWAP_SERIES] : [RAM_SERIES],
      // Load im Verhältnis zur Kernzahl: dauerhaft darüber heißt, Prozesse warten auf CPU-Zeit.
      load: [
        t,
        series.load1,
        series.load1.map((v) => (v == null ? null : scout.cores || null)),
      ] as uPlot.AlignedData,
      net: [t, series.netRx, series.netTx] as uPlot.AlignedData,
      disks: [t, ...mounts.map((m) => series.disks[m])] as uPlot.AlignedData,
      diskSeries: mounts.map((mount, i) => ({
        label: mount,
        colorVar: DISK_COLORS[i % DISK_COLORS.length],
        fill: false,
      })) satisfies SeriesSpec[],
    };
  }, [series, latest, scout.cores, range]);

  const rangeLabel = RANGES[range].label;
  const memPct = lastValue(now.series.mem);
  /** Aktueller Wert einer Reihe; offline unbekannt statt veraltet */
  const live = (values: Values) => (status === "offline" ? null : lastValue(values));

  return (
    <>
      <header className="mt-1 mb-2 flex flex-wrap items-start justify-between gap-4">
        <div className="min-w-0">
          <StatusBadge status={status} />
          <h1 className="mt-2 truncate text-2xl leading-tight font-semibold tracking-[-0.02em]">
            {scout.name}
          </h1>
          <p className="mt-1 flex flex-wrap items-center gap-x-2 font-mono text-xs text-fg-muted">
            <span>{scout.hostname}</span>
            {scout.hostname !== scout.address && <span>· {scout.address}</span>}
          </p>
          {scout.tags.length > 0 && (
            <div className="mt-3 flex flex-wrap gap-1.5">
              {scout.tags.map((tag) => (
                <span
                  key={tag}
                  className="rounded-full bg-surface-raised px-2.5 py-0.5 font-mono text-[11px] text-fg-secondary"
                >
                  {tag}
                </span>
              ))}
            </div>
          )}
        </div>
        <div className="flex gap-2">
          <Button compact onClick={() => setDialog("edit")}>
            <Pencil className="size-4" aria-hidden="true" />
            Bearbeiten
          </Button>
          <Button compact variant="danger-ghost" onClick={() => setDialog("remove")}>
            <Trash2 className="size-4" aria-hidden="true" />
            Entfernen
          </Button>
        </div>
      </header>

      {loadError && <UnreachableBanner error={loadError} />}
      {scout.error && (
        <PollError
          error={scout.error}
          canRetry={mode.kind === "live"}
          id={scout.id}
          onRetried={onChanged}
        />
      )}
      <ScoutActiveAlerts scoutId={scout.id} nowMs={nowMs} demo={demo} />
      <ScoutUpdate
        mode={mode}
        detail={detail}
        status={status}
        nowMs={nowMs}
        onChanged={onChanged}
      />

      <div className="grid grid-cols-2 gap-3 sm:gap-4 @4xl:grid-cols-4">
        <KpiTile
          label="CPU"
          icon={Cpu}
          value={formatPct(lastValue(now.series.cpu))}
          hint={scout.cores ? `${scout.cores} Kerne` : "Kerne unbekannt"}
          spark={{ makeOptions: cpuSpark, data: charts.cpu }}
        />
        <KpiTile
          label="RAM"
          icon={MemoryStick}
          value={formatPct(memPct)}
          hint={
            latest && status !== "offline"
              ? `${formatBytes(latest.memUsedBytes)} / ${formatBytes(latest.memTotalBytes)}`
              : "keine Daten"
          }
          spark={{ makeOptions: memSpark, data: [series.t, series.mem] }}
        />
        <KpiTile
          label="Load"
          icon={Gauge}
          value={formatNumber(live(series.load1), 2)}
          hint={scout.cores ? `1 Min. · ${scout.cores} Kerne` : "1 Min."}
          spark={{ makeOptions: loadSpark, data: [series.t, series.load1] }}
        />
        <KpiTile
          label="Netzwerk"
          icon={Network}
          value={<span className="text-lg @2xl:text-2xl">↓ {formatRate(live(series.netRx))}</span>}
          hint={`↑ ${formatRate(live(series.netTx))} gesendet`}
          spark={{ makeOptions: netSpark, data: [series.t, series.netRx] }}
        />
      </div>

      <div className="mt-3 flex flex-wrap items-center justify-between gap-3 sm:mt-5">
        <h2 className="text-[17px] font-semibold tracking-[-0.01em]">Verlauf</h2>
        <Segmented<Range>
          label="Zeitraum"
          value={range}
          onChange={onRangeChange}
          options={RANGE_OPTIONS}
        />
      </div>

      <div className="grid grid-cols-1 gap-3 sm:gap-4 @4xl:grid-cols-2">
        <TimeSeriesCard
          title="CPU-Auslastung"
          subtitle={charts.cpuSeries.length > 1 ? `Mittel und Spitzen, ${rangeLabel}` : rangeLabel}
          series={charts.cpuSeries}
          data={charts.cpuChart}
        />
        <TimeSeriesCard
          title="Arbeitsspeicher"
          subtitle={charts.memorySeries.length > 1 ? `RAM und Swap, ${rangeLabel}` : rangeLabel}
          series={charts.memorySeries}
          data={charts.memory}
        />
        <TimeSeriesCard
          title="Load"
          subtitle={
            scout.cores
              ? `Mittel über 1 Minute; ab ${scout.cores} (Kerne) warten Prozesse auf CPU-Zeit`
              : "Mittel über 1 Minute"
          }
          series={[
            { label: "Load", colorVar: "--chart-disk", fill: true },
            { label: "Kerne", colorVar: "--fg-muted", dash: [4, 4] },
          ]}
          data={charts.load}
          format={LOAD}
        />
        <TimeSeriesCard
          title="Netzwerk"
          subtitle={`Summe aller Interfaces, ${rangeLabel}`}
          series={[
            { label: "Empfangen", colorVar: "--chart-net" },
            { label: "Gesendet", colorVar: "--chart-6", dash: [4, 4] },
          ]}
          data={charts.net}
          format={RATE}
        />
        <FileSystems detail={detail} />
        <TimeSeriesCard
          title="Disk-Belegung im Verlauf"
          subtitle={rangeLabel}
          series={charts.diskSeries}
          data={charts.disks}
          format={PERCENT}
        />
      </div>

      <ScoutAlertHistory mode={mode} scoutId={scout.id} />
      <Details detail={detail} nowMs={nowMs} />

      <EditScoutDialog
        open={dialog === "edit"}
        onClose={() => setDialog(null)}
        detail={detail}
        demo={demo}
        onSaved={onChanged}
      />
      <RemoveScoutDialog
        open={dialog === "remove"}
        onClose={() => setDialog(null)}
        detail={detail}
        basecampFingerprint={mode.kind === "live" ? mode.info.fingerprint : null}
        demo={demo}
        onRemoved={() => navigate(back.to, { replace: true })}
      />
    </>
  );
}

function PollError({
  error,
  canRetry,
  id,
  onRetried,
}: {
  error: string;
  canRetry: boolean;
  id: string;
  onRetried: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [retryError, setRetryError] = useState<string | null>(null);

  async function retry() {
    setBusy(true);
    setRetryError(null);
    try {
      await api.pollNow(Number(id));
      // Der Poller fragt im Hintergrund ab; kurz warten, dann den neuen Stand laden.
      await new Promise((r) => setTimeout(r, 1500));
      onRetried();
    } catch (err) {
      setRetryError(errorText(err));
    }
    setBusy(false);
  }

  return (
    <div className="flex flex-col gap-3 rounded-tile bg-danger/10 p-4 text-sm sm:flex-row sm:items-start sm:justify-between">
      <div className="flex min-w-0 items-start gap-3">
        <AlertTriangle className="mt-0.5 size-5 shrink-0 text-danger-fg" aria-hidden="true" />
        <div className="min-w-0">
          <p className="font-medium">Letzter Abruf fehlgeschlagen</p>
          <p className="mt-1 font-mono text-xs break-words text-danger-fg">{error}</p>
          {retryError && <p className="mt-1 text-xs text-danger-fg">{retryError}</p>}
        </div>
      </div>
      {canRetry && (
        <Button compact onClick={retry} disabled={busy} className="self-end sm:self-start">
          <RotateCw className={`size-4 ${busy ? "animate-spin" : ""}`} aria-hidden="true" />
          Erneut versuchen
        </Button>
      )}
    </div>
  );
}

function FileSystems({ detail }: { detail: ScoutDetail }) {
  const disks = [...detail.scout.disks].sort((a, b) => a.mount.localeCompare(b.mount));
  return (
    <Card className="flex min-w-0 flex-col gap-4">
      <CardHeader title="Dateisysteme" subtitle="Aktuelle Belegung, gerechnet wie df" />
      {disks.length === 0 ? (
        <p className="py-10 text-center text-sm text-fg-secondary">Keine Daten.</p>
      ) : (
        <ul className="flex flex-col gap-4">
          {disks.map((disk) => (
            <li key={disk.mount} className="flex flex-col gap-1.5">
              <div className="flex items-baseline justify-between gap-3 text-[13px]">
                <span className="flex min-w-0 items-baseline gap-2">
                  <HardDrive
                    className="size-3.5 shrink-0 self-center text-fg-muted"
                    aria-hidden="true"
                  />
                  <span className="truncate font-mono text-fg">{disk.mount}</span>
                  {detail.fsTypes[disk.mount] && (
                    <span className="shrink-0 font-mono text-[11px] text-fg-muted">
                      {detail.fsTypes[disk.mount]}
                    </span>
                  )}
                </span>
                <span className="shrink-0 font-mono text-xs text-fg-muted tabular-nums">
                  {formatBytes(disk.availableBytes)} frei von {formatBytes(disk.totalBytes)}
                </span>
              </div>
              <UsageBar value={diskPct(disk)} thresholds={THRESHOLDS.disk} label={disk.mount} />
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}

function Details({ detail, nowMs }: { detail: ScoutDetail; nowMs: number }) {
  const { scout } = detail;
  const rows: [string, ReactNode][] = [
    ["Hostname", <Mono>{scout.hostname}</Mono>],
    ["Adresse", <Mono>{scout.address}</Mono>],
    [
      "Version",
      scout.build != null ? (
        <>
          <Mono>b{scout.build}</Mono>
          {scout.target && <span className="text-fg-muted"> · {scout.target}</span>}
          {scout.update.availableBuild != null && (
            <span className="text-warning-fg">
              {" "}
              · Update auf b{scout.update.availableBuild} verfügbar
            </span>
          )}
        </>
      ) : (
        "unbekannt"
      ),
    ],
    [
      "Rechte",
      scout.scope === "update" ? "Lesen und Remote-Updates" : "Nur lesen, keine Remote-Updates",
    ],
    [
      "Updates am Scout",
      detail.updatesEnabled == null
        ? "unbekannt"
        : detail.updatesEnabled
          ? "erlaubt"
          : "in der Konfiguration abgeschaltet",
    ],
    [
      "Messintervall",
      detail.sampleIntervalS ? formatDuration(detail.sampleIntervalS) : "unbekannt",
    ],
    [
      "Letzter Kontakt",
      scout.lastSeenMs == null ? (
        "nie"
      ) : (
        <span title={formatDateTime(scout.lastSeenMs)}>
          {formatRelative(scout.lastSeenMs, nowMs)}
        </span>
      ),
    ],
    ["Hinzugefügt", detail.addedMs ? formatDate(detail.addedMs) : "unbekannt"],
    [
      "Fingerprint",
      detail.fingerprint ? (
        <Mono className="break-all">{detail.fingerprint}</Mono>
      ) : (
        "wird beim nächsten Kontakt übernommen"
      ),
    ],
  ];

  return (
    <Card className="flex flex-col gap-4">
      <CardHeader title="Details" />
      <dl className="grid gap-x-8 gap-y-3 text-sm sm:grid-cols-2 @6xl:grid-cols-3">
        {rows.map(([label, value]) => (
          <div
            key={label}
            className={`flex min-w-0 flex-col gap-0.5 ${label === "Fingerprint" ? "sm:col-span-2 @6xl:col-span-3" : ""}`}
          >
            <dt className="text-xs text-fg-muted">{label}</dt>
            <dd className="min-w-0 text-fg">{value}</dd>
          </div>
        ))}
      </dl>
    </Card>
  );
}

function Mono({ children, className = "" }: { children: ReactNode; className?: string }) {
  return <span className={`font-mono text-[13px] ${className}`}>{children}</span>;
}
