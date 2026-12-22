import { useMemo, useState, type ReactNode } from "react";

import type { ApiUser } from "../data/api";
import type { Mode } from "../data/basecamp";
import { useCurrentFleet } from "../data/fleetContext";
import { DEMO_USER } from "../data/mockSettings";
import { closePopovers, ShellContext, type SettingsSection } from "../shell";
import { AddScoutDialog } from "./AddScoutDialog";
import { AlertBox } from "./AlertBox";
import { ProfileMenu } from "./ProfileMenu";
import { SettingsDialog } from "./SettingsDialog";
import { Sidebar, TopBar } from "./Sidebar";

const COLLAPSED_KEY = "fy-sidebar-collapsed";

function readCollapsed(): boolean {
  try {
    return localStorage.getItem(COLLAPSED_KEY) === "1";
  } catch {
    // Speicher nicht verfügbar (z. B. privater Modus)
    return false;
  }
}

interface Props {
  mode: Mode;
  /** Angemeldetes Konto; null im Demo-Modus */
  user: ApiUser | null;
  onSignOut: () => Promise<void>;
  children: ReactNode;
}

/** Rahmen der App: Seitenleiste, Popover und die Dialoge, die von überall aufgehen. */
export function AppShell({ mode, user, onSignOut, children }: Props) {
  const fleet = useCurrentFleet();
  const [collapsed, setCollapsedState] = useState(readCollapsed);
  const [settings, setSettings] = useState<SettingsSection | null>(null);
  const [adding, setAdding] = useState(false);
  const demo = mode.kind === "demo";
  const userName = user?.name ?? DEMO_USER.name;

  function setCollapsed(next: boolean) {
    setCollapsedState(next);
    try {
      localStorage.setItem(COLLAPSED_KEY, next ? "1" : "0");
    } catch {
      // ignorieren
    }
  }

  const shell = useMemo(
    () => ({
      openSettings: (section: SettingsSection = "account") => {
        closePopovers();
        setSettings(section);
      },
      openAddScout: () => {
        closePopovers();
        setAdding(true);
      },
    }),
    [],
  );

  return (
    <ShellContext.Provider value={shell}>
      <Sidebar collapsed={collapsed} onCollapse={() => setCollapsed(true)} userName={userName} />
      <div className={`min-h-dvh pb-8 ${collapsed ? "" : "lg:pl-[272px]"}`}>
        <TopBar collapsed={collapsed} onExpand={() => setCollapsed(false)} />
        <div className="mx-auto max-w-[1440px] px-4 pt-5 sm:px-6 sm:pt-6 lg:px-8">
          {/* Die Breite hängt von der Seitenleiste ab: Inhalte umbrechen per Container-Query. */}
          <main className="@container flex flex-col gap-3 sm:gap-4">{children}</main>
        </div>
      </div>

      <ProfileMenu userName={userName} demo={demo} onSignOut={onSignOut} />
      <AlertBox demo={demo} collapsed={collapsed} />
      <SettingsDialog
        mode={mode}
        userName={userName}
        section={settings}
        onSectionChange={setSettings}
        onClose={() => setSettings(null)}
        onSignOut={onSignOut}
      />
      <AddScoutDialog
        open={adding}
        onClose={() => setAdding(false)}
        demo={demo}
        onChanged={fleet.refresh}
      />
    </ShellContext.Provider>
  );
}
