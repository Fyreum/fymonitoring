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
import type { ReactNode } from "react";

import { Link, paths, useRoute, type Route } from "../router";
import { useTheme, type ThemePreference } from "../theme";
import { AlertCountBadge } from "./AlertParts";
import { Segmented } from "./ui";

interface NavItem {
  id: string;
  label: string;
  icon: LucideIcon;
  /** Ziel; ohne Ziel ist der Eintrag noch nicht umgesetzt und deaktiviert. */
  to?: string;
  /** Seiten, auf denen der Eintrag als aktiv gilt */
  pages?: Route["page"][];
}

/** Scout-Detailseiten gehören zu „Scouts“ – ihre URL liegt unter /scouts/. */
const NAV: NavItem[] = [
  {
    id: "overview",
    label: "Übersicht",
    icon: LayoutGrid,
    to: paths.overview(),
    pages: ["overview"],
  },
  { id: "scouts", label: "Scouts", icon: Server, to: paths.scouts(), pages: ["scouts", "scout"] },
  { id: "alerts", label: "Alarme", icon: Bell, to: paths.alerts(), pages: ["alerts"] },
  {
    id: "settings",
    label: "Einstellungen",
    icon: Settings,
    to: paths.settings(),
    pages: ["settings"],
  },
];

function isActive(item: NavItem, route: Route): boolean {
  return item.pages?.includes(route.page) ?? false;
}

/** Eintrag als Link oder, solange nicht umgesetzt, als deaktivierter Button */
function NavEntry({
  item,
  className,
  children,
}: {
  item: NavItem;
  className: string;
  children: ReactNode;
}) {
  const route = useRoute();
  if (!item.to) {
    return (
      <button type="button" disabled title="Noch nicht umgesetzt" className={className}>
        {children}
      </button>
    );
  }
  // Auch auf Unterseiten (Scout-Details) aktiv, aber nur auf der Seite selbst „page“.
  const current = isActive(item, route) ? (route.page === "scout" ? "true" : "page") : undefined;
  return (
    <Link to={item.to} aria-current={current} className={className}>
      {children}
    </Link>
  );
}

/** Logo-Kachel und Wortmarke, ohne Link (z. B. auf der Anmeldeseite) */
export function LogoMark() {
  return (
    <span className="flex items-center gap-2.5">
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
    </span>
  );
}

function Logo() {
  return (
    <Link to={paths.overview()} aria-label="FyMonitoring – Übersicht" className="rounded-[10px]">
      <LogoMark />
    </Link>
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

/** `account`: Kontomenü rechts neben dem Farbschema (nur mit Anmeldung) */
export function TopNav({ account }: { account?: ReactNode }) {
  const route = useRoute();
  return (
    <header className="sticky top-0 z-20 border-b border-border bg-bg/85 backdrop-blur-md">
      <div className="mx-auto flex h-15 max-w-[1440px] items-center justify-between gap-4 px-4 sm:px-6 lg:px-8">
        <Logo />
        <nav aria-label="Hauptnavigation" className="hidden items-center gap-1 md:flex">
          {NAV.map((item) => (
            <NavEntry
              key={item.id}
              item={item}
              className={`inline-flex h-9 items-center rounded-full px-4 text-sm font-medium transition-colors duration-150 disabled:cursor-not-allowed disabled:opacity-50 ${
                isActive(item, route)
                  ? "bg-surface-raised text-fg"
                  : "text-fg-secondary not-disabled:hover:bg-surface-hover not-disabled:hover:text-fg"
              }`}
            >
              {item.label}
              {item.id === "alerts" && <AlertCountBadge />}
            </NavEntry>
          ))}
        </nav>
        <div className="flex items-center gap-2">
          <ThemeSwitch />
          {account}
        </div>
      </div>
    </header>
  );
}

/** Schwebende Tab-Leiste für kleine Bildschirme (DESIGN.md 5, Navigation). */
export function BottomNav() {
  const route = useRoute();
  return (
    <nav
      aria-label="Hauptnavigation"
      className="fixed inset-x-3 bottom-[calc(12px+env(safe-area-inset-bottom))] z-20 flex justify-around rounded-[20px] border border-border bg-surface/95 p-1.5 backdrop-blur-md md:hidden"
    >
      {NAV.map((item) => {
        const { id, label, icon: Icon } = item;
        return (
          <NavEntry
            key={id}
            item={item}
            className={`relative flex min-h-11 flex-1 flex-col items-center justify-center gap-0.5 rounded-[14px] text-[11px] font-medium disabled:opacity-50 ${
              isActive(item, route) ? "bg-surface-raised text-fg" : "text-fg-muted"
            }`}
          >
            <Icon className="size-[18px]" strokeWidth={1.75} aria-hidden="true" />
            {id === "alerts" && <AlertCountBadge corner />}
            {label}
          </NavEntry>
        );
      })}
    </nav>
  );
}
