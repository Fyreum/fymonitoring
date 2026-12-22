import {
  AlertTriangle,
  Check,
  CircleCheck,
  KeyRound,
  LogOut,
  Minus,
  Monitor,
  Moon,
  Palette,
  Plus,
  Server,
  Smartphone,
  Sun,
  Terminal,
  Trash2,
  User,
  Users,
  type LucideIcon,
} from "lucide-react";
import { useState, type ReactNode } from "react";

import {
  AddAccountDialog,
  ChangePasswordDialog,
  DEMO_HINT,
  DeleteAccountDialog,
  ResetPasswordDialog,
} from "../components/AccountDialogs";
import { Button, Card, CardHeader, CommandBlock, Notice, Segmented } from "../components/ui";
import { api, type ApiAccount, type ApiSessionEntry, type ApiUser } from "../data/api";
import type { Mode } from "../data/basecamp";
import { DEMO_USER } from "../data/mockSettings";
import { describeUserAgent, useSettings, type SettingsData } from "../data/useSettings";
import { errorText } from "../data/validation";
import { formatBytes, formatDate, formatDateTime, formatDuration, formatRelative } from "../format";
import { useTheme, type ThemePreference } from "../theme";

interface Props {
  mode: Mode;
  /** Angemeldetes Konto; null im Demo-Modus */
  user: ApiUser | null;
  onSignOut: () => Promise<void>;
}

const SECTIONS: { id: string; label: string; icon: LucideIcon }[] = [
  { id: "konto", label: "Konto", icon: User },
  { id: "sitzungen", label: "Sitzungen", icon: Monitor },
  { id: "konten", label: "Konten", icon: Users },
  { id: "basecamp", label: "Basecamp", icon: Server },
  { id: "darstellung", label: "Darstellung", icon: Palette },
];

export function SettingsPage({ mode, user, onSignOut }: Props) {
  const { state, refresh } = useSettings(mode);
  const demo = mode.kind === "demo";
  const userName = user?.name ?? DEMO_USER.name;

  return (
    <>
      <div className="mb-2">
        <p className="eyebrow">
          Angemeldet als {userName}
          {demo && " · Demo-Daten"}
        </p>
        <h1 className="mt-2 text-[26px] leading-tight font-semibold tracking-[-0.02em] sm:text-[28px]">
          Einstellungen
        </h1>
      </div>

      <div className="grid grid-cols-1 gap-6 lg:grid-cols-[200px_minmax(0,1fr)] lg:gap-8">
        <nav aria-label="Abschnitte" className="hidden lg:block">
          <ul className="sticky top-[84px] flex flex-col gap-0.5">
            {SECTIONS.map(({ id, label, icon: Icon }) => (
              <li key={id}>
                <a
                  href={`#${id}`}
                  className="flex h-9 items-center gap-2.5 rounded-full px-3.5 text-sm font-medium text-fg-secondary transition-colors duration-150 hover:bg-surface-hover hover:text-fg"
                >
                  <Icon className="size-4" strokeWidth={1.75} aria-hidden="true" />
                  {label}
                </a>
              </li>
            ))}
          </ul>
        </nav>

        <div className="flex max-w-[880px] min-w-0 flex-col gap-3 sm:gap-4">
          {state.status === "loading" && (
            <p className="py-16 text-center text-sm text-fg-secondary">Lade Einstellungen …</p>
          )}
          {state.status === "error" && (
            <Notice tone="danger" icon={AlertTriangle}>
              Einstellungen konnten nicht geladen werden: {state.error}
            </Notice>
          )}
          {state.status === "ready" && (
            <>
              <AccountSection data={state.data} userName={userName} demo={demo} />
              <SessionsSection
                data={state.data}
                demo={demo}
                onSignOut={onSignOut}
                onChanged={refresh}
              />
              <AccountsSection
                data={state.data}
                userName={userName}
                demo={demo}
                onChanged={refresh}
              />
              <BasecampSection data={state.data} />
            </>
          )}
          <AppearanceSection />
        </div>
      </div>
    </>
  );
}

function Section({
  id,
  children,
  className = "",
}: {
  id: string;
  children: ReactNode;
  className?: string;
}) {
  return (
    <Card id={id} aria-labelledby={`${id}-title`} className={`scroll-mt-24 ${className}`}>
      {children}
    </Card>
  );
}

function SectionTitle({ id, title }: { id: string; title: string }) {
  return <span id={`${id}-title`}>{title}</span>;
}

