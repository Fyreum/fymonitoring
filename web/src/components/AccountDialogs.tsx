// Dialoge rund um Konten: eigenes Passwort ändern, Konto anlegen, fremdes Passwort setzen,
// Konto löschen. Im Demo-Modus zeigen sie einen Hinweis und speichern nichts.

import { AlertTriangle, CircleCheck, LoaderCircle } from "lucide-react";
import { useId, useState, type FormEvent, type ReactNode } from "react";

import { api, ApiError, type ApiAccount } from "../data/api";
import { errorText, MIN_PASSWORD_CHARS } from "../data/validation";
import { Dialog, DialogBody, DialogFooter } from "./Dialog";
import { Button, Notice, TextField } from "./ui";

export const DEMO_HINT = "Demo-Modus: Ohne laufendes Basecamp werden keine Änderungen gespeichert.";

type Field = "name" | "current" | "next" | "repeat" | "form";
type Errors = Partial<Record<Field, string>>;

/** Prüft neues Passwort und Wiederholung wie das Basecamp. */
function checkNewPassword(next: string, repeat: string, found: Errors) {
  if ([...next].length < MIN_PASSWORD_CHARS) {
    found.next = `Mindestens ${MIN_PASSWORD_CHARS} Zeichen.`;
  } else if (repeat !== next) {
    found.repeat = "Die Passwörter stimmen nicht überein.";
  }
}

/** Ordnet eine Fehlerantwort dem passenden Feld zu (403 = eigenes Passwort falsch). */
function errorsFor(err: unknown): Errors {
  const message = errorText(err);
  if (!(err instanceof ApiError)) return { form: message };
  if (err.status === 403) return { current: message };
  if (err.status === 409 || message.startsWith("Benutzername") || message.startsWith("Name")) {
    return { name: message };
  }
  if (err.status === 400 && message.startsWith("Passwort")) return { next: message };
  return { form: message };
}

function hasErrors(errors: Errors): boolean {
  return Object.keys(errors).length > 0;
}

/** Ergebnis nach dem Speichern, mit „Fertig“ */
function Done({ children, onClose }: { children: ReactNode; onClose: () => void }) {
  return (
    <>
      <DialogBody>
        <Notice tone="info" icon={CircleCheck}>
          {children}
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

function FormFooter({
  formId,
  saving,
  demo,
  label,
  onClose,
}: {
  formId: string;
  saving: boolean;
  demo: boolean;
  label: string;
  onClose: () => void;
}) {
  return (
    <DialogFooter>
      <Button variant="ghost" onClick={onClose}>
        Abbrechen
      </Button>
      <Button variant="primary" type="submit" form={formId} disabled={saving || demo}>
        {saving && <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />}
        {label}
      </Button>
    </DialogFooter>
  );
}

function FormNotices({ errors, demo }: { errors: Errors; demo: boolean }) {
  return (
    <>
      {errors.form && (
        <Notice tone="danger" icon={AlertTriangle}>
          {errors.form}
        </Notice>
      )}
      {demo && <Notice tone="info">{DEMO_HINT}</Notice>}
    </>
  );
}

/** Damit Passwort-Manager das neue Passwort dem richtigen Konto zuordnen */
function UsernameHint({ name }: { name: string }) {
  return <input type="text" name="username" autoComplete="username" value={name} readOnly hidden />;
}

interface DialogProps {
  open: boolean;
  onClose: () => void;
  demo: boolean;
}

// ---------------------------------------------------------------------------------------------
// Eigenes Passwort

export function ChangePasswordDialog({
  userName,
  open,
  onClose,
  demo = false,
}: Omit<DialogProps, "demo"> & { userName: string; demo?: boolean }) {
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title="Passwort ändern"
      description="Andere Geräte und Browser werden dabei abgemeldet."
    >
      <ChangePasswordForm userName={userName} demo={demo} onClose={onClose} />
    </Dialog>
  );
}

function ChangePasswordForm({
  userName,
  demo,
  onClose,
}: {
  userName: string;
  demo: boolean;
  onClose: () => void;
}) {
  const formId = useId();
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [repeat, setRepeat] = useState("");
  const [errors, setErrors] = useState<Errors>({});
  const [saving, setSaving] = useState(false);
  const [done, setDone] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    const found: Errors = {};
    if (!current) found.current = "Bitte das aktuelle Passwort eingeben.";
    if (next && next === current) {
      found.next = "Das neue Passwort muss sich vom aktuellen unterscheiden.";
    } else {
      checkNewPassword(next, repeat, found);
    }
    setErrors(found);
    if (hasErrors(found) || demo) return;

    setSaving(true);
    try {
      await api.changePassword(current, next);
      setDone(true);
    } catch (err) {
      setErrors(errorsFor(err));
    } finally {
      setSaving(false);
    }
  }

  if (done) {
    return (
      <Done onClose={onClose}>
        Passwort geändert. Alle anderen Sitzungen dieses Kontos wurden beendet.
      </Done>
    );
  }

  return (
    <>
      <DialogBody>
        <form id={formId} onSubmit={submit} noValidate className="flex flex-col gap-4">
          <UsernameHint name={userName} />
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
          <FormNotices errors={errors} demo={demo} />
        </form>
      </DialogBody>
      <FormFooter
        formId={formId}
        saving={saving}
        demo={demo}
        label="Passwort ändern"
        onClose={onClose}
      />
    </>
  );
}

