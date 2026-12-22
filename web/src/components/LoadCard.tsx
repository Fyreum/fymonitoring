import type { ScoutRow } from "../data/fleetContext";
import { THRESHOLDS } from "../data/model";
import { rowMetrics } from "../data/scoutFilters";
import { Link, paths } from "../router";
import { Card, CardHeader, UsageBar } from "./ui";

const MAX_ROWS = 5;

/** Die am stärksten ausgelasteten Scouts, nach dem höheren Wert aus CPU und RAM. */
export function LoadCard({ rows }: { rows: ScoutRow[] }) {
  const top = rows
    .filter((r) => r.status !== "offline")
    .map((r) => ({ scout: r.scout, ...rowMetrics(r) }))
    .sort((a, b) => Math.max(b.cpu ?? 0, b.mem ?? 0) - Math.max(a.cpu ?? 0, a.mem ?? 0))
    .slice(0, MAX_ROWS);

  return (
    <Card className="flex min-w-0 flex-col gap-4">
      <CardHeader title="Höchste Auslastung" subtitle="CPU und RAM, aktuell" />
      {top.length === 0 ? (
        <p className="py-10 text-center text-sm text-fg-secondary">Kein Scout erreichbar.</p>
      ) : (
        <ul className="flex flex-col gap-4">
          {top.map(({ scout, cpu, mem }) => (
            <li key={scout.id} className="flex flex-col gap-1.5">
              <Link
                to={paths.scout(scout.id)}
                className="w-fit max-w-full truncate text-[13px] font-medium text-fg hover:underline"
              >
                {scout.name}
              </Link>
              <div className="grid grid-cols-2 gap-x-5 text-xs text-fg-secondary">
                {(
                  [
                    ["CPU", cpu, THRESHOLDS.cpu],
                    ["RAM", mem, THRESHOLDS.mem],
                  ] as const
                ).map(([label, value, thresholds]) => (
                  <div key={label} className="flex min-w-0 items-center gap-2.5">
                    <span>{label}</span>
                    <div className="min-w-0 flex-1">
                      <UsageBar
                        value={value}
                        thresholds={thresholds}
                        label={`${scout.name} ${label}`}
                      />
                    </div>
                  </div>
                ))}
              </div>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}
