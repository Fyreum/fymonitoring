import { diskPct, THRESHOLDS, type Scout } from "../data/model";
import { formatBytes } from "../format";
import { Link, paths } from "../router";
import { Card, CardHeader, UsageBar } from "./ui";

const MAX_ROWS = 5;

export function DiskCard({ scouts }: { scouts: Scout[] }) {
  const rows = scouts
    .flatMap((s) => s.disks.map((d) => ({ scout: s, disk: d, pct: diskPct(d) })))
    .sort((a, b) => b.pct - a.pct)
    .slice(0, MAX_ROWS);

  return (
    <Card className="flex min-w-0 flex-col gap-4">
      <CardHeader title="Disk-Belegung" subtitle="Die vollsten Dateisysteme" />
      {rows.length === 0 ? (
        <p className="py-10 text-center text-sm text-fg-secondary">Keine Daten.</p>
      ) : (
        <ul className="flex flex-col gap-4">
          {rows.map(({ scout, disk, pct }) => (
            <li key={`${scout.id}:${disk.mount}`} className="flex flex-col gap-1.5">
              <div className="flex items-baseline justify-between gap-3 text-[13px]">
                <span className="min-w-0 truncate">
                  <Link to={paths.scout(scout.id)} className="font-medium text-fg hover:underline">
                    {scout.name}
                  </Link>{" "}
                  <span className="font-mono text-xs text-fg-secondary">{disk.mount}</span>
                </span>
                <span className="shrink-0 font-mono text-xs text-fg-muted tabular-nums">
                  {formatBytes(disk.usedBytes)} / {formatBytes(disk.totalBytes)}
                </span>
              </div>
              <UsageBar
                value={pct}
                thresholds={THRESHOLDS.disk}
                label={`${scout.name} ${disk.mount}`}
              />
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}
