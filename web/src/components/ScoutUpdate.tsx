// Remote-Update eines Scouts auf der Detailseite: Hinweis „Update verfügbar“, Knopf, Fortschritt
// und Ergebnis. Der Scout prüft die Signatur selbst, installiert und startet neu; ob der neue
// Build läuft, zeigt erst die nächste Abfrage des Basecamps.

import {
  AlertTriangle,
  CircleArrowUp,
  CircleCheck,
  LoaderCircle,
  type LucideIcon,
} from "lucide-react";
import { useState, type ReactNode } from "react";

import { api } from "../data/api";
import type { Mode } from "../data/basecamp";
import {
  updateInProgress,
  type ScoutDetail,
  type ScoutStatus,
  type UpdateBlocker,
} from "../data/model";
import { errorText } from "../data/validation";
import { Button, CommandBlock } from "./ui";

/** So lange bleibt „Aktualisiert auf bN“ nach einem gelungenen Update sichtbar. */
const SHOW_DONE_MS = 15 * 60_000;

const BLOCKER_TEXT: Record<UpdateBlocker, string> = {
  read_only:
    "Dieses Basecamp darf den Scout nur lesen – er wurde mit --readonly verbunden. Remote-Updates erlaubt dieser Befehl auf dem Server:",
  disabled:
    "Remote-Updates sind am Scout abgeschaltet (allow_updates = false in /etc/fyscout/config.toml). Nach dem Einschalten den Dienst neu starten: systemctl restart fyscout.",
  no_key:
    "Der Scout wurde ohne Update-Schlüssel gebaut und nimmt keine Updates an. Einmal mit dem Installer aus „Scout hinzufügen“ neu installieren, danach geht es per Knopfdruck.",
  key_mismatch:
    "Der Scout erwartet Updates mit einem anderen Signaturschlüssel, als die Scout-Builds dieses Basecamps tragen. Einmal mit dem Installer aus „Scout hinzufügen“ neu installieren.",
};

type Tone = "info" | "warning" | "success" | "danger";

const TONE: Record<Tone, { box: string; icon: string }> = {
  info: { box: "bg-surface-raised", icon: "text-fg-secondary" },
  warning: { box: "bg-warning/12", icon: "text-warning-fg" },
  success: { box: "bg-success/12", icon: "text-success-fg" },
  danger: { box: "bg-danger/10", icon: "text-danger-fg" },
};

