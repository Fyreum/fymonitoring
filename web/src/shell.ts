// Was Seiten und Seitenleiste vom Rahmen der App brauchen: Einstellungen und „Scout hinzufügen“
// öffnen (Dialoge, keine Routen) sowie die IDs der Popover, die sich per `popoverTarget` von
// überall öffnen lassen.

import { createContext, useContext } from "react";

export type SettingsSection =
  "account" | "sessions" | "accounts" | "rules" | "channels" | "history" | "basecamp";

interface Shell {
  openSettings: (section?: SettingsSection) => void;
  openAddScout: () => void;
}

export const ShellContext = createContext<Shell>({
  openSettings: () => {},
  openAddScout: () => {},
});

export function useShell(): Shell {
  return useContext(ShellContext);
}

/** Unterhalb von `lg` ist die Seitenleiste selbst ein Popover (Schublade). */
export const SIDEBAR_ID = "sidebar";
export const PROFILE_ID = "profile-menu";
export const ALERT_BOX_ID = "alert-box";

/** Schließt Schublade, Profil und Alertbox, z. B. bevor ein Dialog aufgeht. */
export function closePopovers() {
  for (const id of [PROFILE_ID, ALERT_BOX_ID, SIDEBAR_ID]) {
    const el = document.getElementById(id);
    if (el?.matches(":popover-open")) el.hidePopover();
  }
}