type Fact = [label: string, value: ReactNode, hint?: ReactNode];

/** Definitionsliste wie in den Scout-Details; mobil zweispaltig, `wide` (z. B. Pfade) ganz breit. */
function Facts({ rows, wide = [] }: { rows: Fact[]; wide?: string[] }) {
  return (
    <dl className="grid grid-cols-2 gap-x-6 gap-y-4 text-sm sm:gap-x-8">
      {rows.map(([label, value, hint]) => (
        <div
          key={label}
          className={`flex min-w-0 flex-col gap-0.5 ${wide.includes(label) ? "max-sm:col-span-2" : ""}`}
        >
          <dt className="text-xs text-fg-muted">{label}</dt>
          <dd className="min-w-0 text-fg">{value}</dd>
          {hint && <dd className="text-xs text-fg-muted">{hint}</dd>}
        </div>
      ))}
    </dl>
  );
}

/** Meta-Zeile unter einem Listeneintrag; Teile durch „·“ getrennt */
function MetaLine({ parts: all }: { parts: ReactNode[] }) {
  const parts = all.filter(Boolean);
  return (
    <p className="mt-0.5 flex flex-wrap gap-x-1.5 text-xs text-fg-secondary">
      {parts.map((part, i) => (
        <span key={i} className="inline-flex gap-x-1.5">
          {i > 0 && (
            <span className="text-fg-muted" aria-hidden="true">
              ·
            </span>
          )}
          {part}
        </span>
      ))}
    </p>
  );
}

function Mono({ children, className = "" }: { children: ReactNode; className?: string }) {
  return <span className={`font-mono text-[13px] ${className}`}>{children}</span>;
}

/** Konfigurationsschlüssel als Hinweis, wo sich ein Wert ändern lässt */
function ConfigKey({ name }: { name: string }) {
  return (
    <>
      basecamp.toml: <code className="font-mono">{name}</code>
    </>
  );
}

// ---------------------------------------------------------------------------------------------
// Konto

function AccountSection({
  data,
  userName,
  demo,
}: {
  data: SettingsData;
  userName: string;
  demo: boolean;
}) {
  const [open, setOpen] = useState(false);
  const me = data.accounts.find((a) => a.current);
  return (
    <Section id="konto" className="flex flex-col gap-5">
      <CardHeader
        title={<SectionTitle id="konto" title="Konto" />}
        subtitle="Name und Passwort des angemeldeten Kontos."
        actions={
          <Button compact onClick={() => setOpen(true)}>
            <KeyRound className="size-4" aria-hidden="true" />
            Passwort ändern
          </Button>
        }
      />
      <Facts
        rows={[
          ["Benutzername", userName],
          ["Angelegt", me ? formatDate(me.created_ms) : "unbekannt"],
          [
            "Passwort geändert",
            me ? (
              <span title={formatDateTime(me.password_changed_ms)}>
                {me.password_changed_ms === me.created_ms
                  ? "noch nie"
                  : formatRelative(me.password_changed_ms, data.nowMs)}
              </span>
            ) : (
              "unbekannt"
            ),
          ],
        ]}
      />
      <ChangePasswordDialog
        userName={userName}
        open={open}
        onClose={() => setOpen(false)}
        demo={demo}
      />
    </Section>
  );
}

// ---------------------------------------------------------------------------------------------
// Sitzungen

type Feedback = { tone: "info" | "danger"; text: string } | null;