// ---------------------------------------------------------------------------------------------
// Konto anlegen

export function AddAccountDialog({
  open,
  onClose,
  demo,
  userName,
  onChanged,
}: DialogProps & { userName: string; onChanged: () => void }) {
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title="Konto hinzufügen"
      description="Das neue Konto hat dieselben Rechte wie alle anderen."
    >
      <AddAccountForm demo={demo} userName={userName} onClose={onClose} onChanged={onChanged} />
    </Dialog>
  );
}

function AddAccountForm({
  demo,
  userName,
  onClose,
  onChanged,
}: {
  demo: boolean;
  userName: string;
  onClose: () => void;
  onChanged: () => void;
}) {
  const formId = useId();
  const [name, setName] = useState("");
  const [next, setNext] = useState("");
  const [repeat, setRepeat] = useState("");
  const [current, setCurrent] = useState("");
  const [errors, setErrors] = useState<Errors>({});
  const [saving, setSaving] = useState(false);
  const [created, setCreated] = useState<ApiAccount | null>(null);

  async function submit(e: FormEvent) {
    e.preventDefault();
    const found: Errors = {};
    const trimmed = name.trim();
    if (!trimmed) found.name = "Bitte einen Namen angeben.";
    else if (/\s/.test(trimmed)) found.name = "Keine Leerzeichen.";
    checkNewPassword(next, repeat, found);
    if (!current) found.current = "Zur Bestätigung das eigene Passwort eingeben.";
    setErrors(found);
    if (hasErrors(found) || demo) return;

    setSaving(true);
    try {
      setCreated(await api.addUser(trimmed, next, current));
      onChanged();
    } catch (err) {
      setErrors(errorsFor(err));
    } finally {
      setSaving(false);
    }
  }

  if (created) {
    return (
      <Done onClose={onClose}>
        Konto <strong className="font-medium text-fg">{created.name}</strong> angelegt. Das Passwort
        auf sicherem Weg weitergeben; ändern lässt es sich nach der Anmeldung unter „Einstellungen“.
      </Done>
    );
  }

  return (
    <>
      <DialogBody>
        <form id={formId} onSubmit={submit} noValidate className="flex flex-col gap-4">
          <TextField
            label="Benutzername"
            value={name}
            onChange={(e) => setName(e.target.value)}
            autoComplete="off"
            autoCapitalize="off"
            spellCheck={false}
            maxLength={64}
            error={errors.name}
            hint="Ohne Leerzeichen; Groß- und Kleinschreibung zählt beim Anmelden nicht."
          />
          <div className="grid gap-4 sm:grid-cols-2">
            <TextField
              label="Passwort"
              type="password"
              autoComplete="new-password"
              value={next}
              onChange={(e) => setNext(e.target.value)}
              error={errors.next}
              hint={`Mindestens ${MIN_PASSWORD_CHARS} Zeichen.`}
            />
            <TextField
              label="Passwort wiederholen"
              type="password"
              autoComplete="new-password"
              value={repeat}
              onChange={(e) => setRepeat(e.target.value)}
              error={errors.repeat}
            />
          </div>
          <ConfirmField
            userName={userName}
            value={current}
            onChange={setCurrent}
            error={errors.current}
          />
          <FormNotices errors={errors} demo={demo} />
        </form>
      </DialogBody>
      <FormFooter
        formId={formId}
        saving={saving}
        demo={demo}
        label="Konto anlegen"
        onClose={onClose}
      />
    </>
  );
}

/** Eigenes Passwort zur Bestätigung, abgesetzt von den Feldern für das andere Konto */
function ConfirmField({
  userName,
  value,
  onChange,
  error,
}: {
  userName: string;
  value: string;
  onChange: (value: string) => void;
  error?: string;
}) {
  return (
    <div className="border-t border-border pt-4">
      <TextField
        label={`Passwort von ${userName}`}
        type="password"
        autoComplete="current-password"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        error={error}
        hint="Bestätigt die Änderung mit dem eigenen Passwort."
      />
    </div>
  );
}

// ---------------------------------------------------------------------------------------------
// Passwort eines anderen Kontos setzen

export function ResetPasswordDialog({
  account,
  onClose,
  demo,
  userName,
  onChanged,
}: Omit<DialogProps, "open"> & {
  /** null = geschlossen */
  account: ApiAccount | null;
  userName: string;
  onChanged: () => void;
}) {
  return (
    <Dialog
      open={account != null}
      onClose={onClose}
      title="Passwort neu setzen"
      description={
        account && (
          <>
            Für <strong className="font-medium text-fg">{account.name}</strong>. Alle Sitzungen
            dieses Kontos werden beendet.
          </>
        )
      }
    >
      {account && (
        <ResetPasswordForm
          account={account}
          demo={demo}
          userName={userName}
          onClose={onClose}
          onChanged={onChanged}
        />
      )}
    </Dialog>
  );
}

