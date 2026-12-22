import { Check, CloudOff, Copy, type LucideIcon } from "lucide-react";
import {
  useEffect,
  useId,
  useRef,
  useState,
  type ComponentPropsWithoutRef,
  type ReactNode,
} from "react";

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

/** Kleinste Nutzungsanzeige (Seitenleiste): Beschriftung und Wert über einem dünnen Balken */
export function MiniMeter({
  label,
  title = label,
  value,
  thresholds,
}: {
  label: string;
  title?: string;
  value: number | null;
  thresholds: readonly [number, number];
}) {
  const lvl = value == null ? "ok" : level(value, thresholds);
  return (
    <div className="min-w-0" title={`${title}: ${formatPct(value, true)}`}>
      <div className="flex items-baseline justify-between gap-1 text-[11px] text-fg-secondary">
        <span>{label}</span>
        <span className={`font-mono whitespace-nowrap tabular-nums ${BAR_TEXT[lvl]}`}>
          {formatPct(value)}
        </span>
      </div>
      {/* Halbtransparent, damit die Schiene auch auf der ausgewählten Karte sichtbar bleibt */}
      <div className="mt-1 h-1 overflow-hidden rounded-full bg-fg/10" aria-hidden="true">
        {value != null && (
          <div
            className={`h-full rounded-full ${BAR_FILL[lvl]}`}
            style={{ width: `${Math.min(100, Math.max(2, value))}%` }}
          />
        )}
      </div>
    </div>
  );
}

