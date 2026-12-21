import {
  AlertTriangle,
  Check,
  CircleCheck,
  Copy,
  LoaderCircle,
  RotateCw,
  ShieldAlert,
  Trash2,
} from "lucide-react";
import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from "react";

import { api, ApiError, type ApiBasecamp, type ApiScout } from "../data/api";
import { Dialog, DialogBody, DialogFooter } from "./Dialog";
import { Button, Switch, TextField } from "./ui";

interface Props {
  open: boolean;
  onClose: () => void;
  /** Ohne Basecamp lässt sich nichts eintragen; der Dialog zeigt dann nur die Anleitung. */
  demo: boolean;
  /** Nach Hinzufügen oder Entfernen, damit die Übersicht sofort neu lädt */
  onChanged: () => void;
}

export function AddScoutDialog({ open, onClose, demo, onChanged }: Props) {
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title="Scout hinzufügen"
      description="Scout auf dem Server installieren und anschließend hier eintragen."
    >
      <AddScoutFlow demo={demo} onClose={onClose} onChanged={onChanged} />
    </Dialog>
  );
}

/** Eingaben, die beim „Weiteren Scout hinzufügen“ erhalten bleiben */
interface InstallSettings {
  allowUpdates: boolean;
  baseUrl: string;
}

type Phase = { kind: "form" } | { kind: "connect"; scout: ApiScout; pinnedByUser: boolean };

function AddScoutFlow({ demo, onClose, onChanged }: Omit<Props, "open">) {
  const [info, setInfo] = useState<ApiBasecamp | null>(null);
  const [install, setInstall] = useState<InstallSettings>(() => ({
    allowUpdates: false,
    baseUrl: window.location.origin,
  }));
  const [phase, setPhase] = useState<Phase>({ kind: "form" });

  // Bei jedem Öffnen frisch laden: Scout-Binaries können inzwischen hinterlegt worden sein.
  useEffect(() => {
    if (demo) return;
    const abort = new AbortController();
    api.basecamp(abort.signal).then(setInfo, () => {});
    return () => abort.abort();
  }, [demo]);

  if (phase.kind === "connect") {
    return (
      <ConnectStep
        initial={phase.scout}
        pinnedByUser={phase.pinnedByUser}
        onAnother={() => setPhase({ kind: "form" })}
        onRemoved={() => {
          onChanged();
          setPhase({ kind: "form" });
        }}
        onClose={onClose}
      />
    );
  }
  return (
    <FormStep
      demo={demo}
      info={info}
      install={install}
      onInstallChange={setInstall}
      onCancel={onClose}
      onAdded={(scout, pinnedByUser) => {
        onChanged();
        setPhase({ kind: "connect", scout, pinnedByUser });
      }}
    />
  );
}

// ---------------------------------------------------------------------------------------------
// Schritt 1 + 2: Installieren und Eintragen

type FieldErrors = Partial<Record<"address" | "fingerprint" | "name" | "tags" | "form", string>>;

