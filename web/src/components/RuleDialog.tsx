import { LoaderCircle, Trash2 } from "lucide-react";
import { useId, useState, type FormEvent } from "react";

import {
  alertsApi,
  ERROR_KINDS,
  hasThreshold,
  isPercent,
  METRICS,
  type AlertRule,
  type Comparison,
  type ErrorKind,
  type Metric,
  type RuleInput,
  type ScopeKind,
  type Severity,
} from "../data/alerts";
import type { ScoutOption } from "../data/useAlerts";
import { errorText } from "../data/validation";
import { Dialog, DialogBody, DialogFooter } from "./Dialog";
import { FieldGroup, SelectField } from "./FormFields";
import { Button, Notice, Segmented, Switch, TextField } from "./ui";

export const DEMO_HINT = "Demo-Modus: Ohne laufendes Basecamp werden keine Änderungen gespeichert.";

interface Props {
  open: boolean;
  onClose: () => void;
  /** null = neue Regel */
  rule: AlertRule | null;
  scouts: ScoutOption[];
  demo: boolean;
  onSaved: () => void;
}

export function RuleDialog({ open, onClose, rule, scouts, demo, onSaved }: Props) {
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={rule ? "Regel bearbeiten" : "Regel hinzufügen"}
      description={rule ? rule.name : "Wann ein Alarm ausgelöst wird und für welche Scouts."}
    >
      <RuleForm rule={rule} scouts={scouts} demo={demo} onClose={onClose} onSaved={onSaved} />
    </Dialog>
  );
}

/** Vorschläge beim Wechsel der Metrik einer neuen Regel */
const DEFAULTS: Record<Metric, { threshold: string; duration: string }> = {
  cpu: { threshold: "90", duration: "10" },
  mem: { threshold: "90", duration: "10" },
  swap: { threshold: "80", duration: "10" },
  disk: { threshold: "90", duration: "0" },
  load: { threshold: "1,5", duration: "10" },
  offline: { threshold: "", duration: "5" },
  error: { threshold: "", duration: "0" },
};

type Field = "name" | "threshold" | "duration" | "tag" | "scout" | "form";
type Errors = Partial<Record<Field, string>>;

/** Ordnet Fehlermeldungen des Basecamps (siehe alerts/api.rs) dem Feld zu. */
function errorsFor(message: string): Errors {
  if (message.startsWith("Name")) return { name: message };
  if (message.startsWith("Schwelle")) return { threshold: message };
  if (message.startsWith("Dauer")) return { duration: message };
  if (message.startsWith("Tag")) return { tag: message };
  if (message.startsWith("Scout")) return { scout: message };
  return { form: message };
}

function parseNumber(raw: string): number | null {
  const s = raw.trim().replace(",", ".");
  if (!s || !/^-?\d*(\.\d+)?$/.test(s)) return null;
  const n = Number(s);
  return Number.isFinite(n) ? n : null;
}

function formatInput(n: number): string {
  return String(n).replace(".", ",");
}