function SessionsSection({
  data,
  demo,
  onSignOut,
  onChanged,
}: {
  data: SettingsData;
  demo: boolean;
  onSignOut: () => Promise<void>;
  onChanged: () => void;
}) {
  const [busy, setBusy] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<Feedback>(null);
  const others = data.sessions.filter((s) => !s.current).length;

  async function run(key: string, action: () => Promise<string | null>) {
    if (demo) {
      setFeedback({ tone: "info", text: DEMO_HINT });
      return;
    }
    setBusy(key);
    setFeedback(null);
    try {
      const done = await action();
      if (done) setFeedback({ tone: "info", text: done });
      onChanged();
    } catch (err) {
      setFeedback({ tone: "danger", text: errorText(err) });
    } finally {
      setBusy(null);
    }
  }

  const endSession = (s: ApiSessionEntry) =>
    s.current
      ? run(s.id, async () => {
          await onSignOut();
          return null;
        })
      : run(s.id, async () => {
          await api.endSession(s.id);
          return "Sitzung beendet.";
        });

  const endOthers = () =>
    run("others", async () => {
      const { ended } = await api.endOtherSessions();
      return ended === 1 ? "1 Sitzung beendet." : `${ended} Sitzungen beendet.`;
    });

  return (
    <Section id="sitzungen" className="flex flex-col gap-4">
      <CardHeader
        title={<SectionTitle id="sitzungen" title="Sitzungen" />}
        subtitle="Wo dieses Konto angemeldet ist. Ohne Aktivität enden Sitzungen nach 30 Tagen."
        actions={
          <Button compact onClick={endOthers} disabled={others === 0 || busy != null}>
            <LogOut className="size-4" aria-hidden="true" />
            Alle anderen abmelden
          </Button>
        }
      />
      {feedback && (
        <Notice
          tone={feedback.tone}
          icon={feedback.tone === "danger" ? AlertTriangle : demo ? undefined : CircleCheck}
        >
          {feedback.text}
        </Notice>
      )}
      <ul className="-mx-4 flex flex-col sm:-mx-5">
        {data.sessions.map((s) => (
          <SessionRow
            key={s.id}
            session={s}
            nowMs={data.nowMs}
            busy={busy === s.id}
            disabled={busy != null}
            onEnd={() => endSession(s)}
          />
        ))}
      </ul>
    </Section>
  );
}

function SessionRow({
  session: s,
  nowMs,
  busy,
  disabled,
  onEnd,
}: {
  session: ApiSessionEntry;
  nowMs: number;
  busy: boolean;
  disabled: boolean;
  onEnd: () => void;
}) {
  const agent = describeUserAgent(s.user_agent);
  const Icon = s.user_agent?.startsWith("curl/") ? Terminal : agent.mobile ? Smartphone : Monitor;
  return (
    <li className="flex items-center gap-3 border-t border-border px-4 py-3 sm:px-5">
      <span className="grid size-9 shrink-0 place-items-center rounded-full bg-surface-raised text-fg-secondary">
        <Icon className="size-4" strokeWidth={1.75} aria-hidden="true" />
      </span>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <span className="truncate text-sm font-medium" title={s.user_agent ?? undefined}>
            {agent.label}
          </span>
          {s.current && (
            <span className="rounded-full bg-success/15 px-2 py-0.5 text-[11px] font-medium text-success-fg">
              Diese Sitzung
            </span>
          )}
        </div>
        <MetaLine
          parts={[
            s.ip && <span className="font-mono">{s.ip}</span>,
            <span title={formatDateTime(s.created_ms)}>
              angemeldet {formatRelative(s.created_ms, nowMs)}
            </span>,
            !s.current && (
              <span title={formatDateTime(s.last_seen_ms)}>
                zuletzt aktiv {formatRelative(s.last_seen_ms, nowMs)}
              </span>
            ),
          ]}
        />
      </div>
      <Button
        compact
        variant="ghost"
        onClick={onEnd}
        disabled={disabled}
        aria-label={s.current ? "Diese Sitzung abmelden" : `${agent.label} abmelden`}
        className="max-sm:!px-2.5"
      >
        <LogOut className={`size-4 ${busy ? "animate-pulse" : ""}`} aria-hidden="true" />
        <span className="max-sm:sr-only">Abmelden</span>
      </Button>
    </li>
  );
}

// ---------------------------------------------------------------------------------------------
// Konten

function AccountsSection({
  data,
  userName,
  demo,
  onChanged,
}: {
  data: SettingsData;
  userName: string;
  demo: boolean;
  onChanged: () => void;
}) {
  const [adding, setAdding] = useState(false);
  const [resetting, setResetting] = useState<ApiAccount | null>(null);
  const [deleting, setDeleting] = useState<ApiAccount | null>(null);
  return (
    <Section id="konten" className="flex flex-col gap-4">
      <CardHeader
        title={<SectionTitle id="konten" title="Konten" />}
        subtitle="Alle Konten haben dieselben Rechte. Das eigene Konto kann nur ein anderes löschen."
        actions={
          <Button compact onClick={() => setAdding(true)}>
            <Plus className="size-4" aria-hidden="true" />
            Konto hinzufügen
          </Button>
        }
      />
      <ul className="-mx-4 flex flex-col sm:-mx-5">
        {data.accounts.map((account) => (
          <AccountRow
            key={account.name}
            account={account}
            nowMs={data.nowMs}
            onReset={() => setResetting(account)}
            onDelete={() => setDeleting(account)}
          />
        ))}
      </ul>
      <p className="text-xs text-fg-muted">
        Auf dem Server:{" "}
        <code className="font-mono text-fg-secondary">fybasecamp user add|passwd|remove|list</code>{" "}
        – auch ohne Anmeldung, etwa wenn alle Passwörter vergessen sind.
      </p>
      <AddAccountDialog
        open={adding}
        onClose={() => setAdding(false)}
        demo={demo}
        userName={userName}
        onChanged={onChanged}
      />
      <ResetPasswordDialog
        account={resetting}
        onClose={() => setResetting(null)}
        demo={demo}
        userName={userName}
        onChanged={onChanged}
      />
      <DeleteAccountDialog
        account={deleting}
        onClose={() => setDeleting(null)}
        demo={demo}
        userName={userName}
        onChanged={onChanged}
      />
    </Section>
  );
}

