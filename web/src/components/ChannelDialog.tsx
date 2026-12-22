import { CircleCheck, LoaderCircle, Send, Trash2 } from "lucide-react";
import { useId, useState, type FormEvent } from "react";

import {
  alertsApi,
  CHANNEL_KINDS,
  type AlertChannel,
  type ChannelInput,
  type ChannelKind,
  type Severity,
} from "../data/alerts";
import { errorText } from "../data/validation";
import { Dialog, DialogBody, DialogFooter } from "./Dialog";
import { FieldGroup, SelectField } from "./FormFields";
import { DEMO_HINT } from "./RuleDialog";
import { Button, Notice, Segmented, Switch, TextField } from "./ui";

interface Props {
  open: boolean;
  onClose: () => void;
  /** null = neuer Kanal */
  channel: AlertChannel | null;
  demo: boolean;
  onSaved: () => void;
}

export function ChannelDialog({ open, onClose, channel, demo, onSaved }: Props) {
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={channel ? "Kanal bearbeiten" : "Kanal hinzufügen"}
      description={
        channel ? channel.name : "Wohin das Basecamp Alarme schickt, beim Auslösen und Beheben."
      }
    >
      <ChannelForm channel={channel} demo={demo} onClose={onClose} onSaved={onSaved} />
    </Dialog>
  );
}

const HELP: Record<
  ChannelKind,
  { url: string; placeholder: string; token?: string; tokenRequired?: boolean }
> = {
  ntfy: {
    url: "Adresse des Topics auf ntfy.sh oder dem eigenen ntfy-Server. Wer das Topic kennt, liest mit – also schwer zu erraten wählen.",
    placeholder: "https://ntfy.sh/mein-geheimes-topic",
    token: "Optional: Access-Token (tk_…) für geschützte Topics.",
  },
  discord: {
    url: "Kanal-Einstellungen → Integrationen → Webhooks → Webhook-URL kopieren.",
    placeholder: "https://discord.com/api/webhooks/…",
  },
  slack: {
    url: "URL eines Incoming Webhooks der Slack-App.",
    placeholder: "https://hooks.slack.com/services/…",
  },
  gotify: {
    url: "Adresse des Gotify-Servers.",
    placeholder: "https://gotify.example",
    token: "Token der Anwendung (Gotify → Apps).",
    tokenRequired: true,
  },
  webhook: {
    url: "Bekommt jeden Alarm als JSON per POST (Felder event, severity, title, message, alert).",
    placeholder: "https://example.com/hooks/fymonitoring",
    token: "Optional: wird als „Authorization: Bearer …“ mitgeschickt.",
  },
};

type Field = "name" | "url" | "token" | "form";
type Errors = Partial<Record<Field, string>>;

function errorsFor(message: string): Errors {
  if (message.startsWith("Name")) return { name: message };
  if (message.startsWith("URL")) return { url: message };
  if (message.startsWith("Token")) return { token: message };
  return { form: message };
}

type TestState =
  { kind: "idle" } | { kind: "busy" } | { kind: "ok" } | { kind: "error"; message: string };