function ResetPasswordForm({
  account,
  demo,
  userName,
  onClose,
  onChanged,
}: {
  account: ApiAccount;
  demo: boolean;
  userName: string;
  onClose: () => void;
  onChanged: () => void;
}) {
  const formId = useId();
  const [next, setNext] = useState("");
  const [repeat, setRepeat] = useState("");
  const [current, setCurrent] = useState("");
  const [errors, setErrors] = useState<Errors>({});
  const [saving, setSaving] = useState(false);
  const [done, setDone] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    const found: Errors = {};
    checkNewPassword(next, repeat, found);
    if (!current) found.current = "Zur Bestätigung das eigene Passwort eingeben.";
    setErrors(found);
    if (hasErrors(found) || demo) return;

    setSaving(true);
    try {
      await api.resetPassword(account.name, next, current);
      setDone(true);
      onChanged();
    } catch (err) {
      setErrors(errorsFor(err));
    } finally {
      setSaving(false);
    }
  }

  if (done) {
    return (
      <Done onClose={onClose}>
        Passwort für <strong className="font-medium text-fg">{account.name}</strong> gesetzt, alle
        Sitzungen dieses Kontos wurden beendet.
      </Done>
    );
  }

  return (
    <>
      <DialogBody>
        <form id={formId} onSubmit={submit} noValidate className="flex flex-col gap-4">
          <div className="grid gap-4 sm:grid-cols-2">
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
              label="Passwort wiederholen"
              type="password"
              autoComplete="new-password"
              value={repeat}
              onChange={(e) => setRepeat(e.target.value)}
              error={errors.repeat}
            />
          </div>
          <ConfirmField
            userName={userName}
            value={current}
            onChange={setCurrent}
            error={errors.current}
          />
          <FormNotices errors={errors} demo={demo} />
        </form>
      </DialogBody>
      <FormFooter
        formId={formId}
        saving={saving}
        demo={demo}
        label="Passwort setzen"
        onClose={onClose}
      />
    </>
  );
}

// ---------------------------------------------------------------------------------------------
// Konto löschen

export function DeleteAccountDialog({
  account,
  onClose,
  demo,
  userName,
  onChanged,
}: Omit<DialogProps, "open"> & {
  account: ApiAccount | null;
  userName: string;
  onChanged: () => void;
}) {
  return (
    <Dialog open={account != null} onClose={onClose} title="Konto löschen">
      {account && (
        <DeleteAccountForm
          account={account}
          demo={demo}
          userName={userName}
          onClose={onClose}
          onChanged={onChanged}
        />
      )}
    </Dialog>
  );
}

function DeleteAccountForm({
  account,
  demo,
  userName,
  onClose,
  onChanged,
}: {
  account: ApiAccount;
  demo: boolean;
  userName: string;
  onClose: () => void;
  onChanged: () => void;
}) {
  const formId = useId();
  const [current, setCurrent] = useState("");
  const [errors, setErrors] = useState<Errors>({});
  const [saving, setSaving] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    const found: Errors = {};
    if (!current) found.current = "Zur Bestätigung das eigene Passwort eingeben.";
    setErrors(found);
    if (hasErrors(found) || demo) return;

    setSaving(true);
    try {
      await api.deleteUser(account.name, current);
      onChanged();
      onClose();
    } catch (err) {
      // 409 (eigenes oder letztes Konto) betrifft kein Feld, sondern das Löschen selbst.
      const found = errorsFor(err);
      setErrors(found.name ? { form: found.name } : found);
      setSaving(false);
    }
  }

  const sessions =
    account.sessions === 0
      ? "Es ist gerade nirgends angemeldet."
      : account.sessions === 1
        ? "Seine Sitzung wird sofort beendet."
        : `Seine ${account.sessions} Sitzungen werden sofort beendet.`;

  return (
    <>
      <DialogBody>
        <form id={formId} onSubmit={submit} noValidate className="flex flex-col gap-4">
          <p className="text-sm text-fg-secondary">
            Das Konto <strong className="font-medium text-fg">{account.name}</strong> wird gelöscht.{" "}
            {sessions} Scouts und Messwerte bleiben erhalten.
          </p>
          <UsernameHint name={userName} />
          <ConfirmField
            userName={userName}
            value={current}
            onChange={setCurrent}
            error={errors.current}
          />
          <FormNotices errors={errors} demo={demo} />
        </form>
      </DialogBody>
      <DialogFooter>
        <Button variant="ghost" onClick={onClose}>
          Abbrechen
        </Button>
        <Button variant="danger" type="submit" form={formId} disabled={saving || demo}>
          {saving && <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />}
          Konto löschen
        </Button>
      </DialogFooter>
    </>
  );
}
