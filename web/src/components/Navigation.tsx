import {
  Bell,
  LayoutGrid,
  Monitor,
  Moon,
  Server,
  Settings,
  Sun,
  type LucideIcon,
} from "lucide-react";

import { useTheme, type ThemePreference } from "../theme";
import { Segmented } from "./ui";

interface NavItem {
  id: string;
  label: string;
  icon: LucideIcon;
  enabled: boolean;
}

const NAV: NavItem[] = [
  { id: "overview", label: "Übersicht", icon: LayoutGrid, enabled: true },
  { id: "scouts", label: "Scouts", icon: Server, enabled: false },
  { id: "alerts", label: "Alarme", icon: Bell, enabled: false },
  { id: "settings", label: "Einstellungen", icon: Settings, enabled: false },
];

const ACTIVE = "overview";

function Logo() {
  return (
    <div className="flex items-center gap-2.5">
      <span className="grid size-8 place-items-center rounded-[10px] bg-primary text-on-primary">
        <svg viewBox="0 0 64 64" className="size-5" aria-hidden="true">
          <path
            d="M10 36h10l6-14 10 24 6-14h12"
            fill="none"
            stroke="currentColor"
            strokeWidth="6"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      </span>
      <span className="text-[15px] font-semibold tracking-[-0.01em]">FyMonitoring</span>
    </div>
  );
}

export function ThemeSwitch() {
  const { preference, setPreference } = useTheme();
  return (
    <Segmented<ThemePreference>
      label="Farbschema"
      value={preference}
      onChange={setPreference}
      options={[
        { value: "auto", label: <Monitor className="size-4" />, ariaLabel: "Automatisch" },
        { value: "light", label: <Sun className="size-4" />, ariaLabel: "Hell" },
        { value: "dark", label: <Moon className="size-4" />, ariaLabel: "Dunkel" },
      ]}
    />
  );
}

export function TopNav() {
  return (
    <header className="sticky top-0 z-20 border-b border-border bg-bg/85 backdrop-blur-md">
      <div className="mx-auto flex h-15 max-w-[1440px] items-center justify-between gap-4 px-4 sm:px-6 lg:px-8">
        <Logo />
        <nav aria-label="Hauptnavigation" className="hidden items-center gap-1 md:flex">
          {NAV.map((item) => (
            <button
              key={item.id}
              type="button"
              disabled={!item.enabled}
              aria-current={item.id === ACTIVE ? "page" : undefined}
              title={item.enabled ? undefined : "Noch nicht umgesetzt"}
              className={`h-9 rounded-full px-4 text-sm font-medium transition-colors duration-150 disabled:cursor-not-allowed disabled:opacity-50 ${
                item.id === ACTIVE
                  ? "bg-surface-raised text-fg"
                  : "text-fg-secondary enabled:hover:bg-surface-hover enabled:hover:text-fg"
              }`}
            >
              {item.label}
            </button>
          ))}
        </nav>
        <ThemeSwitch />
      </div>
    </header>
  );
}

/** Schwebende Tab-Leiste für kleine Bildschirme (DESIGN.md 5, Navigation). */
export function BottomNav() {
  return (
    <nav
      aria-label="Hauptnavigation"
      className="fixed inset-x-3 bottom-[calc(12px+env(safe-area-inset-bottom))] z-20 flex justify-around rounded-[20px] border border-border bg-surface/95 p-1.5 backdrop-blur-md md:hidden"
    >
      {NAV.map(({ id, label, icon: Icon, enabled }) => {
        const active = id === ACTIVE;
        return (
          <button
            key={id}
            type="button"
            disabled={!enabled}
            aria-current={active ? "page" : undefined}
            className={`flex min-h-11 flex-1 flex-col items-center justify-center gap-0.5 rounded-[14px] text-[11px] font-medium disabled:opacity-50 ${
              active ? "bg-surface-raised text-fg" : "text-fg-muted"
            }`}
          >
            <Icon className="size-[18px]" strokeWidth={1.75} aria-hidden="true" />
            {label}
          </button>
        );
      })}
    </nav>
  );
}