function Panel({
  tone,
  icon: Icon,
  spin = false,
  title,
  children,
  action,
}: {
  tone: Tone;
  icon: LucideIcon;
  spin?: boolean;
  title: ReactNode;
  children?: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div
      role="status"
      className={`flex flex-col gap-3 rounded-tile p-4 text-sm sm:flex-row sm:items-start sm:justify-between ${TONE[tone].box}`}
    >
      <div className="flex min-w-0 items-start gap-3">
        <Icon
          className={`mt-0.5 size-5 shrink-0 ${TONE[tone].icon} ${spin ? "animate-spin" : ""}`}
          aria-hidden="true"
        />
        <div className="flex min-w-0 flex-col gap-1">
          <p className="font-medium text-fg">{title}</p>
          {children}
        </div>
      </div>
      {action && <div className="shrink-0 self-end sm:self-start">{action}</div>}
    </div>
  );
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

type Phase = "idle" | "sending" | "demoRestart" | "demoDone";

export function ScoutUpdate({
  mode,
  detail,
  status,
  nowMs,
  onChanged,
}: {
  mode: Mode;
  detail: ScoutDetail;
  status: ScoutStatus;
  nowMs: number;
  onChanged: () => void;
}) {
  const { scout } = detail;
  const u = scout.update;
  const demo = mode.kind === "demo";
  const [phase, setPhase] = useState<Phase>("idle");
  const [sendError, setSendError] = useState<string | null>(null);

  const available = u.availableBuild;
  const offline = status === "offline";
  const canUpdate = available != null && u.blocker == null && !offline;
  const target = u.targetBuild ?? available;

  async function start() {
    setSendError(null);
    setPhase("sending");
    if (demo) {
      await sleep(1500);
      setPhase("demoRestart");
      await sleep(3000);
      setPhase("demoDone");
      return;
    }
    try {
      await api.updateNow(Number(scout.id));
    } catch (err) {
      setSendError(errorText(err));
    }
    setPhase("idle");
    onChanged();
  }

  const updateButton = (label: string) => (
    <Button compact variant="primary" onClick={start} disabled={!canUpdate}>
      <CircleArrowUp className="size-4" aria-hidden="true" />
      {label}
    </Button>
  );

  if (phase === "sending" || (u.state === "running" && updateInProgress(u, nowMs))) {
    return (
      <Panel tone="info" icon={LoaderCircle} spin title={`Update auf b${target} wird übertragen …`}>
        <p className="text-fg-secondary">
          Der Scout prüft Signatur, Architektur und Build, bevor er das neue Binary installiert.
        </p>
      </Panel>
    );
  }

  if (phase === "demoRestart" || (u.state === "sent" && updateInProgress(u, nowMs))) {
    return (
      <Panel
        tone="info"
        icon={LoaderCircle}
        spin
        title={`b${target} ist installiert, der Scout startet neu …`}
      >
        <p className="text-fg-secondary">
          Die nächste Abfrage zeigt den neuen Build. Stürzt er wiederholt ab, stellt der Scout den
          bisherigen von selbst wieder her.
        </p>
      </Panel>
    );
  }

  if (phase === "demoDone") {
    return (
      <Panel tone="success" icon={CircleCheck} title={`Aktualisiert auf b${available}`}>
        <p className="text-fg-secondary">
          Demo-Modus: Ohne laufendes Basecamp wurde nichts eingespielt.
        </p>
      </Panel>
    );
  }

  const failed = sendError != null || (u.state === "failed" && available != null);
  if (failed) {
    const rolledBack = sendError == null && u.failedBuild != null && u.failedBuild === target;
    return (
      <Panel
        tone="danger"
        icon={AlertTriangle}
        title={
          rolledBack
            ? `Update auf b${target} zurückgerollt`
            : `Update auf b${target} fehlgeschlagen`
        }
        action={available != null && updateButton("Erneut versuchen")}
      >
        <p className="font-mono text-xs break-words text-danger-fg">{sendError ?? u.error}</p>
        {rolledBack && (
          <p className="text-fg-secondary">
            Den Grund nennt das Journal auf dem Server:{" "}
            <code className="font-mono">journalctl -u fyscout</code>
          </p>
        )}
        <Blocked detail={detail} mode={mode} offline={offline} />
      </Panel>
    );
  }

  if (available == null) {
    const recentlyDone =
      u.state === "done" && u.changedMs != null && nowMs - u.changedMs < SHOW_DONE_MS;
    return recentlyDone ? (
      <Panel tone="success" icon={CircleCheck} title={`Aktualisiert auf b${scout.build}`} />
    ) : null;
  }

  const auto = mode.kind === "live" && mode.info.auto_update_scouts && u.blocker == null;
  return (
    <Panel
      tone="warning"
      icon={CircleArrowUp}
      title={`Update auf b${available} verfügbar`}
      action={updateButton("Jetzt aktualisieren")}
    >
      <p className="text-fg-secondary">
        Der Scout läuft mit b{scout.build}.
        {canUpdate &&
          (auto
            ? " Das Basecamp spielt das Update beim nächsten Abruf automatisch ein."
            : " Er prüft die Signatur, installiert und startet neu; kommt der neue Build nicht hoch, kehrt er zum bisherigen zurück.")}
      </p>
      <Blocked detail={detail} mode={mode} offline={offline} />
    </Panel>
  );
}

/** Warum der Knopf gesperrt ist – mit dem, was dagegen hilft. */
function Blocked({ detail, mode, offline }: { detail: ScoutDetail; mode: Mode; offline: boolean }) {
  const blocker = detail.scout.update.blocker;
  if (blocker == null) {
    return offline ? (
      <p className="text-fg-secondary">Nicht möglich, solange der Scout nicht erreichbar ist.</p>
    ) : null;
  }
  const fingerprint = mode.kind === "live" ? mode.info.fingerprint : "sha256:…";
  return (
    <div className="mt-1 flex flex-col gap-2">
      <p className="text-fg-secondary">
        <span className="font-medium text-fg">Nicht möglich:</span> {BLOCKER_TEXT[blocker]}
      </p>
      {blocker === "read_only" && (
        <CommandBlock command={`sudo -u fyscout /opt/fyscout/fyscout trust ${fingerprint}`} />
      )}
    </div>
  );
}
