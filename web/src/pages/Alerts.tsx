import { BellOff, CircleCheck, LoaderCircle, Pencil, Plus, Send } from "lucide-react";
import { useEffect, useMemo, useState } from "react";

import { ActiveAlertList, EndBadge, SeverityBadge } from "../components/AlertParts";
import { ChannelDialog } from "../components/ChannelDialog";
import { SelectField, Toggle } from "../components/FormFields";
import { RuleDialog } from "../components/RuleDialog";
import { Button, Card, CardHeader, Notice, UnreachableBanner } from "../components/ui";
import {
  alertsApi,
  alertTitle,
  channelKindLabel,
  formatMetricValue,
  formatSpan,
  ruleCondition,
  scopeLabel,
  type Alert,
  type AlertChannel,
  type AlertRule,
} from "../data/alerts";
import type { Mode } from "../data/basecamp";
import {
  HISTORY_PAGE,
  useActiveAlerts,
  useAlertsPage,
  type AlertsPageData,
  type HistoryFilter,
} from "../data/useAlerts";
import { errorText } from "../data/validation";
import { count, formatDateTime, formatRelative } from "../format";
import { Link, paths } from "../router";

type DialogState =
  | { kind: "rule"; rule: AlertRule | null }
  | { kind: "channel"; channel: AlertChannel | null }
  | null;

export function AlertsPage({ mode }: { mode: Mode }) {
  const active = useActiveAlerts();
  const [filter, setFilter] = useState<HistoryFilter>({
    scout: "",
    rule: "",
    limit: HISTORY_PAGE,
  });
  const data = useAlertsPage(mode, filter);
  const [dialog, setDialog] = useState<DialogState>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const demo = mode.kind === "demo";

  // Relative Zeiten („seit 12 Min.“) laufen mit.
  useEffect(() => {
    const t = window.setInterval(() => setNowMs(Date.now()), 30_000);
    return () => window.clearInterval(t);
  }, []);
  useEffect(() => setNowMs(Date.now()), [active.alerts]);

  const changed = () => {
    data.refresh();
    active.refresh();
  };

  return (
    <>
      <div className="mb-2 flex flex-wrap items-end justify-between gap-4">
        <div>
          <p className="eyebrow">
            {data.source === "loading" ? (
              <>Verbinde mit Basecamp …</>
            ) : (
              <>
                {active.alerts.length} aktiv ·{" "}
                {count(data.rules.filter((r) => r.enabled).length, "Regel", "Regeln")} ·{" "}
                {count(data.channels.filter((c) => c.enabled).length, "Kanal", "Kanäle")}
                {demo && " · Demo-Daten"}
              </>
            )}
          </p>
          <h1 className="mt-2 text-[26px] leading-tight font-semibold tracking-[-0.02em] sm:text-[28px]">
            Alarme
          </h1>
        </div>
      </div>

      {(data.error ?? active.error) && <UnreachableBanner error={(data.error ?? active.error)!} />}
      {demo && (
        <Notice tone="info">
          Demo-Modus: Ohne laufendes Basecamp werden keine Änderungen gespeichert.
        </Notice>
      )}

      <Card className="flex flex-col gap-4">
        <CardHeader
          title="Aktive Alarme"
          subtitle="Bestätigen zeigt anderen, dass sich jemand kümmert. Benachrichtigungen laufen weiter."
        />
        {active.alerts.length === 0 ? (
          <p className="flex items-center gap-2 py-4 text-sm text-fg-secondary">
            <CircleCheck className="size-4 text-success-fg" aria-hidden="true" />
            {active.source === "loading" ? "Lade …" : "Keine aktiven Alarme."}
          </p>
        ) : (
          <ActiveAlertList alerts={active.alerts} nowMs={nowMs} demo={demo} />
        )}
      </Card>

      <div className="grid grid-cols-1 gap-3 sm:gap-4 xl:grid-cols-5">
        <RulesCard
          data={data}
          demo={demo}
          className="xl:col-span-3"
          onEdit={(rule) => setDialog({ kind: "rule", rule })}
          onChanged={changed}
        />
        <ChannelsCard
          data={data}
          demo={demo}
          nowMs={nowMs}
          className="xl:col-span-2"
          onEdit={(channel) => setDialog({ kind: "channel", channel })}
        />
      </div>

      <HistoryCard data={data} filter={filter} onFilterChange={setFilter} />

      <RuleDialog
        open={dialog?.kind === "rule"}
        onClose={() => setDialog(null)}
        rule={dialog?.kind === "rule" ? dialog.rule : null}
        scouts={data.scouts}
        demo={demo}
        onSaved={changed}
      />
      <ChannelDialog
        open={dialog?.kind === "channel"}
        onClose={() => setDialog(null)}
        channel={dialog?.kind === "channel" ? dialog.channel : null}
        demo={demo}
        onSaved={changed}
      />
    </>
  );
}

