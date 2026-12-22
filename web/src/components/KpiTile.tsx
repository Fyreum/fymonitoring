import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import type uPlot from "uplot";

import { Card } from "./ui";
import { UPlotChart, type MakeOptions } from "./UPlotChart";

interface Props {
  label: string;
  icon: LucideIcon;
  value: ReactNode;
  hint: ReactNode;
  spark?: { makeOptions: MakeOptions; data: uPlot.AlignedData };
}

export function KpiTile({ label, icon: Icon, value, hint, spark }: Props) {
  return (
    <Card className="flex flex-col gap-3">
      <div className="flex items-center justify-between gap-2">
        <span className="eyebrow">{label}</span>
        <Icon className="size-4 text-fg-muted" strokeWidth={1.75} aria-hidden="true" />
      </div>
      <div className="min-w-0">
        <div className="flex h-8 items-end justify-between gap-3">
          <div className="text-2xl leading-none font-semibold tracking-[-0.02em] whitespace-nowrap tabular-nums @2xl:text-[28px]">
            {value}
          </div>
          {spark && (
            <UPlotChart
              className="h-8 max-w-28 flex-1"
              height={32}
              makeOptions={spark.makeOptions}
              data={spark.data}
            />
          )}
        </div>
        <div className="mt-2 truncate text-[13px] text-fg-secondary">{hint}</div>
      </div>
    </Card>
  );
}
