import { AlertTriangle, CircleCheck, KeyRound, LoaderCircle, LogOut } from "lucide-react";
import { useId, useRef, useState, type FormEvent, type ReactNode } from "react";

import { api, ApiError, type ApiUser } from "../data/api";
import { errorText, MIN_PASSWORD_CHARS } from "../data/validation";
import { Dialog, DialogBody, DialogFooter } from "./Dialog";
import { Button, Notice, TextField } from "./ui";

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
        <MenuItem icon={KeyRound} onClick={() => choose(() => setPasswordOpen(true))}>
          Passwort ändern
        </MenuItem>
        <MenuItem icon={LogOut} disabled={signingOut} onClick={() => choose(signOut)}>
          Abmelden
        </MenuItem>
      </div>
      <ChangePasswordDialog
        user={user}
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

function ChangePasswordDialog({
  user,
  open,
  onClose,
}: {
  user: ApiUser;
  open: boolean;
  onClose: () => void;
}) {
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title="Passwort ändern"
      description="Andere Geräte und Browser werden dabei abgemeldet."
    >
      <ChangePasswordForm user={user} onClose={onClose} />
    </Dialog>
  );
}

type PasswordErrors = Partial<Record<"current" | "next" | "repeat" | "form", string>>;

function ChangePasswordForm({ user, onClose }: { user: ApiUser; onClose: () => void }) {
  const formId = useId();
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [repeat, setRepeat] = useState("");
  const [errors, setErrors] = useState<PasswordErrors>({});
  const [saving, setSaving] = useState(false);
  const [done, setDone] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    const found: PasswordErrors = {};
    if (!current) found.current = "Bitte das aktuelle Passwort eingeben.";
    if ([...next].length < MIN_PASSWORD_CHARS) {
      found.next = `Mindestens ${MIN_PASSWORD_CHARS} Zeichen.`;
    } else if (next === current) {
      found.next = "Das neue Passwort muss sich vom aktuellen unterscheiden.";
    } else if (repeat !== next) {
      found.repeat = "Die Passwörter stimmen nicht überein.";
    }
    setErrors(found);
    if (Object.keys(found).length > 0) return;

    setSaving(true);
    try {
      await api.changePassword(current, next);
      setDone(true);
    } catch (err) {
      const message = errorText(err);
      if (err instanceof ApiError && err.status === 403) setErrors({ current: message });
      else if (err instanceof ApiError && err.status === 400) setErrors({ next: message });
      else setErrors({ form: message });
    } finally {
      setSaving(false);
    }
  }

  if (done) {
    return (
      <>
        <DialogBody>
          <Notice tone="info" icon={CircleCheck}>
            Passwort geändert. Alle anderen Sitzungen dieses Kontos wurden beendet.
          </Notice>
        </DialogBody>
        <DialogFooter>
          <Button variant="primary" onClick={onClose} autoFocus>
            Fertig
          </Button>
        </DialogFooter>
      </>
    );
  }

  return (
    <>
      <DialogBody>
        <form id={formId} onSubmit={submit} noValidate className="flex flex-col gap-4">
          {/* Damit Passwort-Manager das neue Passwort dem richtigen Konto zuordnen */}
          <input
            type="text"
            name="username"
            autoComplete="username"
            value={user.name}
            readOnly
            hidden
          />
          <TextField
            label="Aktuelles Passwort"
            type="password"
            autoComplete="current-password"
            value={current}
            onChange={(e) => setCurrent(e.target.value)}
            error={errors.current}
          />
          <TextField
            label="Neues Passwort"
            type="password"
            autoComplete="new-password"
            value={next}
            onChange={(e) => setNext(e.target.value)}
            error={errors.next}
            hint={`Mindestens ${MIN_PASSWORD_CHARS} Zeichen.`}
          />
          <TextField
            label="Neues Passwort wiederholen"
            type="password"
            autoComplete="new-password"
            value={repeat}
            onChange={(e) => setRepeat(e.target.value)}
            error={errors.repeat}
          />
          {errors.form && (
            <Notice tone="danger" icon={AlertTriangle}>
              {errors.form}
            </Notice>
          )}
        </form>
      </DialogBody>
      <DialogFooter>
        <Button variant="ghost" onClick={onClose}>
          Abbrechen
        </Button>
        <Button variant="primary" type="submit" form={formId} disabled={saving}>
          {saving && <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />}
          Passwort ändern
        </Button>
      </DialogFooter>
    </>
  );
}