function FormStep({
  demo,
  info,
  install,
  onInstallChange,
  onCancel,
  onAdded,
}: {
  demo: boolean;
  info: ApiBasecamp | null;
  install: InstallSettings;
  onInstallChange: (settings: InstallSettings) => void;
  onCancel: () => void;
  onAdded: (scout: ApiScout, pinnedByUser: boolean) => void;
}) {
  const formId = useId();
  const [address, setAddress] = useState("");
  const [fingerprint, setFingerprint] = useState("");
  const [name, setName] = useState("");
  const [tags, setTags] = useState("");
  const [errors, setErrors] = useState<FieldErrors>({});
  const [submitting, setSubmitting] = useState(false);

  const basecampFp = info?.fingerprint ?? "sha256:<fingerprint-des-basecamps>";
  const readonlyFlag = install.allowUpdates ? "" : " --readonly";
  const base = parseBaseUrl(install.baseUrl);
  const installCommand = base.url
    ? `curl -fsSL ${shellQuote(`${base.url}/install.sh`)} | sudo sh -s -- --base-url ${shellQuote(base.url)} --trust ${basecampFp}${readonlyFlag}`
    : null;

  async function submit(e: FormEvent) {
    e.preventDefault();
    const next: FieldErrors = {};
    if (!address.trim()) next.address = "Bitte die Adresse des Servers angeben.";
    const fp = normalizeFingerprint(fingerprint);
    if (fp.error) next.fingerprint = fp.error;
    setErrors(next);
    if (Object.keys(next).length > 0 || demo) return;

    setSubmitting(true);
    try {
      const scout = await api.addScout({
        address: address.trim(),
        fingerprint: fp.value,
        name: name.trim() || undefined,
        tags: tags.split(/[\s,]+/).filter(Boolean),
      });
      onAdded(scout, fp.value != null);
    } catch (err) {
      setErrors(fieldErrorFor(err));
      setSubmitting(false);
    }
  }

  return (
    <>
      <DialogBody>
        <div className="flex flex-col gap-7">
          <Step number={1} title="Scout auf dem Server installieren">
            <Switch
              checked={install.allowUpdates}
              onChange={(allowUpdates) => onInstallChange({ ...install, allowUpdates })}
              label="Remote-Updates erlauben"
              description="Das Basecamp darf neue Scout-Versionen einspielen. Ohne diese Option liest es nur Messwerte. Festgelegt wird das auf dem Server."
            />
            <TextField
              label="Adresse des Basecamps"
              value={install.baseUrl}
              onChange={(e) => onInstallChange({ ...install, baseUrl: e.target.value })}
              spellCheck={false}
              autoCapitalize="off"
              inputMode="url"
              error={base.error ?? undefined}
              hint="Unter dieser Adresse lädt der Server Installer und Scout."
            />
            {base.warnings.map((w) => (
              <Notice key={w} tone="warning">
                {w}
              </Notice>
            ))}
            {installCommand && (
              <div className="flex flex-col gap-1.5">
                <span className="text-[13px] font-medium">Auf dem Server als root ausführen</span>
                <CommandBlock command={installCommand} />
                <TargetsHint info={info} />
              </div>
            )}
            <details className="group text-[13px] text-fg-secondary">
              <summary className="cursor-pointer font-medium text-fg-secondary select-none hover:text-fg">
                Scout ist schon installiert?
              </summary>
              <div className="mt-2 flex flex-col gap-1.5">
                <span>Dann genügt es, diesem Basecamp zu vertrauen:</span>
                <CommandBlock
                  command={`sudo /opt/fyscout/fyscout trust ${basecampFp}${readonlyFlag}`}
                />
              </div>
            </details>
          </Step>

          <Step number={2} title="Scout eintragen">
            <form id={formId} onSubmit={submit} noValidate className="flex flex-col gap-4">
              <TextField
                label="Adresse des Servers"
                placeholder="server.example oder 10.0.0.5:7443"
                value={address}
                onChange={(e) => setAddress(e.target.value)}
                required
                spellCheck={false}
                autoCapitalize="off"
                error={errors.address}
                hint="Ohne Port wird 7443 verwendet. Der Port muss vom Basecamp aus erreichbar sein."
              />
              <TextField
                label="Fingerprint des Scouts (optional)"
                placeholder="sha256:…"
                value={fingerprint}
                onChange={(e) => setFingerprint(e.target.value)}
                spellCheck={false}
                autoCapitalize="off"
                className="[&_input]:font-mono [&_input]:text-[13px]"
                error={errors.fingerprint}
                hint="Gibt der Installer am Ende aus. Leer lassen, um das Zertifikat beim ersten Kontakt zu übernehmen."
              />
              <div className="grid gap-4 sm:grid-cols-2">
                <TextField
                  label="Name (optional)"
                  placeholder="Standard: Hostname"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  maxLength={64}
                  error={errors.name}
                />
                <TextField
                  label="Tags (optional)"
                  placeholder="prod, web"
                  value={tags}
                  onChange={(e) => setTags(e.target.value)}
                  spellCheck={false}
                  autoCapitalize="off"
                  error={errors.tags}
                />
              </div>
              {errors.form && <Notice tone="danger">{errors.form}</Notice>}
              {demo && (
                <Notice tone="info">
                  Demo-Modus: Ohne laufendes Basecamp lässt sich kein Scout eintragen.
                </Notice>
              )}
            </form>
          </Step>
        </div>
      </DialogBody>
      <DialogFooter>
        <Button variant="ghost" onClick={onCancel}>
          Abbrechen
        </Button>
        <Button variant="primary" type="submit" form={formId} disabled={submitting || demo}>
          {submitting && <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />}
          Hinzufügen
        </Button>
      </DialogFooter>
    </>
  );
}

