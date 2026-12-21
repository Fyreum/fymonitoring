import { AlertTriangle, Clock, LoaderCircle } from "lucide-react";
import { useState, type FormEvent, type ReactNode } from "react";

import { LogoMark, ThemeSwitch } from "../components/Navigation";
import { Button, Card, Notice, TextField } from "../components/ui";
import { api, ApiError, type ApiUser } from "../data/api";
import type { SignedOutReason } from "../data/basecamp";
import { errorText, MIN_PASSWORD_CHARS } from "../data/validation";

interface Props {
  setupRequired: boolean;
  reason?: SignedOutReason;
  onSignedIn: (user: ApiUser) => Promise<void>;
}

/** Anmeldung bzw. Einrichtung des ersten Kontos, solange es keines gibt. */
export function SignInPage({ setupRequired, reason, onSignedIn }: Props) {
  return (
    <div className="flex min-h-dvh flex-col items-center px-4 py-8 sm:justify-center sm:py-12">
      <div className="flex w-full max-w-[400px] flex-col gap-6">
        <div className="flex items-center justify-between">
          <LogoMark />
          <ThemeSwitch />
        </div>
        <Card className="p-6!">
          {setupRequired ? (
            <SetupForm onSignedIn={onSignedIn} />
          ) : (
            <LoginForm reason={reason} onSignedIn={onSignedIn} />
          )}
        </Card>
      </div>
    </div>
  );
}

function Heading({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div>
      <h1 className="text-xl font-semibold tracking-[-0.01em]">{title}</h1>
      <p className="mt-1 text-[13px] text-fg-secondary">{children}</p>
    </div>
  );
}

function SubmitButton({ busy, children }: { busy: boolean; children: ReactNode }) {
  return (
    <Button variant="primary" type="submit" disabled={busy} className="w-full">
      {busy && <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />}
      {children}
    </Button>
  );
}

function LoginForm({ reason, onSignedIn }: Pick<Props, "reason" | "onSignedIn">) {
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!username.trim() || !password) {
      setError("Bitte Benutzername und Passwort eingeben.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const session = await api.login(username, password);
      if (session.user) await onSignedIn(session.user);
    } catch (err) {
      setError(errorText(err));
      setPassword("");
      setBusy(false);
    }
  }

  return (
    <form onSubmit={submit} noValidate className="flex flex-col gap-5">
      <Heading title="Anmelden">Am Basecamp anmelden, um Scouts und Messwerte zu sehen.</Heading>
      {reason === "expired" && (
        <Notice tone="info" icon={Clock}>
          Die Sitzung ist abgelaufen oder wurde beendet. Bitte erneut anmelden.
        </Notice>
      )}
      <div className="flex flex-col gap-4">
        <TextField
          label="Benutzername"
          name="username"
          autoComplete="username"
          autoCapitalize="off"
          spellCheck={false}
          autoFocus
          value={username}
          onChange={(e) => setUsername(e.target.value)}
        />
        <TextField
          label="Passwort"
          name="password"
          type="password"
          autoComplete="current-password"
          value={password}
          onChange={(e) => setPassword(e.target.value)}
        />
      </div>
      {error && (
        <Notice tone="danger" icon={AlertTriangle}>
          {error}
        </Notice>
      )}
      <SubmitButton busy={busy}>Anmelden</SubmitButton>
      <p className="text-xs text-fg-muted">
        Passwort vergessen? Auf dem Server neu setzen mit{" "}
        <code className="font-mono text-fg-secondary">fybasecamp user passwd &lt;name&gt;</code>.
      </p>
    </form>
  );
}

type SetupErrors = Partial<Record<"code" | "username" | "password" | "repeat" | "form", string>>;

function SetupForm({ onSignedIn }: Pick<Props, "onSignedIn">) {
  const [code, setCode] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [repeat, setRepeat] = useState("");
  const [errors, setErrors] = useState<SetupErrors>({});
  const [busy, setBusy] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    const next: SetupErrors = {};
    if (!code.trim()) next.code = "Bitte den Einrichtungscode aus dem Log eingeben.";
    if (!username.trim()) next.username = "Bitte einen Benutzernamen wählen.";
    else if (/\s/.test(username.trim())) next.username = "Ohne Leerzeichen.";
    if ([...password].length < MIN_PASSWORD_CHARS) {
      next.password = `Mindestens ${MIN_PASSWORD_CHARS} Zeichen.`;
    } else if (repeat !== password) {
      next.repeat = "Die Passwörter stimmen nicht überein.";
    }
    setErrors(next);
    if (Object.keys(next).length > 0) return;

    setBusy(true);
    try {
      const session = await api.setup(code, username, password);
      if (session.user) await onSignedIn(session.user);
    } catch (err) {
      setErrors(setupErrorFor(err));
      setBusy(false);
    }
  }

  return (
    <form onSubmit={submit} noValidate className="flex flex-col gap-5">
      <Heading title="Basecamp einrichten">
        Noch gibt es kein Konto. Das erste Konto hier anlegen – den Einrichtungscode schreibt das
        Basecamp beim Start in sein Log.
      </Heading>
      <div className="flex flex-col gap-4">
        <TextField
          label="Einrichtungscode"
          name="setup-code"
          autoComplete="one-time-code"
          autoCapitalize="characters"
          spellCheck={false}
          autoFocus
          placeholder="XXXX-XXXX"
          className="[&_input]:font-mono [&_input]:tracking-wider"
          value={code}
          onChange={(e) => setCode(e.target.value)}
          error={errors.code}
          hint={
            <>
              Zum Beispiel mit{" "}
              <code className="font-mono">journalctl -u fybasecamp | grep Einrichtungscode</code>
            </>
          }
        />
        <TextField
          label="Benutzername"
          name="username"
          autoComplete="username"
          autoCapitalize="off"
          spellCheck={false}
          maxLength={64}
          value={username}
          onChange={(e) => setUsername(e.target.value)}
          error={errors.username}
        />
        <TextField
          label="Passwort"
          name="new-password"
          type="password"
          autoComplete="new-password"
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          error={errors.password}
          hint={`Mindestens ${MIN_PASSWORD_CHARS} Zeichen.`}
        />
        <TextField
          label="Passwort wiederholen"
          name="repeat-password"
          type="password"
          autoComplete="new-password"
          value={repeat}
          onChange={(e) => setRepeat(e.target.value)}
          error={errors.repeat}
        />
      </div>
      {errors.form && (
        <Notice tone="danger" icon={AlertTriangle}>
          {errors.form}
        </Notice>
      )}
      <SubmitButton busy={busy}>Konto anlegen und anmelden</SubmitButton>
      <p className="text-xs text-fg-muted">
        Alternativ auf dem Server:{" "}
        <code className="font-mono text-fg-secondary">fybasecamp user add &lt;name&gt;</code>
      </p>
    </form>
  );
}

function setupErrorFor(err: unknown): SetupErrors {
  const message = errorText(err);
  if (err instanceof ApiError) {
    if (err.status === 403) return { code: message };
    if (err.status === 400 && message.startsWith("Benutzername")) return { username: message };
    if (err.status === 400 && message.startsWith("Passwort")) return { password: message };
    if (err.status === 409) return { form: `${message}. Bitte die Seite neu laden.` };
  }
  return { form: message };
}
