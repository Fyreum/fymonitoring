import { LoaderCircle } from "lucide-react";
import { useId, useState, type FormEvent } from "react";

import { api, type ScoutPatch } from "../data/api";
import type { ScoutDetail } from "../data/model";
import {
  errorText,
  fieldErrorFor,
  normalizeFingerprint,
  parseTags,
  type FieldErrors,
} from "../data/validation";
import { Dialog, DialogBody, DialogFooter } from "./Dialog";
import { Button, CommandBlock, Notice, TextField } from "./ui";

const DEMO_HINT = "Demo-Modus: Ohne laufendes Basecamp werden keine Änderungen gespeichert.";

// ---------------------------------------------------------------------------------------------
// Bearbeiten

interface EditProps {
  open: boolean;
  onClose: () => void;
  detail: ScoutDetail;
  demo: boolean;
  onSaved: () => void;
}

export function EditScoutDialog({ open, onClose, detail, demo, onSaved }: EditProps) {
  return (
    <Dialog open={open} onClose={onClose} title="Scout bearbeiten" description={detail.scout.name}>
      <EditForm detail={detail} demo={demo} onClose={onClose} onSaved={onSaved} />
    </Dialog>
  );
}

function EditForm({ detail, demo, onClose, onSaved }: Omit<EditProps, "open">) {
  const { scout } = detail;
  const formId = useId();
  const [name, setName] = useState(detail.displayName ?? "");
  const [tags, setTags] = useState(scout.tags.join(", "));
  const [address, setAddress] = useState(scout.address);
  const [fingerprint, setFingerprint] = useState(detail.fingerprint ?? "");
  const [errors, setErrors] = useState<FieldErrors>({});
  const [saving, setSaving] = useState(false);

  /** Nur geänderte Felder; null setzt Name bzw. Fingerprint zurück. */
  function changes(fp: string | undefined): ScoutPatch {
    const patch: ScoutPatch = {};
    const trimmedName = name.trim();
    if (trimmedName !== (detail.displayName ?? "")) patch.name = trimmedName || null;
    const newTags = parseTags(tags.toLowerCase());
    if (newTags.join(",") !== scout.tags.join(",")) patch.tags = newTags;
    if (address.trim() !== scout.address) patch.address = address.trim();
    if ((fp ?? null) !== detail.fingerprint) patch.fingerprint = fp ?? null;
    return patch;
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    const next: FieldErrors = {};
    if (!address.trim()) next.address = "Bitte die Adresse des Servers angeben.";
    const fp = normalizeFingerprint(fingerprint);
    if (fp.error) next.fingerprint = fp.error;
    setErrors(next);
    if (Object.keys(next).length > 0 || demo) return;

    const patch = changes(fp.value);
    if (Object.keys(patch).length === 0) {
      onClose();
      return;
    }
    setSaving(true);
    try {
      await api.updateScout(Number(scout.id), patch);
      onSaved();
      onClose();
    } catch (err) {
      setErrors(fieldErrorFor(err));
      setSaving(false);
    }
  }

  return (
    <>
      <DialogBody>
        <form id={formId} onSubmit={submit} noValidate className="flex flex-col gap-4">
          <div className="grid gap-4 sm:grid-cols-2">
            <TextField
              label="Name"
              placeholder={`Standard: ${scout.hostname}`}
              value={name}
              onChange={(e) => setName(e.target.value)}
              maxLength={64}
              error={errors.name}
              hint="Leer lassen für den Hostnamen."
            />
            <TextField
              label="Tags"
              placeholder="prod, web"
              value={tags}
              onChange={(e) => setTags(e.target.value)}
              spellCheck={false}
              autoCapitalize="off"
              error={errors.tags}
              hint="Getrennt durch Komma oder Leerzeichen."
            />
          </div>
          <TextField
            label="Adresse des Servers"
            value={address}
            onChange={(e) => setAddress(e.target.value)}
            spellCheck={false}
            autoCapitalize="off"
            error={errors.address}
            hint="Ohne Port wird 7443 verwendet."
          />
          <TextField
            label="Fingerprint des Scouts"
            placeholder="wird beim nächsten Kontakt übernommen"
            value={fingerprint}
            onChange={(e) => setFingerprint(e.target.value)}
            spellCheck={false}
            autoCapitalize="off"
            className="[&_input]:font-mono [&_input]:text-[13px]"
            error={errors.fingerprint}
            hint="Nach einer Neuinstallation hat der Scout ein neues Zertifikat. Leeren, um es beim nächsten Kontakt zu übernehmen, oder den neuen Fingerprint eintragen."
          />
          {errors.form && <Notice tone="danger">{errors.form}</Notice>}
          {demo && <Notice tone="info">{DEMO_HINT}</Notice>}
        </form>
      </DialogBody>
      <DialogFooter>
        <Button variant="ghost" onClick={onClose}>
          Abbrechen
        </Button>
        <Button variant="primary" type="submit" form={formId} disabled={saving || demo}>
          {saving && <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />}
          Speichern
        </Button>
      </DialogFooter>
    </>
  );
}

// ---------------------------------------------------------------------------------------------
// Entfernen

interface RemoveProps {
  open: boolean;
  onClose: () => void;
  detail: ScoutDetail;
  /** Fingerprint dieses Basecamps für den `untrust`-Befehl; null im Demo-Modus */
  basecampFingerprint: string | null;
  demo: boolean;
  onRemoved: () => void;
}

export function RemoveScoutDialog({
  open,
  onClose,
  detail,
  basecampFingerprint,
  demo,
  onRemoved,
}: RemoveProps) {
  return (
    <Dialog open={open} onClose={onClose} title={`„${detail.scout.name}“ entfernen?`}>
      <RemoveBody
        detail={detail}
        basecampFingerprint={basecampFingerprint}
        demo={demo}
        onClose={onClose}
        onRemoved={onRemoved}
      />
    </Dialog>
  );
}

function RemoveBody({
  detail,
  basecampFingerprint,
  demo,
  onClose,
  onRemoved,
}: Omit<RemoveProps, "open">) {
  const [removing, setRemoving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function remove() {
    setRemoving(true);
    setError(null);
    try {
      await api.deleteScout(Number(detail.scout.id));
      onRemoved();
    } catch (err) {
      setError(errorText(err));
      setRemoving(false);
    }
  }

  return (
    <>
      <DialogBody>
        <div className="flex flex-col gap-4 text-sm">
          <p className="text-fg-secondary">
            Das Basecamp fragt den Scout nicht mehr ab und löscht alle gespeicherten Messwerte. Das
            lässt sich nicht rückgängig machen.
          </p>
          <div className="flex flex-col gap-1.5">
            <p className="text-fg-secondary">
              Auf dem Server läuft der Scout weiter. Um diesem Basecamp dort das Vertrauen zu
              entziehen:
            </p>
            <CommandBlock
              command={`sudo /opt/fyscout/fyscout untrust ${basecampFingerprint ?? "sha256:<fingerprint-des-basecamps>"}`}
            />
          </div>
          {error && <Notice tone="danger">{error}</Notice>}
          {demo && <Notice tone="info">{DEMO_HINT}</Notice>}
        </div>
      </DialogBody>
      <DialogFooter>
        <Button variant="ghost" onClick={onClose}>
          Abbrechen
        </Button>
        <Button variant="danger" onClick={remove} disabled={removing || demo}>
          {removing && <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />}
          Entfernen
        </Button>
      </DialogFooter>
    </>
  );
}