function Step({ number, title, children }: { number: number; title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-4">
      <h3 className="flex items-center gap-2.5 text-[15px] font-semibold tracking-[-0.01em]">
        <span className="grid size-6 place-items-center rounded-full bg-surface-raised font-mono text-xs text-fg-secondary">
          {number}
        </span>
        {title}
      </h3>
      {children}
    </section>
  );
}

function TargetsHint({ info }: { info: ApiBasecamp | null }) {
  if (!info) return null;
  if (info.scout_targets.length === 0) {
    return (
      <Notice tone="warning">
        Im Basecamp ist noch kein Scout-Binary hinterlegt. Lege es im Datenverzeichnis als{" "}
        <code className="font-mono text-xs">scout/&lt;target&gt;/fyscout</code> ab, z. B.{" "}
        <code className="font-mono text-xs">scout/x86_64-unknown-linux-musl/fyscout</code>.
      </Notice>
    );
  }
  const archs = info.scout_targets.map((t) => t.split("-")[0]).join(", ");
  return <p className="text-xs text-fg-secondary">Scout verfügbar für {archs}.</p>;
}

// ---------------------------------------------------------------------------------------------
// Schritt 3: Erster Kontakt

const CONNECT_POLL_MS = 1500;
const SLOW_AFTER_MS = 20_000;

function ConnectStep({
  initial,
  pinnedByUser,
  onAnother,
  onRemoved,
  onClose,
}: {
  initial: ApiScout;
  pinnedByUser: boolean;
  onAnother: () => void;
  onRemoved: () => void;
  onClose: () => void;
}) {
  const [scout, setScout] = useState(initial);
  const [slow, setSlow] = useState(false);
  const [busy, setBusy] = useState<"retry" | "remove" | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const id = initial.id;

  useEffect(() => {
    const abort = new AbortController();
    const poll = window.setInterval(() => {
      api.scout(id, abort.signal).then(setScout, () => {});
    }, CONNECT_POLL_MS);
    const slowTimer = window.setTimeout(() => setSlow(true), SLOW_AFTER_MS);
    return () => {
      abort.abort();
      window.clearInterval(poll);
      window.clearTimeout(slowTimer);
    };
  }, [id]);

  const connected = scout.last_contact_ms != null && scout.last_error == null;

  async function retry() {
    setBusy("retry");
    setActionError(null);
    try {
      await api.pollNow(id);
    } catch (err) {
      setActionError(errorText(err));
    }
    setBusy(null);
  }

  async function remove() {
    setBusy("remove");
    setActionError(null);
    try {
      await api.deleteScout(id);
      onRemoved();
    } catch (err) {
      setActionError(errorText(err));
      setBusy(null);
    }
  }

  return (
    <>
      <DialogBody>
        <div className="flex flex-col gap-4" aria-live="polite">
          {connected ? (
            <Connected scout={scout} pinnedByUser={pinnedByUser} />
          ) : scout.last_error ? (
            <NotConnected scout={scout} onRetry={retry} retrying={busy === "retry"} />
          ) : (
            <div className="flex items-start gap-3 rounded-tile bg-surface-raised p-4">
              <LoaderCircle
                className="mt-0.5 size-5 shrink-0 animate-spin text-fg-secondary"
                aria-hidden="true"
              />
              <div className="min-w-0 text-sm">
                <p className="font-medium">
                  Verbinde mit <span className="font-mono text-[13px]">{scout.address}</span> …
                </p>
                <p className="mt-1 text-fg-secondary">
                  {slow
                    ? "Das dauert ungewöhnlich lange. Der Scout erscheint in der Übersicht, sobald er erreichbar ist."
                    : "Das Basecamp fragt den Scout zum ersten Mal ab."}
                </p>
              </div>
            </div>
          )}
          {actionError && <Notice tone="danger">{actionError}</Notice>}
        </div>
      </DialogBody>
      <DialogFooter>
        <Button variant="danger-ghost" className="mr-auto" onClick={remove} disabled={busy != null}>
          <Trash2 className="size-4" aria-hidden="true" />
          Entfernen
        </Button>
        <Button onClick={onAnother} disabled={busy != null}>
          Weiteren hinzufügen
        </Button>
        <Button variant="primary" onClick={onClose}>
          Fertig
        </Button>
      </DialogFooter>
    </>
  );
}