export interface SegmentOption<T extends string> {
  value: T;
  label: ReactNode;
  /** Kürzere Beschriftung unterhalb der Tablet-Breite, z. B. „7T“ statt „7 Tage“ */
  compactLabel?: ReactNode;
  /** Zugänglicher Name, falls `label` nur ein Icon ist oder abgekürzt wird */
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
            {o.compactLabel == null ? (
              o.label
            ) : (
              <>
                <span className="sm:hidden">{o.compactLabel}</span>
                <span className="hidden sm:inline">{o.label}</span>
              </>
            )}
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

type ButtonVariant = "primary" | "secondary" | "ghost" | "danger" | "danger-ghost";

const BUTTON_VARIANT: Record<ButtonVariant, string> = {
  primary: "bg-primary text-on-primary hover:opacity-90",
  secondary: "bg-surface-raised text-fg hover:bg-surface-hover",
  ghost: "text-fg-secondary hover:bg-surface-hover hover:text-fg",
  danger: "bg-danger text-white hover:opacity-90",
  "danger-ghost": "text-danger-fg hover:bg-danger/10",
};

/** Pill-Button nach DESIGN.md 5; `compact` = 36 px, sonst 40 px. */
export function Button({
  variant = "secondary",
  compact = false,
  className = "",
  type = "button",
  ...rest
}: ComponentPropsWithoutRef<"button"> & { variant?: ButtonVariant; compact?: boolean }) {
  return (
    <button
      type={type}
      className={`inline-flex shrink-0 items-center justify-center gap-2 rounded-full text-sm font-medium whitespace-nowrap transition-[background-color,opacity,transform] duration-150 active:scale-[0.98] disabled:pointer-events-none disabled:opacity-50 ${
        compact ? "h-9 px-3.5" : "h-10 px-4"
      } ${BUTTON_VARIANT[variant]} ${className}`}
      {...rest}
    />
  );
}

export function Switch({
  checked,
  onChange,
  label,
  description,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: ReactNode;
  description?: ReactNode;
}) {
  return (
    <label className="flex cursor-pointer items-start justify-between gap-4">
      <span className="min-w-0">
        <span className="block text-sm font-medium text-fg">{label}</span>
        {description && (
          <span className="mt-0.5 block text-[13px] text-fg-secondary">{description}</span>
        )}
      </span>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        onClick={() => onChange(!checked)}
        className={`relative mt-0.5 h-6 w-10 shrink-0 rounded-full transition-colors duration-150 ${
          checked ? "bg-primary" : "bg-border-strong"
        }`}
      >
        <span
          className={`absolute top-0.5 left-0.5 size-5 rounded-full transition-transform duration-150 ${
            checked ? "translate-x-4 bg-on-primary" : "bg-fg-secondary"
          }`}
        />
      </button>
    </label>
  );
}

/** Beschriftetes Textfeld; `hint` steht darunter, `error` ersetzt ihn. */
export function TextField({
  label,
  hint,
  error,
  className = "",
  ...rest
}: ComponentPropsWithoutRef<"input"> & { label: ReactNode; hint?: ReactNode; error?: string }) {
  const id = useId();
  const describedBy = hint || error ? `${id}-hint` : undefined;
  return (
    <div className={`flex min-w-0 flex-col gap-1.5 ${className}`}>
      <label htmlFor={id} className="text-[13px] font-medium text-fg">
        {label}
      </label>
      <input
        id={id}
        aria-invalid={error ? true : undefined}
        aria-describedby={describedBy}
        className={`h-10 w-full min-w-0 rounded-xl border bg-surface-sunken px-3 text-sm text-fg placeholder:text-fg-muted focus:outline-none focus-visible:border-border-strong ${
          error ? "border-danger" : "border-border"
        }`}
        {...rest}
      />
      {(error || hint) && (
        <p id={describedBy} className={`text-xs ${error ? "text-danger-fg" : "text-fg-secondary"}`}>
          {error ?? hint}
        </p>
      )}
    </div>
  );
}

const NOTICE_TONE = {
  info: { box: "bg-surface-raised text-fg-secondary", icon: "text-fg-secondary" },
  warning: { box: "bg-warning/12 text-fg", icon: "text-warning-fg" },
  danger: { box: "bg-danger/10 text-danger-fg", icon: "text-danger-fg" },
} as const;

/** Hinweisbox (DESIGN.md 5, Formulare) */

export function Notice({
  tone,
  icon: Icon,
  children,
}: {
  tone: keyof typeof NOTICE_TONE;
  icon?: LucideIcon;
  children: ReactNode;
}) {
  return (
    <div className={`flex gap-2.5 rounded-xl px-3.5 py-3 text-[13px] ${NOTICE_TONE[tone].box}`}>
      {Icon && (
        <Icon className={`mt-px size-4 shrink-0 ${NOTICE_TONE[tone].icon}`} aria-hidden="true" />
      )}
      <div className="min-w-0">{children}</div>
    </div>
  );
}

/** Befehl zum Kopieren; ohne HTTPS wird der Text stattdessen markiert. */
export function CommandBlock({
  command,
  copyLabel = "Befehl kopieren",
}: {
  command: string;
  /** Zugänglicher Name des Kopier-Buttons */
  copyLabel?: string;
}) {
  const codeRef = useRef<HTMLElement>(null);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    if (!copied) return;
    const t = window.setTimeout(() => setCopied(false), 2000);
    return () => window.clearTimeout(t);
  }, [copied]);

  async function copy() {
    try {
      await navigator.clipboard.writeText(command);
      setCopied(true);
    } catch {
      // Ohne HTTPS gibt es keine Clipboard-API: Text markieren, damit Strg+C reicht.
      const code = codeRef.current;
      if (!code) return;
      window.getSelection()?.selectAllChildren(code);
      if (document.execCommand("copy")) setCopied(true);
    }
  }

  return (
    <div className="relative rounded-xl border border-border bg-surface-sunken">
      <code
        ref={codeRef}
        className="block py-3 pr-12 pl-3.5 font-mono text-xs leading-relaxed [overflow-wrap:anywhere] text-fg"
      >
        {command}
      </code>
      <button
        type="button"
        onClick={copy}
        aria-label={copied ? "Kopiert" : copyLabel}
        title={copied ? "Kopiert" : "Kopieren"}
        className="absolute top-2 right-2 grid size-8 place-items-center rounded-full text-fg-muted hover:bg-surface-hover hover:text-fg"
      >
        {copied ? (
          <Check className="size-4 text-success-fg" aria-hidden="true" />
        ) : (
          <Copy className="size-4" aria-hidden="true" />
        )}
      </button>
    </div>
  );
}

/** Basecamp antwortet nicht mehr; die Seite zeigt den zuletzt geladenen Stand. */
export function UnreachableBanner({ error }: { error: string }) {
  return (
    <p
      role="status"
      className="flex items-start gap-2 rounded-tile bg-danger/10 px-4 py-3 text-sm text-danger-fg"
    >
      <CloudOff className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <span>
        Basecamp nicht erreichbar, angezeigt wird der letzte Stand.{" "}
        <span className="font-mono text-xs">{error}</span>
      </span>
    </p>
  );
}
