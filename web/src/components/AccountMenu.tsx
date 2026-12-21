import { KeyRound, LogOut, Settings } from "lucide-react";
import { useId, useRef, useState, type ReactNode } from "react";

import type { ApiUser } from "../data/api";
import { navigate, paths } from "../router";
import { ChangePasswordDialog } from "./AccountDialogs";

interface Props {
  user: ApiUser;
  onSignOut: () => Promise<void>;
}

/**
 * Kontomenü oben rechts: Initiale als Button, das Menü als natives Popover (schließt bei Klick
 * daneben und mit Escape). Positioniert wird es beim Öffnen unter dem Button.
 */
export function AccountMenu({ user, onSignOut }: Props) {
  const menuId = useId();
  const buttonRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const [passwordOpen, setPasswordOpen] = useState(false);
  const [signingOut, setSigningOut] = useState(false);

  function place() {
    const button = buttonRef.current;
    const menu = menuRef.current;
    if (!button || !menu) return;
    const rect = button.getBoundingClientRect();
    menu.style.top = `${rect.bottom + 8}px`;
    menu.style.right = `${Math.max(12, document.documentElement.clientWidth - rect.right)}px`;
  }

  function choose(action: () => void) {
    menuRef.current?.hidePopover();
    action();
  }

  async function signOut() {
    setSigningOut(true);
    try {
      await onSignOut();
    } finally {
      setSigningOut(false);
    }
  }

  const initial = [...user.name][0]?.toUpperCase() ?? "?";

  return (
    <>
      <button
        ref={buttonRef}
        type="button"
        popoverTarget={menuId}
        onClick={place}
        aria-label={`Konto: ${user.name}`}
        title={user.name}
        className="grid size-9 shrink-0 place-items-center rounded-full bg-surface-raised text-sm font-semibold text-fg transition-colors duration-150 hover:bg-surface-hover"
      >
        {initial}
      </button>
      <div
        ref={menuRef}
        id={menuId}
        popover="auto"
        className="fixed inset-auto m-0 w-64 rounded-tile border border-border bg-surface p-1.5 text-fg shadow-[var(--overlay-shadow)]"
      >
        <div className="px-3 pt-2 pb-2.5">
          <p className="text-xs text-fg-muted">Angemeldet als</p>
          <p className="truncate text-sm font-medium">{user.name}</p>
        </div>
        <div className="my-1 h-px bg-border" />
        <MenuItem icon={Settings} onClick={() => choose(() => navigate(paths.settings()))}>
          Einstellungen
        </MenuItem>
        <MenuItem icon={KeyRound} onClick={() => choose(() => setPasswordOpen(true))}>
          Passwort ändern
        </MenuItem>
        <MenuItem icon={LogOut} disabled={signingOut} onClick={() => choose(signOut)}>
          Abmelden
        </MenuItem>
      </div>
      <ChangePasswordDialog
        userName={user.name}
        open={passwordOpen}
        onClose={() => setPasswordOpen(false)}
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