function AccountRow({
  account: a,
  nowMs,
  onReset,
  onDelete,
}: {
  account: ApiAccount;
  nowMs: number;
  onReset: () => void;
  onDelete: () => void;
}) {
  const initial = [...a.name][0]?.toUpperCase() ?? "?";
  const sessions =
    a.sessions === 0 ? "keine Sitzung" : a.sessions === 1 ? "1 Sitzung" : `${a.sessions} Sitzungen`;
  return (
    <li className="flex items-center gap-3 border-t border-border px-4 py-3 sm:px-5">
      <span
        className="grid size-9 shrink-0 place-items-center rounded-full bg-surface-raised text-sm font-semibold"
        aria-hidden="true"
      >
        {initial}
      </span>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <span className="truncate text-sm font-medium">{a.name}</span>
          {a.current && (
            <span className="rounded-full bg-surface-raised px-2 py-0.5 text-[11px] font-medium text-fg-secondary">
              Angemeldet
            </span>
          )}
        </div>
        <MetaLine
          parts={[
            <span>angelegt {formatDate(a.created_ms)}</span>,
            <span>{sessions}</span>,
            a.last_seen_ms != null && (
              <span title={formatDateTime(a.last_seen_ms)}>
                aktiv {formatRelative(a.last_seen_ms, nowMs)}
              </span>
            ),
          ]}
        />
      </div>
      {!a.current && (
        <div className="flex shrink-0 gap-1">
          <Button
            compact
            variant="ghost"
            onClick={onReset}
            aria-label={`Passwort für ${a.name} setzen`}
            title="Passwort setzen"
            className="!px-2.5"
          >
            <KeyRound className="size-4" aria-hidden="true" />
          </Button>
          <Button
            compact
            variant="danger-ghost"
            onClick={onDelete}
            aria-label={`Konto ${a.name} löschen`}
            title="Konto löschen"
            className="!px-2.5"
          >
            <Trash2 className="size-4" aria-hidden="true" />
          </Button>
        </div>
      )}
    </li>
  );
}

// ---------------------------------------------------------------------------------------------
// Basecamp