function Connected({ scout, pinnedByUser }: { scout: ApiScout; pinnedByUser: boolean }) {
  const rows: [string, ReactNode][] = [
    ["Host", scout.hostname ?? "–"],
    ["Adresse", scout.address],
    ["Version", scout.build != null ? `b${scout.build}` : "–"],
    [
      "Rechte",
      scout.scope === "update" ? "Lesen und Remote-Updates" : "Nur lesen, keine Remote-Updates",
    ],
    ["Fingerprint", <span className="font-mono text-xs break-all">{scout.fingerprint}</span>],
  ];
  return (
    <>
      <div className="flex items-start gap-3 rounded-tile bg-success/12 p-4 text-sm">
        <CircleCheck className="mt-0.5 size-5 shrink-0 text-success-fg" aria-hidden="true" />
        <div>
          <p className="font-medium">Verbunden mit {scout.name}</p>
          <p className="mt-1 text-fg-secondary">Messwerte erscheinen ab jetzt in der Übersicht.</p>
        </div>
      </div>
      <dl className="grid grid-cols-[6.5rem_1fr] gap-x-4 gap-y-2 text-sm">
        {rows.map(([label, value]) => (
          <div key={label} className="contents">
            <dt className="text-fg-secondary">{label}</dt>
            <dd className="min-w-0">{value}</dd>
          </div>
        ))}
      </dl>
      {!pinnedByUser && (
        <Notice tone="warning" icon={ShieldAlert}>
          Der Fingerprint wurde beim ersten Kontakt übernommen. Vergleiche ihn mit der Ausgabe des
          Installers. Stimmt er nicht überein, entferne den Scout wieder.
        </Notice>
      )}
    </>
  );
}

function NotConnected({
  scout,
  onRetry,
  retrying,
}: {
  scout: ApiScout;
  onRetry: () => void;
  retrying: boolean;
}) {
  const error = scout.last_error ?? "";
  return (
    <div className="flex flex-col gap-3 rounded-tile bg-danger/10 p-4 text-sm">
      <div className="flex items-start gap-3">
        <AlertTriangle className="mt-0.5 size-5 shrink-0 text-danger-fg" aria-hidden="true" />
        <div className="min-w-0">
          <p className="font-medium">Noch keine Verbindung</p>
          <p className="mt-1 text-fg-secondary">{connectionHint(error)}</p>
          <p className="mt-2 font-mono text-xs break-words text-danger-fg">{error}</p>
        </div>
      </div>
      <div className="flex justify-end">
        <Button compact onClick={onRetry} disabled={retrying}>
          <RotateCw className={`size-4 ${retrying ? "animate-spin" : ""}`} aria-hidden="true" />
          Erneut versuchen
        </Button>
      </div>
    </div>
  );
}

/** Übersetzt typische Fehler des Pollers in einen Hinweis, was zu tun ist. */
function connectionHint(error: string): string {
  const e = error.toLowerCase();
  if (e.includes("403") || e.includes("nicht bekannt")) {
    return "Der Scout kennt dieses Basecamp noch nicht. Führe den Befehl aus Schritt 1 auf dem Server aus.";
  }
  if (e.includes("zertifikat")) {
    return "Das Zertifikat des Scouts passt nicht zum angegebenen Fingerprint. Prüfe die Eingabe.";
  }
  if (e.includes("verweigert") || e.includes("refused") || e.includes("eof")) {
    return "Auf dem Port antwortet niemand. Läuft der Scout schon (systemctl status fyscout)?";
  }
  if (e.includes("zeit") || e.includes("timed out") || e.includes("timeout")) {
    return "Der Server antwortet nicht. Ist der Port vom Basecamp aus erreichbar (Firewall)?";
  }
  if (e.includes("protokoll")) {
    return "Scout und Basecamp sprechen unterschiedliche Protokollversionen. Bitte den Scout aktualisieren.";
  }
  return "Das Basecamp versucht es weiter, mit wachsendem Abstand.";
}

// ---------------------------------------------------------------------------------------------
// Bausteine und Hilfsfunktionen

const NOTICE_TONE = {
  info: "bg-surface-raised text-fg-secondary",
  warning: "bg-warning/12 text-fg",
  danger: "bg-danger/10 text-danger-fg",
} as const;

