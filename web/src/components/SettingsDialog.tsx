import {
  AlertTriangle,
  Bell,
  History,
  Monitor,
  Send,
  Server,
  User,
  Users,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useRef } from "react";

import type { Mode } from "../data/basecamp";
import { useSettings } from "../data/useSettings";
import type { SettingsSection } from "../shell";
import { AlertSettings } from "./AlertSettings";
import { Dialog } from "./Dialog";
import { SelectField } from "./FormFields";
import {
  AccountSection,
  AccountsSection,
  BasecampSection,
  SessionsSection,
} from "./SettingsSections";
import { Notice } from "./ui";

const GROUPS: {
  label: string;
  sections: { id: SettingsSection; label: string; icon: LucideIcon }[];
}[] = [
  {
    label: "Zugang",
    sections: [
      { id: "account", label: "Konto", icon: User },
      { id: "sessions", label: "Sitzungen", icon: Monitor },
      { id: "accounts", label: "Konten", icon: Users },
    ],
  },
  {
    label: "Alarme",
    sections: [
      { id: "rules", label: "Regeln", icon: Bell },
      { id: "channels", label: "Benachrichtigungen", icon: Send },
      { id: "history", label: "Verlauf", icon: History },
    ],
  },
  { label: "System", sections: [{ id: "basecamp", label: "Basecamp", icon: Server }] },
];

interface ContentProps {
  mode: Mode;
  userName: string;
  section: SettingsSection;
  onSectionChange: (section: SettingsSection) => void;
  onSignOut: () => Promise<void>;
}

/** Alle Einstellungen als Modal: links die Abschnitte (mobil als Auswahlfeld), rechts der Inhalt. */
export function SettingsDialog({
  section,
  onClose,
  ...rest
}: Omit<ContentProps, "section"> & {
  /** Offener Abschnitt; null = geschlossen */
  section: SettingsSection | null;
  onClose: () => void;
}) {
  return (
    <Dialog wide open={section != null} onClose={onClose} title="Einstellungen">
      {section && (
        <div
          className="flex min-h-0 flex-1 flex-col border-t border-border md:flex-row"
          // Links auf Scouts (Alarm-Verlauf) führen aus den Einstellungen heraus.
          onClick={(e) => {
            if (e.defaultPrevented && (e.target as Element).closest("a")) onClose();
          }}
        >
          <SettingsContent section={section} {...rest} />
        </div>
      )}
    </Dialog>
  );
}

function SettingsContent({ mode, userName, section, onSectionChange, onSignOut }: ContentProps) {
  const { state, refresh } = useSettings(mode);
  const demo = mode.kind === "demo";
  const scrollRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    scrollRef.current?.scrollTo(0, 0);
  }, [section]);

  return (
    <>
      <div className="px-5 pt-4 md:hidden">
        <SelectField
          compact
          label="Abschnitt"
          value={section}
          onChange={(e) => onSectionChange(e.target.value as SettingsSection)}
        >
          {GROUPS.map((g) => (
            <optgroup key={g.label} label={g.label}>
              {g.sections.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.label}
                </option>
              ))}
            </optgroup>
          ))}
        </SelectField>
      </div>
      <nav
        aria-label="Abschnitte"
        className="hidden w-[212px] shrink-0 flex-col gap-4 overflow-y-auto border-r border-border p-3 md:flex"
      >
        {GROUPS.map((g) => (
          <div key={g.label} className="flex flex-col gap-0.5">
            <p className="eyebrow px-2.5 pt-1.5 pb-1">{g.label}</p>
            {g.sections.map(({ id, label, icon: Icon }) => (
              <button
                key={id}
                type="button"
                aria-current={id === section ? "true" : undefined}
                onClick={() => onSectionChange(id)}
                className="flex h-9 shrink-0 items-center gap-2.5 rounded-xl px-2.5 text-left text-sm font-medium text-fg-secondary transition-colors duration-150 hover:bg-surface-hover hover:text-fg aria-[current]:bg-surface-raised aria-[current]:text-fg"
              >
                <Icon className="size-4" strokeWidth={1.75} aria-hidden="true" />
                {label}
              </button>
            ))}
          </div>
        ))}
      </nav>

      <div
        ref={scrollRef}
        className="@container flex min-h-0 min-w-0 flex-1 flex-col gap-4 overflow-y-auto overscroll-contain px-5 py-5 sm:px-6"
      >
        {demo && (
          <Notice tone="info">
            Demo-Modus: Ohne laufendes Basecamp werden keine Änderungen gespeichert.
          </Notice>
        )}
        {section === "rules" || section === "channels" || section === "history" ? (
          <AlertSettings mode={mode} section={section} />
        ) : state.status === "loading" ? (
          <p className="py-16 text-center text-sm text-fg-secondary">Lade Einstellungen …</p>
        ) : state.status === "error" ? (
          <Notice tone="danger" icon={AlertTriangle}>
            Einstellungen konnten nicht geladen werden: {state.error}
          </Notice>
        ) : section === "account" ? (
          <AccountSection data={state.data} userName={userName} demo={demo} />
        ) : section === "sessions" ? (
          <SessionsSection
            data={state.data}
            demo={demo}
            onSignOut={onSignOut}
            onChanged={refresh}
          />
        ) : section === "accounts" ? (
          <AccountsSection data={state.data} userName={userName} demo={demo} onChanged={refresh} />
        ) : (
          <BasecampSection data={state.data} />
        )}
      </div>
    </>
  );
}