function ChannelForm({ channel, demo, onClose, onSaved }: Omit<Props, "open">) {
  const formId = useId();
  const [kind, setKind] = useState<ChannelKind>(channel?.kind ?? "ntfy");
  const [name, setName] = useState(channel?.name ?? "");
  const [url, setUrl] = useState("");
  const [token, setToken] = useState("");
  const [removeToken, setRemoveToken] = useState(false);
  const [minSeverity, setMinSeverity] = useState<Severity>(channel?.minSeverity ?? "warning");
  const [enabled, setEnabled] = useState(channel?.enabled ?? true);
  const [errors, setErrors] = useState<Errors>({});
  const [busy, setBusy] = useState(false);
  const [test, setTest] = useState<TestState>({ kind: "idle" });
  const [confirmDelete, setConfirmDelete] = useState(false);
  const help = HELP[kind];
  /**
   * Gespeichertes Token, aber neue URL: Das Basecamp schickt das Token nicht an eine andere URL.
   * Die gespeicherte URL ist nur gekürzt bekannt, daher zählt jede eingegebene URL als neu.
   */
  const tokenNeedsDecision =
    help.token != null &&
    channel?.hasToken === true &&
    url.trim() !== "" &&
    !removeToken &&
    !token.trim();

  /** Token für die Anfrage: neu eingegeben, entfernt (null) oder unverändert (undefined) */
  function tokenValue(): string | null | undefined {
    if (!help.token) return channel?.hasToken ? null : undefined;
    if (removeToken) return null;
    return token.trim() || undefined;
  }

  function check(): Errors {
    const next: Errors = {};
    if (!name.trim()) next.name = "Bitte einen Namen angeben.";
    if (!channel && !url.trim()) next.url = "Bitte die URL angeben.";
    if (help.tokenRequired && !token.trim() && (!channel?.hasToken || removeToken)) {
      next.token = "Für Gotify nötig.";
    } else if (tokenNeedsDecision) {
      next.token = help.tokenRequired
        ? "Bei neuer URL das Token bitte neu eingeben."
        : "Bei neuer URL das Token bitte neu eingeben oder das gespeicherte entfernen.";
    }
    return next;
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    const next = check();
    setErrors(next);
    if (Object.keys(next).length > 0 || demo) return;
    const input: ChannelInput = {
      name: name.trim(),
      url: url.trim() || undefined,
      token: tokenValue(),
      minSeverity,
      enabled,
    };
    setBusy(true);
    try {
      if (channel) await alertsApi.updateChannel(channel.id, input);
      else await alertsApi.createChannel({ ...input, kind });
      onSaved();
      onClose();
    } catch (err) {
      setErrors(errorsFor(errorText(err)));
      setBusy(false);
    }
  }

  async function sendTest() {
    const next = check();
    delete next.name;
    setErrors(next);
    if (Object.keys(next).length > 0 || demo) return;
    setTest({ kind: "busy" });
    try {
      await alertsApi.testChannel({
        id: channel?.id,
        kind,
        url: url.trim() || undefined,
        token: tokenValue(),
      });
      setTest({ kind: "ok" });
    } catch (err) {
      setTest({ kind: "error", message: errorText(err) });
    }
  }

  async function remove() {
    if (!channel) return;
    if (!confirmDelete) {
      setConfirmDelete(true);
      return;
    }
    setBusy(true);
    try {
      await alertsApi.deleteChannel(channel.id);
      onSaved();
      onClose();
    } catch (err) {
      setErrors({ form: errorText(err) });
      setBusy(false);
    }
  }

  return (
    <>
      <DialogBody>
        <form id={formId} onSubmit={submit} noValidate className="flex flex-col gap-4">
          <div className="grid gap-4 sm:grid-cols-2">
            <SelectField
              label="Dienst"
              value={kind}
              disabled={channel != null}
              onChange={(e) => {
                setKind(e.target.value as ChannelKind);
                setTest({ kind: "idle" });
              }}
              hint={channel ? "Lässt sich nachträglich nicht ändern." : undefined}
            >
              {CHANNEL_KINDS.map((k) => (
                <option key={k.value} value={k.value}>
                  {k.label}
                </option>
              ))}
            </SelectField>
            <TextField
              label="Name"
              placeholder="z. B. Handy"
              value={name}
              onChange={(e) => setName(e.target.value)}
              maxLength={64}
              error={errors.name}
            />
          </div>
          <TextField
            label="URL"
            type="url"
            placeholder={channel ? `unverändert: ${channel.urlMasked}` : help.placeholder}
            value={url}
            onChange={(e) => {
              setUrl(e.target.value);
              setTest({ kind: "idle" });
            }}
            spellCheck={false}
            autoCapitalize="off"
            autoComplete="off"
            className="[&_input]:font-mono [&_input]:text-[13px]"
            error={errors.url}
            hint={
              channel
                ? channel.hasToken && help.token
                  ? "Gespeichert und nur gekürzt angezeigt. Leer lassen, um sie zu behalten – eine neue URL braucht das Token neu."
                  : "Gespeichert und nur gekürzt angezeigt. Leer lassen, um sie zu behalten."
                : help.url
            }
          />
          {help.token && (
            <div className="flex flex-col gap-2">
              <TextField
                label={help.tokenRequired ? "Token" : "Token (optional)"}
                type="password"
                autoComplete="new-password"
                placeholder={
                  channel?.hasToken && !removeToken
                    ? url.trim()
                      ? "für die neue URL neu eingeben"
                      : "gespeichert – leer lassen zum Behalten"
                    : ""
                }
                value={token}
                disabled={removeToken}
                onChange={(e) => {
                  setToken(e.target.value);
                  setTest({ kind: "idle" });
                }}
                error={errors.token}
                hint={
                  tokenNeedsDecision
                    ? help.tokenRequired
                      ? "Neue URL: Das gespeicherte Token geht nicht an eine andere Adresse – bitte neu eingeben."
                      : "Neue URL: Das gespeicherte Token geht nicht an eine andere Adresse – bitte neu eingeben oder entfernen."
                    : help.token
                }
              />
              {channel?.hasToken && !help.tokenRequired && (
                <label className="flex items-center gap-2 text-[13px] text-fg-secondary">
                  <input
                    type="checkbox"
                    checked={removeToken}
                    onChange={(e) => setRemoveToken(e.target.checked)}
                    className="size-4 accent-[var(--primary)]"
                  />
                  Gespeichertes Token entfernen
                </label>
              )}
            </div>
          )}
          <FieldGroup label="Senden bei">
            <Segmented<Severity>
              label="Senden bei"
              value={minSeverity}
              onChange={setMinSeverity}
              options={[
                { value: "warning", label: "Allen Alarmen" },
                { value: "critical", label: "Nur kritischen" },
              ]}
            />
          </FieldGroup>
          <Switch
            checked={enabled}
            onChange={setEnabled}
            label="Aktiv"
            description="Ausgeschaltet bekommt der Kanal keine Alarme."
          />
          {test.kind === "ok" && (
            <Notice tone="info" icon={CircleCheck}>
              Testnachricht zugestellt. Kommt sie nicht an, Topic bzw. Webhook prüfen.
            </Notice>
          )}
          {test.kind === "error" && <Notice tone="danger">{test.message}</Notice>}
          {errors.form && <Notice tone="danger">{errors.form}</Notice>}
          {demo && <Notice tone="info">{DEMO_HINT}</Notice>}
        </form>
      </DialogBody>
      <DialogFooter>
        {channel && (
          <Button
            variant="danger-ghost"
            onClick={remove}
            disabled={busy || demo}
            className="mr-auto"
          >
            <Trash2 className="size-4" aria-hidden="true" />
            {confirmDelete ? "Wirklich löschen?" : <span className="max-sm:sr-only">Löschen</span>}
          </Button>
        )}
        <Button onClick={sendTest} disabled={test.kind === "busy" || demo}>
          {test.kind === "busy" ? (
            <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />
          ) : (
            <Send className="size-4" aria-hidden="true" />
          )}
          <span className="sm:hidden">Test senden</span>
          <span className="max-sm:hidden">Testnachricht senden</span>
        </Button>
        <Button variant="primary" type="submit" form={formId} disabled={busy || demo}>
          {busy && <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />}
          Speichern
        </Button>
      </DialogFooter>
    </>
  );
}
