import { ChevronDown, Search, X } from "lucide-react";
import { useId, type ComponentPropsWithoutRef, type ReactNode } from "react";

/** Auswahlfeld im Stil von `TextField`; `compact` = Pill mit 36 px für Filterleisten. */
export function SelectField({
  label,
  hint,
  error,
  compact = false,
  className = "",
  children,
  ...rest
}: ComponentPropsWithoutRef<"select"> & {
  label: ReactNode;
  hint?: ReactNode;
  error?: string;
  compact?: boolean;
}) {
  const id = useId();
  const describedBy = hint || error ? `${id}-hint` : undefined;
  return (
    <div className={`flex min-w-0 flex-col gap-1.5 ${className}`}>
      <label htmlFor={id} className={compact ? "sr-only" : "text-[13px] font-medium text-fg"}>
        {label}
      </label>
      <div className="relative">
        <select
          id={id}
          aria-invalid={error ? true : undefined}
          aria-describedby={describedBy}
          className={`w-full min-w-0 appearance-none border bg-surface-sunken pr-9 text-sm text-fg focus:outline-none focus-visible:border-border-strong disabled:opacity-60 ${
            compact ? "h-9 rounded-full pl-3.5" : "h-10 rounded-xl pl-3"
          } ${error ? "border-danger" : "border-border"}`}
          {...rest}
        >
          {children}
        </select>
        <ChevronDown
          className="pointer-events-none absolute top-1/2 right-3 size-4 -translate-y-1/2 text-fg-muted"
          aria-hidden="true"
        />
      </div>
      {(error || hint) && (
        <p id={describedBy} className={`text-xs ${error ? "text-danger-fg" : "text-fg-secondary"}`}>
          {error ?? hint}
        </p>
      )}
    </div>
  );
}

/** Schalter ohne eigene Beschriftung (in Listen); sieht aus wie `Switch`. */
export function Toggle({
  checked,
  onChange,
  label,
  disabled = false,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  /** Zugänglicher Name */
  label: string;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`relative h-6 w-10 shrink-0 rounded-full transition-colors duration-150 disabled:opacity-50 ${
        checked ? "bg-primary" : "bg-border-strong"
      }`}
    >
      <span
        className={`absolute top-0.5 left-0.5 size-5 rounded-full transition-transform duration-150 ${
          checked ? "translate-x-4 bg-on-primary" : "bg-fg-secondary"
        }`}
      />
    </button>
  );
}

/** Beschriftete Gruppe für ein Segment-Control in Formularen */
export function FieldGroup({
  label,
  hint,
  children,
}: {
  label: ReactNode;
  hint?: ReactNode;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <div role="group" aria-labelledby={id} className="flex min-w-0 flex-col gap-1.5">
      <span id={id} className="text-[13px] font-medium text-fg">
        {label}
      </span>
      {children}
      {hint && <p className="text-xs text-fg-secondary">{hint}</p>}
    </div>
  );
}

/** Suche in der Seitenleiste */
export function SearchField({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  return (
    <label className="relative flex h-9 w-full min-w-0 items-center">
      <Search
        className="pointer-events-none absolute left-3 size-4 text-fg-muted"
        aria-hidden="true"
      />
      <input
        type="search"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder="Suchen"
        aria-label="Scouts durchsuchen (Name, Host oder Tag)"
        className="h-full w-full rounded-full border border-border bg-surface-sunken pr-9 pl-9 text-sm text-fg placeholder:text-fg-muted focus:border-border-strong focus:outline-none [&::-webkit-search-cancel-button]:hidden"
      />
      {value && (
        <button
          type="button"
          onClick={() => onChange("")}
          aria-label="Suche leeren"
          className="absolute right-2 grid size-6 place-items-center rounded-full text-fg-muted hover:bg-surface-hover hover:text-fg"
        >
          <X className="size-3.5" />
        </button>
      )}
    </label>
  );
}
