import type { ComponentPropsWithoutRef, ReactNode } from "react";

import { level, type Level, type ScoutStatus } from "../data/model";
import { formatPct } from "../format";

export function Card({ className = "", ...rest }: ComponentPropsWithoutRef<"section">) {
  return (
    <section className={`min-w-0 rounded-card bg-surface p-4 sm:p-5 ${className}`} {...rest} />
  );
}

export function CardHeader({
  title,
  subtitle,
  actions,
}: {
  title: ReactNode;
  subtitle?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div className="min-w-0">
        <h2 className="text-[15px] leading-snug font-semibold tracking-[-0.01em] text-fg">
          {title}
        </h2>
        {subtitle && <p className="mt-0.5 text-[13px] text-fg-secondary">{subtitle}</p>}
      </div>
      {actions}
    </div>
  );
}

const STATUS: Record<ScoutStatus, { label: string; badge: string; dot: string }> = {
  online: { label: "Online", badge: "bg-success/15 text-success-fg", dot: "bg-success" },
  warning: { label: "Warnung", badge: "bg-warning/15 text-warning-fg", dot: "bg-warning" },
  critical: { label: "Kritisch", badge: "bg-danger/15 text-danger-fg", dot: "bg-danger" },
  offline: { label: "Offline", badge: "bg-surface-raised text-fg-muted", dot: "bg-fg-muted" },
};

export function statusLabel(status: ScoutStatus): string {
  return STATUS[status].label;
}

export function StatusDot({ status }: { status: ScoutStatus }) {
  return (
    <span
      className={`inline-block size-2 shrink-0 rounded-full ${STATUS[status].dot}`}
      aria-hidden="true"
    />
  );
}

export function StatusBadge({ status }: { status: ScoutStatus }) {
  const s = STATUS[status];
  return (
    <span
      className={`inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-xs font-medium ${s.badge}`}
    >
      <span className={`size-1.5 rounded-full ${s.dot}`} aria-hidden="true" />
      {s.label}
    </span>
  );
}

const BAR_FILL: Record<Level, string> = {
  ok: "bg-fg-secondary",
  warning: "bg-warning",
  critical: "bg-danger",
};

const BAR_TEXT: Record<Level, string> = {
  ok: "text-fg-secondary",
  warning: "text-warning-fg",
  critical: "text-danger-fg",
};

/** Nutzungsbalken mit Farbe je Schwellenwert. `value` = null zeigt „keine Daten“. */
export function UsageBar({
  value,
  thresholds,
  label,
}: {
  value: number | null;
  thresholds: readonly [number, number];
  label: string;
}) {
  const lvl = value == null ? "ok" : level(value, thresholds);
  return (
    <div className="flex items-center gap-2.5" title={`${label}: ${formatPct(value, true)}`}>
      <div
        className="h-1.5 min-w-10 flex-1 overflow-hidden rounded-full bg-surface-raised"
        role="meter"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={value ?? undefined}
      >
        {value != null && (
          <div
            className={`h-full rounded-full ${BAR_FILL[lvl]}`}
            style={{ width: `${Math.min(100, Math.max(2, value))}%` }}
          />
        )}
      </div>
      <span
        className={`w-10 shrink-0 text-right font-mono text-xs tabular-nums ${value == null ? "text-fg-muted" : BAR_TEXT[lvl]}`}
      >
        {formatPct(value)}
      </span>
    </div>
  );
}

export interface SegmentOption<T extends string> {
  value: T;
  label: ReactNode;
  /** Zugänglicher Name, falls `label` nur ein Icon ist */
  ariaLabel?: string;
}

export function Segmented<T extends string>({
  options,
  value,
  onChange,
  label,
}: {
  options: SegmentOption<T>[];
  value: T;
  onChange: (value: T) => void;
  label: string;
}) {
  return (
    <div
      role="radiogroup"
      aria-label={label}
      className="inline-flex shrink-0 items-center rounded-full bg-surface-raised p-[3px]"
    >
      {options.map((o) => {
        const active = o.value === value;
        return (
          <button
            key={o.value}
            type="button"
            role="radio"
            aria-checked={active}
            aria-label={o.ariaLabel}
            title={o.ariaLabel}
            onClick={() => onChange(o.value)}
            className={`inline-flex h-7 min-w-7 items-center justify-center gap-1.5 rounded-full px-2.5 text-[13px] font-medium transition-colors duration-150 ${
              active ? "bg-primary text-on-primary" : "text-fg-secondary hover:text-fg"
            }`}
          >
            {o.label}
          </button>
        );
      })}
    </div>
  );
}

export function Chip({
  active,
  onClick,
  children,
  count,
}: {
  active: boolean;
  onClick: () => void;
  children: ReactNode;
  count?: number;
}) {
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      className={`inline-flex h-8 shrink-0 items-center gap-2 rounded-full border px-3 text-[13px] font-medium transition-colors duration-150 ${
        active
          ? "border-transparent bg-surface-raised text-fg"
          : "border-border-strong text-fg-secondary hover:bg-surface-hover hover:text-fg"
      }`}
    >
      {children}
      {count != null && (
        <span className="font-mono text-xs text-fg-muted tabular-nums">{count}</span>
      )}
    </button>
  );
}
