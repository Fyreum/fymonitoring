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
    <Card className="flex flex-col justify-between gap-3">
      <div className="flex items-center justify-between gap-2">
        <span className="eyebrow">{label}</span>
        <Icon className="size-4 text-fg-muted" strokeWidth={1.75} aria-hidden="true" />
      </div>
      <div className="flex flex-col gap-3 xl:flex-row xl:items-end xl:justify-between">
        <div className="min-w-0">
          <div className="text-[26px] leading-none font-semibold tracking-[-0.02em] tabular-nums sm:text-[30px]">
            {value}
          </div>
          <div className="mt-2 truncate text-[13px] text-fg-secondary">{hint}</div>
        </div>
        {spark && (
          <UPlotChart
            className="h-10 w-full xl:w-28 xl:shrink-0"
            height={40}
            makeOptions={spark.makeOptions}
            data={spark.data}
          />
        )}
      </div>
    </Card>
  );
}