function Notice({
  tone,
  icon: Icon,
  children,
}: {
  tone: keyof typeof NOTICE_TONE;
  icon?: typeof AlertTriangle;
  children: ReactNode;
}) {
  return (
    <div className={`flex gap-2.5 rounded-xl px-3.5 py-3 text-[13px] ${NOTICE_TONE[tone]}`}>
      {Icon && <Icon className="mt-px size-4 shrink-0 text-warning-fg" aria-hidden="true" />}
      <div className="min-w-0">{children}</div>
    </div>
  );
}

function CommandBlock({ command }: { command: string }) {
  const codeRef = useRef<HTMLElement>(null);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    if (!copied) return;
    const t = window.setTimeout(() => setCopied(false), 2000);
    return () => window.clearTimeout(t);
  }, [copied]);

  async function copy() {
    try {
      await navigator.clipboard.writeText(command);
      setCopied(true);
    } catch {
      // Ohne HTTPS gibt es keine Clipboard-API: Text markieren, damit Strg+C reicht.
      const code = codeRef.current;
      if (!code) return;
      window.getSelection()?.selectAllChildren(code);
      if (document.execCommand("copy")) setCopied(true);
    }
  }

  return (
    <div className="relative rounded-xl border border-border bg-surface-sunken">
      <code
        ref={codeRef}
        className="block py-3 pr-12 pl-3.5 font-mono text-xs leading-relaxed [overflow-wrap:anywhere] text-fg"
      >
        {command}
      </code>
      <button
        type="button"
        onClick={copy}
        aria-label={copied ? "Kopiert" : "Befehl kopieren"}
        title={copied ? "Kopiert" : "Kopieren"}
        className="absolute top-2 right-2 grid size-8 place-items-center rounded-full text-fg-muted hover:bg-surface-hover hover:text-fg"
      >
        {copied ? (
          <Check className="size-4 text-success-fg" aria-hidden="true" />
        ) : (
          <Copy className="size-4" aria-hidden="true" />
        )}
      </button>
    </div>
  );
}

/** Wert für die Shell: unverändert, wenn unbedenklich, sonst in einfachen Anführungszeichen. */
function shellQuote(value: string): string {
  return /^[\w@%+=:,./-]+$/.test(value) ? value : `'${value.replaceAll("'", `'\\''`)}'`;
}

const LOOPBACK = /^(localhost|127(\.\d{1,3}){3}|\[::1\])$/i;

function parseBaseUrl(raw: string): {
  url: string | null;
  error: string | null;
  warnings: string[];
} {
  let parsed: URL;
  try {
    parsed = new URL(raw.trim());
  } catch {
    return {
      url: null,
      error: "Bitte eine vollständige URL angeben, z. B. https://basecamp.example",
      warnings: [],
    };
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return { url: null, error: "Nur http:// und https:// sind möglich.", warnings: [] };
  }
  const warnings: string[] = [];
  if (LOOPBACK.test(parsed.hostname)) {
    warnings.push(
      `„${parsed.hostname}“ meint auf dem Server den Server selbst. Trage die Adresse ein, unter der das Basecamp im Netz erreichbar ist.`,
    );
  } else if (parsed.protocol === "http:") {
    warnings.push(
      "Unverschlüsselt: Installer und Scout könnten unterwegs verändert werden. Nur in einem vertrauenswürdigen Netz verwenden.",
    );
  }
  const path = parsed.pathname.replace(/\/+$/, "");
  return { url: `${parsed.origin}${path}`, error: null, warnings };
}

/** Akzeptiert dieselben Schreibweisen wie das Basecamp (Großbuchstaben, Doppelpunkte, ohne Präfix). */
function normalizeFingerprint(raw: string): { value?: string; error?: string } {
  const s = raw.trim();
  if (!s) return {};
  const hex = s
    .replace(/^sha256:/i, "")
    .replaceAll(":", "")
    .toLowerCase();
  if (!/^[0-9a-f]{64}$/.test(hex)) {
    return { error: "Erwartet „sha256:“ gefolgt von 64 Hex-Zeichen." };
  }
  return { value: `sha256:${hex}` };
}

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** Ordnet eine Fehlerantwort des Basecamps dem passenden Feld zu. */
function fieldErrorFor(err: unknown): FieldErrors {
  const message = errorText(err);
  if (!(err instanceof ApiError) || (err.status !== 400 && err.status !== 409)) {
    return { form: message };
  }
  if (message.startsWith("Name")) return { name: message };
  if (message.startsWith("Tag") || message.includes("Tags")) return { tags: message };
  return { address: message };
}