function BasecampSection({ data }: { data: SettingsData }) {
  const { info, config } = data;
  const available = new Set(info.scout_targets);
  const signed = new Map(info.scout_releases.map((r) => [r.target, r.build]));
  return (
    <Section id="basecamp" className="flex flex-col gap-5">
      <CardHeader
        title={<SectionTitle id="basecamp" title="Basecamp" />}
        subtitle={
          config.config_file ? (
            <>
              Werte aus <Mono className="text-xs break-all">{config.config_path}</Mono>; Änderungen
              wirken nach einem Neustart des Basecamps.
            </>
          ) : (
            <>
              Keine Konfigurationsdatei unter{" "}
              <Mono className="text-xs break-all">{config.config_path}</Mono>, es gelten die
              Standardwerte. Änderungen dort wirken nach einem Neustart.
            </>
          )
        }
      />

      <div className="flex flex-col gap-1.5">
        <p className="text-xs text-fg-muted">Fingerprint</p>
        <CommandBlock command={info.fingerprint} copyLabel="Fingerprint kopieren" />
        <p className="text-xs text-fg-secondary">
          Für <code className="font-mono">fyscout trust &lt;fingerprint&gt; [--readonly]</code> auf
          Servern, deren Scout schon einem anderen Basecamp vertraut.
        </p>
      </div>

      <Facts
        rows={[
          ["Version", <Mono>b{info.build}</Mono>],
          ["Protokoll", <Mono>{info.protocol}</Mono>],
          [
            "Abfragetakt",
            `alle ${formatDuration(info.poll_interval_secs)}`,
            <ConfigKey name="poll_interval_secs" />,
          ],
          ["Rohwerte", formatDays(config.retention_days), <ConfigKey name="retention_days" />],
          [
            "Minutenwerte",
            formatDays(config.retention_minute_days),
            <ConfigKey name="retention_minute_days" />,
          ],
          [
            "Stundenwerte",
            formatDays(config.retention_hour_days),
            <ConfigKey name="retention_hour_days" />,
          ],
          [
            "Scout-Updates",
            info.auto_update_scouts ? "Automatisch" : "Manuell (Detailseite)",
            <ConfigKey name="auto_update_scouts" />,
          ],
          ["Adresse", <Mono>{config.listen}</Mono>, <ConfigKey name="listen" />],
          [
            "HTTPS",
            config.tls === "files" ? (
              <Mono className="break-all">{config.tls_cert}</Mono>
            ) : config.tls === "self_signed" ? (
              "Selbstsigniert"
            ) : (
              "Aus (Proxy davor oder nur lokal)"
            ),
            <ConfigKey name={config.tls === "self_signed" ? "tls_self_signed" : "tls_cert"} />,
          ],
          [
            "Datenverzeichnis",
            <Mono className="break-all">{config.data_dir}</Mono>,
            <ConfigKey name="data_dir" />,
          ],
          [
            "Datenbank",
            config.database_bytes != null ? formatBytes(config.database_bytes) : "unbekannt",
          ],
        ]}
        wide={["Datenverzeichnis", "HTTPS"]}
      />

      <div className="flex flex-col gap-2">
        <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5">
          <p className="text-xs text-fg-muted">Scout-Binaries für den Installer</p>
          <p className="text-xs text-fg-muted">
            <Mono className="text-xs break-all text-fg-secondary">{config.scout_dir}</Mono> ·{" "}
            <ConfigKey name="scout_dir" />
          </p>
        </div>
        <ul className="flex flex-col gap-1.5">
          {config.known_scout_targets.map((target) => {
            const ok = available.has(target);
            return (
              <li
                key={target}
                className="flex items-center justify-between gap-3 rounded-xl bg-surface-raised px-3.5 py-2.5"
              >
                <Mono className="min-w-0 truncate">{target}</Mono>
                <span
                  className={`inline-flex shrink-0 items-center gap-1.5 text-xs font-medium ${
                    ok ? "text-success-fg" : "text-fg-muted"
                  }`}
                >
                  {ok ? (
                    <Check className="size-3.5" aria-hidden="true" />
                  ) : (
                    <Minus className="size-3.5" aria-hidden="true" />
                  )}
                  {!ok
                    ? "fehlt"
                    : signed.has(target)
                      ? `signiert · b${signed.get(target)}`
                      : "unsigniert"}
                </span>
              </li>
            );
          })}
        </ul>
      </div>
    </Section>
  );
}

// ---------------------------------------------------------------------------------------------
// Darstellung

function AppearanceSection() {
  const { preference, setPreference } = useTheme();
  return (
    <Section id="darstellung" className="flex flex-col gap-4">
      <CardHeader title={<SectionTitle id="darstellung" title="Darstellung" />} />
      <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <div>
          <p className="text-sm font-medium">Farbschema</p>
          <p className="mt-0.5 text-[13px] text-fg-secondary">
            „Auto“ folgt dem Betriebssystem. Gilt für diesen Browser.
          </p>
        </div>
        <Segmented<ThemePreference>
          label="Farbschema"
          value={preference}
          onChange={setPreference}
          options={[
            { value: "auto", label: <ThemeOption icon={Monitor}>Auto</ThemeOption> },
            { value: "light", label: <ThemeOption icon={Sun}>Hell</ThemeOption> },
            { value: "dark", label: <ThemeOption icon={Moon}>Dunkel</ThemeOption> },
          ]}
        />
      </div>
    </Section>
  );
}

function ThemeOption({ icon: Icon, children }: { icon: LucideIcon; children: ReactNode }) {
  return (
    <>
      <Icon className="size-4" aria-hidden="true" />
      {children}
    </>
  );
}

/** Aufbewahrungsdauer: „1 Tag“, „30 Tage“, ab einem Jahr in Jahren, wenn glatt */
function formatDays(days: number): string {
  if (days === 1) return "1 Tag";
  if (days >= 365 && days % 365 === 0) {
    const years = days / 365;
    return years === 1 ? "1 Jahr" : `${years} Jahre`;
  }
  return `${days} Tage`;
}