// ---------------------------------------------------------------------------------------------
// Regeln

function RulesCard({
  data,
  demo,
  className,
  onEdit,
  onChanged,
}: {
  data: AlertsPageData;
  demo: boolean;
  className: string;
  onEdit: (rule: AlertRule | null) => void;
  onChanged: () => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const scoutName = useMemo(() => {
    const names = new Map(data.scouts.map((s) => [s.id, s.name]));
    return (id: string) => names.get(id);
  }, [data.scouts]);

  async function toggle(rule: AlertRule, enabled: boolean) {
    setError(null);
    data.setRules((rules) => rules.map((r) => (r.id === rule.id ? { ...r, enabled } : r)));
    if (demo) return;
    try {
      await alertsApi.updateRule(rule.id, { enabled });
      onChanged();
    } catch (e) {
      setError(errorText(e));
      data.setRules((rules) => rules.map((r) => (r.id === rule.id ? rule : r)));
    }
  }

  return (
    <Card className={`flex min-w-0 flex-col gap-4 ${className}`}>
      <CardHeader
        title="Regeln"
        subtitle="Wann ein Alarm ausgelöst wird"
        actions={
          <Button compact onClick={() => onEdit(null)}>
            <Plus className="size-4" aria-hidden="true" />
            Regel
          </Button>
        }
      />
      {error && <Notice tone="danger">{error}</Notice>}
      {data.rules.length === 0 ? (
        <p className="py-4 text-sm text-fg-secondary">
          {data.source === "loading" ? "Lade …" : "Noch keine Regeln."}
        </p>
      ) : (
        <ul className="-mx-2 flex flex-col">
          {data.rules.map((rule) => (
            <li
              key={rule.id}
              className="flex items-center gap-3 rounded-[8px] px-2 py-2.5 transition-colors duration-150 hover:bg-surface-hover"
            >
              <Toggle
                checked={rule.enabled}
                onChange={(enabled) => toggle(rule, enabled)}
                label={`Regel „${rule.name}“ aktiv`}
              />
              <button
                type="button"
                onClick={() => onEdit(rule)}
                className="min-w-0 flex-1 text-left"
              >
                <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <span
                    className={`text-sm font-medium ${rule.enabled ? "text-fg" : "text-fg-muted"}`}
                  >
                    {rule.name}
                  </span>
                  <SeverityBadge severity={rule.severity} />
                  {!rule.notify && (
                    <span title="Ohne Benachrichtigung" className="text-fg-muted">
                      <BellOff className="size-3.5" aria-label="Ohne Benachrichtigung" />
                    </span>
                  )}
                  {rule.active > 0 && rule.enabled && (
                    <span className="rounded-full bg-surface-raised px-2 py-0.5 font-mono text-[11px] text-fg-secondary">
                      {rule.active} aktiv
                    </span>
                  )}
                </span>
                <span className="mt-0.5 line-clamp-2 block text-[13px] text-fg-secondary sm:truncate">
                  {ruleCondition(rule)} · {scopeLabel(rule, scoutName)}
                </span>
              </button>
              <button
                type="button"
                onClick={() => onEdit(rule)}
                aria-label={`Regel „${rule.name}“ bearbeiten`}
                className="grid size-8 shrink-0 place-items-center rounded-full text-fg-muted hover:bg-surface-raised hover:text-fg"
              >
                <Pencil className="size-4" aria-hidden="true" />
              </button>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}

// ---------------------------------------------------------------------------------------------
// Kanäle

type TestResult = { id: number; ok: boolean; message: string } | null;

function ChannelsCard({
  data,
  demo,
  nowMs,
  className,
  onEdit,
}: {
  data: AlertsPageData;
  demo: boolean;
  nowMs: number;
  className: string;
  onEdit: (channel: AlertChannel | null) => void;
}) {
  const [testing, setTesting] = useState<number | null>(null);
  const [result, setResult] = useState<TestResult>(null);
  const [error, setError] = useState<string | null>(null);

  async function toggle(channel: AlertChannel, enabled: boolean) {
    setError(null);
    data.setChannels((list) => list.map((c) => (c.id === channel.id ? { ...c, enabled } : c)));
    if (demo) return;
    try {
      await alertsApi.updateChannel(channel.id, { enabled });
      data.refresh();
    } catch (e) {
      setError(errorText(e));
      data.setChannels((list) => list.map((c) => (c.id === channel.id ? channel : c)));
    }
  }

  async function test(channel: AlertChannel) {
    setResult(null);
    if (demo) {
      setResult({ id: channel.id, ok: false, message: "Im Demo-Modus wird nichts gesendet." });
      return;
    }
    setTesting(channel.id);
    try {
      await alertsApi.testChannel({ id: channel.id });
      setResult({ id: channel.id, ok: true, message: "Testnachricht zugestellt." });
    } catch (e) {
      setResult({ id: channel.id, ok: false, message: errorText(e) });
    }
    setTesting(null);
  }

  return (
    <Card className={`flex min-w-0 flex-col gap-4 ${className}`}>
      <CardHeader
        title="Benachrichtigungen"
        subtitle="Wohin Alarme geschickt werden"
        actions={
          <Button compact onClick={() => onEdit(null)}>
            <Plus className="size-4" aria-hidden="true" />
            Kanal
          </Button>
        }
      />
      {error && <Notice tone="danger">{error}</Notice>}
      {data.channels.length === 0 ? (
        <p className="py-4 text-sm text-fg-secondary">
          {data.source === "loading"
            ? "Lade …"
            : "Noch kein Kanal. Ohne Kanal erscheinen Alarme nur hier in der Web-UI."}
        </p>
      ) : (
        <ul className="-mx-2 flex flex-col">
          {data.channels.map((c) => (
            <li
              key={c.id}
              className="flex flex-col gap-1.5 rounded-[8px] px-2 py-2.5 transition-colors duration-150 hover:bg-surface-hover"
            >
              <div className="flex items-center gap-3">
                <Toggle
                  checked={c.enabled}
                  onChange={(enabled) => toggle(c, enabled)}
                  label={`Kanal „${c.name}“ aktiv`}
                />
                <button
                  type="button"
                  onClick={() => onEdit(c)}
                  className="min-w-0 flex-1 text-left"
                >
                  <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <span
                      className={`text-sm font-medium ${c.enabled ? "text-fg" : "text-fg-muted"}`}
                    >
                      {c.name}
                    </span>
                    <span className="rounded-full bg-surface-raised px-2 py-0.5 text-[11px] font-medium text-fg-secondary">
                      {channelKindLabel(c.kind)}
                    </span>
                    {c.minSeverity === "critical" && (
                      <span className="text-xs text-fg-muted">nur kritische</span>
                    )}
                  </span>
                  <span className="mt-0.5 block truncate font-mono text-xs text-fg-muted">
                    {c.urlMasked}
                  </span>
                </button>
                <Button
                  compact
                  variant="ghost"
                  onClick={() => test(c)}
                  disabled={testing === c.id}
                  aria-label={`Testnachricht an „${c.name}“ senden`}
                  title="Testnachricht senden"
                  className="!px-2.5"
                >
                  {testing === c.id ? (
                    <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />
                  ) : (
                    <Send className="size-4" aria-hidden="true" />
                  )}
                  <span className="hidden sm:inline">Test</span>
                </Button>
              </div>
              <ChannelStatus channel={c} nowMs={nowMs} />
              {result?.id === c.id && (
                <p
                  role="status"
                  className={`pl-[52px] text-xs ${result.ok ? "text-success-fg" : "text-danger-fg"}`}
                >
                  {result.message}
                </p>
              )}
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}

function ChannelStatus({ channel: c, nowMs }: { channel: AlertChannel; nowMs: number }) {
  const failedLast = c.lastErrorMs != null && (c.lastOkMs == null || c.lastErrorMs > c.lastOkMs);
  if (failedLast) {
    return (
      <p className="truncate pl-[52px] text-xs text-danger-fg" title={c.lastError ?? undefined}>
        Zustellung fehlgeschlagen {formatRelative(c.lastErrorMs!, nowMs)}: {c.lastError}
      </p>
    );
  }
  return (
    <p className="pl-[52px] text-xs text-fg-muted">
      {c.lastOkMs != null
        ? `Zuletzt zugestellt ${formatRelative(c.lastOkMs, nowMs)}`
        : "Noch nichts gesendet"}
    </p>
  );
}

// ---------------------------------------------------------------------------------------------
// Verlauf

function HistoryCard({
  data,
  filter,
  onFilterChange,
}: {
  data: AlertsPageData;
  filter: HistoryFilter;
  onFilterChange: (filter: HistoryFilter) => void;
}) {
  const rules = useMemo(
    () => [...data.rules].sort((a, b) => a.name.localeCompare(b.name)),
    [data.rules],
  );
  const set = (patch: Partial<HistoryFilter>) =>
    onFilterChange({ ...filter, limit: HISTORY_PAGE, ...patch });
  return (
    <Card className="flex min-w-0 flex-col gap-4 !p-0">
      <div className="flex flex-col gap-3 px-4 pt-4 sm:px-5 sm:pt-5 lg:flex-row lg:items-start lg:justify-between">
        <CardHeader title="Verlauf" subtitle="Beendete Alarme, neueste zuerst" />
        <div className="flex gap-2">
          <SelectField
            compact
            label="Nach Scout filtern"
            value={filter.scout}
            onChange={(e) => set({ scout: e.target.value })}
            className="w-1/2 lg:w-48"
          >
            <option value="">Alle Scouts</option>
            {data.scouts.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </SelectField>
          <SelectField
            compact
            label="Nach Regel filtern"
            value={filter.rule}
            onChange={(e) => set({ rule: e.target.value })}
            className="w-1/2 lg:w-56"
          >
            <option value="">Alle Regeln</option>
            {rules.map((r) => (
              <option key={r.id} value={String(r.id)}>
                {r.name}
              </option>
            ))}
          </SelectField>
        </div>
      </div>

      {data.history.length === 0 ? (
        <p className="px-5 pt-2 pb-8 text-center text-sm text-fg-secondary">
          {data.source === "loading" ? "Lade …" : "Keine beendeten Alarme für diesen Filter."}
        </p>
      ) : (
        <>
          <HistoryTable alerts={data.history} />
          <ul className="flex flex-col gap-2 px-3 pb-3 md:hidden">
            {data.history.map((a) => (
              <HistoryItem key={a.id} alert={a} />
            ))}
          </ul>
        </>
      )}
      {data.history.length >= filter.limit && (
        <div className="-mt-2 flex justify-center pb-4">
          <Button
            compact
            variant="ghost"
            onClick={() => onFilterChange({ ...filter, limit: filter.limit + HISTORY_PAGE })}
          >
            Ältere laden
          </Button>
        </div>
      )}
    </Card>
  );
}

function peakText(a: Alert): string {
  if (a.metric === "offline")
    return a.value != null ? `${formatSpan(a.value * 60_000)} offline` : "–";
  if (a.metric === "error") return "–";
  return formatMetricValue(a.metric, a.peak);
}

function HistoryTable({ alerts }: { alerts: Alert[] }) {
  return (
    <div className="hidden pb-2 md:block">
      <table className="w-full table-fixed border-collapse text-left text-sm">
        <thead>
          <tr className="eyebrow">
            <th className="w-[34%] py-2 pr-3 pl-5 font-medium">Alarm</th>
            <th className="w-[16%] px-3 py-2 font-medium">Scout</th>
            <th className="px-3 py-2 font-medium">Beginn</th>
            <th className="px-3 py-2 font-medium">Dauer</th>
            <th className="px-3 py-2 font-medium">Spitze</th>
            <th className="w-[19%] py-2 pr-5 pl-3 text-right font-medium">Ende</th>
          </tr>
        </thead>
        <tbody>
          {alerts.map((a) => (
            <tr key={a.id} className="border-t border-border">
              <td className="py-3 pr-3 pl-5">
                <div className="flex min-w-0 items-center gap-2.5">
                  <SeverityDot alert={a} />
                  <div className="min-w-0">
                    <div className="truncate font-medium text-fg" title={a.detail ?? undefined}>
                      {alertTitle(a)}
                    </div>
                    <div className="truncate text-xs text-fg-muted">Regel „{a.ruleName}“</div>
                  </div>
                </div>
              </td>
              <td className="truncate px-3 py-3">
                <Link to={paths.scout(a.scoutId)} className="text-fg-secondary hover:underline">
                  {a.scoutName}
                </Link>
              </td>
              <td className="px-3 py-3 font-mono text-xs text-fg-secondary tabular-nums">
                {formatDateTime(a.startedMs)}
              </td>
              <td className="px-3 py-3 font-mono text-xs text-fg-secondary tabular-nums">
                {formatSpan((a.endedMs ?? a.startedMs) - a.startedMs)}
              </td>
              <td className="px-3 py-3 font-mono text-xs text-fg-secondary tabular-nums">
                {peakText(a)}
              </td>
              <td className="py-3 pr-5 pl-3 text-right">
                <EndBadge reason={a.endReason} />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function SeverityDot({ alert }: { alert: Alert }) {
  return (
    <span
      title={alert.severity === "critical" ? "Kritisch" : "Warnung"}
      className={`size-2 shrink-0 rounded-full ${alert.severity === "critical" ? "bg-danger" : "bg-warning"}`}
    />
  );
}

function HistoryItem({ alert: a }: { alert: Alert }) {
  return (
    <li className="flex flex-col gap-1.5 rounded-tile bg-surface-raised p-3">
      <div className="flex items-start justify-between gap-3">
        <div className="flex min-w-0 items-center gap-2">
          <SeverityDot alert={a} />
          <span className="truncate text-sm font-medium text-fg">{alertTitle(a)}</span>
        </div>
        <EndBadge reason={a.endReason} />
      </div>
      <p className="text-[13px] text-fg-secondary">
        <Link to={paths.scout(a.scoutId)} className="hover:underline">
          {a.scoutName}
        </Link>{" "}
        · Regel „{a.ruleName}“
      </p>
      <p className="font-mono text-xs text-fg-muted tabular-nums">
        {formatDateTime(a.startedMs)} · {formatSpan((a.endedMs ?? a.startedMs) - a.startedMs)} ·
        Spitze {peakText(a)}
      </p>
    </li>
  );
}
