import { KeyRound, LogOut } from "lucide-react";
import { useState, type ReactNode } from "react";

import { closePopovers, PROFILE_ID } from "../shell";
import { ChangePasswordDialog } from "./AccountDialogs";
import { ThemeSwitch } from "./Sidebar";

interface Props {
  userName: string;
  demo: boolean;
  onSignOut: () => Promise<void>;
}

/** Profil-Popover über dem Profil-Icon der Seitenleiste: Konto, Farbschema, Abmelden. */
export function ProfileMenu({ userName, demo, onSignOut }: Props) {
  const [passwordOpen, setPasswordOpen] = useState(false);
  const [signingOut, setSigningOut] = useState(false);

  async function signOut() {
    setSigningOut(true);
    try {
      await onSignOut();
    } finally {
      setSigningOut(false);
    }
  }

  return (
    <>
      <div
        id={PROFILE_ID}
        popover="auto"
        role="dialog"
        aria-label="Profil"
        className="fixed inset-auto bottom-[calc(60px+env(safe-area-inset-bottom))] left-2.5 m-0 w-[272px] rounded-tile border border-border bg-surface p-1.5 text-fg shadow-[var(--overlay-shadow)]"
      >
        <div className="flex items-center gap-3 px-2.5 py-2">
          <span
            className="grid size-9 shrink-0 place-items-center rounded-full bg-surface-raised text-sm font-semibold"
            aria-hidden="true"
          >
            {[...userName][0]?.toUpperCase() ?? "?"}
          </span>
          <div className="min-w-0">
            <p className="truncate text-sm font-medium">{userName}</p>
            <p className="text-xs text-fg-secondary">{demo ? "Demo-Modus" : "Angemeldet"}</p>
          </div>
        </div>
        <div className="my-1 h-px bg-border" />
        <div className="flex h-11 items-center justify-between gap-3 pr-1.5 pl-3">
          <span className="text-sm">Farbschema</span>
          <ThemeSwitch />
        </div>
        <div className="my-1 h-px bg-border" />
        <MenuItem
          icon={KeyRound}
          onClick={() => {
            closePopovers();
            setPasswordOpen(true);
          }}
        >
          Passwort ändern
        </MenuItem>
        {!demo && (
          <MenuItem icon={LogOut} disabled={signingOut} onClick={signOut}>
            Abmelden
          </MenuItem>
        )}
      </div>
      <ChangePasswordDialog
        userName={userName}
        open={passwordOpen}
        onClose={() => setPasswordOpen(false)}
        demo={demo}
      />
    </>
  );
}

function MenuItem({
  icon: Icon,
  onClick,
  disabled,
  children,
}: {
  icon: typeof LogOut;
  onClick: () => void;
  disabled?: boolean;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      className="flex h-10 w-full items-center gap-2.5 rounded-xl px-3 text-left text-sm text-fg hover:bg-surface-hover disabled:opacity-50"
    >
      <Icon className="size-4 text-fg-secondary" strokeWidth={1.75} aria-hidden="true" />
      {children}
    </button>
  );
}