function RuleForm({ rule, scouts, demo, onClose, onSaved }: Omit<Props, "open">) {
  const formId = useId();
  const [name, setName] = useState(rule?.name ?? "");
  const [metric, setMetric] = useState<Metric>(rule?.metric ?? "cpu");
  const [comparison, setComparison] = useState<Comparison>(rule?.comparison ?? "above");
  const [threshold, setThreshold] = useState(
    rule && hasThreshold(rule.metric) ? formatInput(rule.threshold) : DEFAULTS.cpu.threshold,
  );
  const [duration, setDuration] = useState(String(rule?.durationMin ?? DEFAULTS.cpu.duration));
  const [mount, setMount] = useState(rule?.mount ?? "");
  const [errorKind, setErrorKind] = useState<ErrorKind>(rule?.errorKind ?? "certificate");
  const [scope, setScope] = useState<ScopeKind>(rule?.scope ?? "all");
  const [tag, setTag] = useState(rule?.tag ?? "");
  const [scoutId, setScoutId] = useState(rule?.scoutId ?? "");
  const [severity, setSeverity] = useState<Severity>(rule?.severity ?? "warning");
  const [enabled, setEnabled] = useState(rule?.enabled ?? true);
  const [notify, setNotify] = useState(rule?.notify ?? true);
  const [errors, setErrors] = useState<Errors>({});
  const [busy, setBusy] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);

  const tags = [...new Set(scouts.flatMap((s) => s.tags))].sort();
  const unit = isPercent(metric) ? "%" : "je Kern";

  function changeMetric(next: Metric) {
    setMetric(next);
    if (!rule) {
      setThreshold(DEFAULTS[next].threshold);
      setDuration(DEFAULTS[next].duration);
    }
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    const next: Errors = {};
    if (!name.trim()) next.name = "Bitte einen Namen angeben.";
    const value = parseNumber(threshold);
    if (hasThreshold(metric) && value == null) next.threshold = "Bitte eine Zahl angeben.";
    const minutes = Number(duration);
    if (!/^\d+$/.test(duration.trim()) || minutes > 1440) {
      next.duration = "Ganze Minuten zwischen 0 und 1440.";
    } else if (metric === "offline" && minutes < 1) {
      next.duration = "Mindestens 1 Minute.";
    }
    if (scope === "tag" && !tag.trim()) next.tag = "Bitte einen Tag angeben.";
    if (scope === "scout" && !scoutId) next.scout = "Bitte einen Scout auswählen.";
    setErrors(next);
    if (Object.keys(next).length > 0 || demo) return;

    const input: RuleInput = {
      name: name.trim(),
      metric,
      comparison,
      threshold: hasThreshold(metric) ? (value ?? 0) : 0,
      durationMin: minutes,
      mount: metric === "disk" && mount.trim() ? mount.trim() : null,
      errorKind: metric === "error" ? errorKind : null,
      scope,
      tag: scope === "tag" ? tag.trim() : null,
      scoutId: scope === "scout" ? scoutId : null,
      severity,
      enabled,
      notify,
    };
    setBusy(true);
    try {
      if (rule) await alertsApi.updateRule(rule.id, input);
      else await alertsApi.createRule(input);
      onSaved();
      onClose();
    } catch (err) {
      setErrors(errorsFor(errorText(err)));
      setBusy(false);
    }
  }

  async function remove() {
    if (!rule) return;
    if (!confirmDelete) {
      setConfirmDelete(true);
      return;
    }
    setBusy(true);
    try {
      await alertsApi.deleteRule(rule.id);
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
          <TextField
            label="Name"
            placeholder="z. B. CPU dauerhaft hoch"
            value={name}
            onChange={(e) => setName(e.target.value)}
            maxLength={64}
            error={errors.name}
          />
          <SelectField
            label="Metrik"
            value={metric}
            onChange={(e) => changeMetric(e.target.value as Metric)}
          >
            {METRICS.map((m) => (
              <option key={m.value} value={m.value}>
                {m.label}
              </option>
            ))}
          </SelectField>

          {hasThreshold(metric) && (
            <div className="grid gap-4 sm:grid-cols-3">
              <SelectField
                label="Bedingung"
                value={comparison}
                onChange={(e) => setComparison(e.target.value as Comparison)}
              >
                <option value="above">über</option>
                <option value="below">unter</option>
              </SelectField>
              <TextField
                label={`Schwelle (${unit})`}
                inputMode="decimal"
                value={threshold}
                onChange={(e) => setThreshold(e.target.value)}
                error={errors.threshold}
              />
              <TextField
                label="Seit mindestens (Min.)"
                inputMode="numeric"
                value={duration}
                onChange={(e) => setDuration(e.target.value)}
                error={errors.duration}
              />
            </div>
          )}
          {metric === "disk" && (
            <TextField
              label="Mountpoint"
              placeholder="leer = jeder Mount einzeln"
              value={mount}
              onChange={(e) => setMount(e.target.value)}
              spellCheck={false}
              autoCapitalize="off"
              className="[&_input]:font-mono [&_input]:text-[13px]"
              hint="Belegung wie df: belegt / (belegt + frei)."
            />
          )}
          {metric === "load" && (
            <p className="-mt-2 text-xs text-fg-secondary">
              Load (1 Min.) geteilt durch die Zahl der CPU-Kerne. Ab 1 warten Prozesse auf CPU-Zeit.
            </p>
          )}
          {metric === "offline" && (
            <TextField
              label="Kein Kontakt seit mindestens (Min.)"
              inputMode="numeric"
              value={duration}
              onChange={(e) => setDuration(e.target.value)}
              error={errors.duration}
              hint="Frühestens nach drei verpassten Abfragen des Basecamps."
            />
          )}
          {metric === "error" && (
            <div className="grid gap-4 sm:grid-cols-3">
              <SelectField
                label="Fehler"
                className="sm:col-span-2"
                value={errorKind}
                onChange={(e) => setErrorKind(e.target.value as ErrorKind)}
              >
                {ERROR_KINDS.map((k) => (
                  <option key={k.value} value={k.value}>
                    {k.label}
                  </option>
                ))}
              </SelectField>
              <TextField
                label="Seit mindestens (Min.)"
                inputMode="numeric"
                value={duration}
                onChange={(e) => setDuration(e.target.value)}
                error={errors.duration}
              />
            </div>
          )}

          <FieldGroup label="Gilt für">
            <Segmented<ScopeKind>
              label="Gilt für"
              value={scope}
              onChange={setScope}
              options={[
                { value: "all", label: "Alle Scouts" },
                { value: "tag", label: "Tag" },
                { value: "scout", label: "Einen Scout" },
              ]}
            />
          </FieldGroup>
          {scope === "tag" && (
            <TextField
              label="Tag"
              placeholder="z. B. prod"
              list={`${formId}-tags`}
              value={tag}
              onChange={(e) => setTag(e.target.value)}
              spellCheck={false}
              autoCapitalize="off"
              error={errors.tag}
              hint={tags.length > 0 ? `Vorhanden: ${tags.join(", ")}` : undefined}
            />
          )}
          <datalist id={`${formId}-tags`}>
            {tags.map((t) => (
              <option key={t} value={t} />
            ))}
          </datalist>
          {scope === "scout" && (
            <SelectField
              label="Scout"
              value={scoutId}
              onChange={(e) => setScoutId(e.target.value)}
              error={errors.scout}
            >
              <option value="">Scout auswählen …</option>
              {scouts.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </SelectField>
          )}

          <FieldGroup label="Schwere">
            <Segmented<Severity>
              label="Schwere"
              value={severity}
              onChange={setSeverity}
              options={[
                { value: "warning", label: "Warnung" },
                { value: "critical", label: "Kritisch" },
              ]}
            />
          </FieldGroup>
          <div className="flex flex-col gap-4 rounded-xl border border-border p-4">
            <Switch
              checked={enabled}
              onChange={setEnabled}
              label="Aktiv"
              description="Ausgeschaltet wird die Regel nicht ausgewertet; laufende Alarme enden."
            />
            <Switch
              checked={notify}
              onChange={setNotify}
              label="Benachrichtigen"
              description="An alle aktiven Kanäle senden. Sonst erscheinen Alarme nur hier."
            />
          </div>
          {rule && (
            <p className="text-xs text-fg-secondary">
              Ändern sich Metrik, Schwelle, Dauer oder Geltungsbereich, enden laufende Alarme dieser
              Regel und die Auswertung beginnt neu.
            </p>
          )}
          {errors.form && <Notice tone="danger">{errors.form}</Notice>}
          {demo && <Notice tone="info">{DEMO_HINT}</Notice>}
        </form>
      </DialogBody>
      <DialogFooter>
        {rule && (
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
        <Button variant="ghost" onClick={onClose}>
          Abbrechen
        </Button>
        <Button variant="primary" type="submit" form={formId} disabled={busy || demo}>
          {busy && <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />}
          Speichern
        </Button>
      </DialogFooter>
    </>
  );
}
