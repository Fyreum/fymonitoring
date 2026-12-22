import { X } from "lucide-react";
import { useEffect, useId, useRef, type ReactNode } from "react";

interface Props {
  open: boolean;
  onClose: () => void;
  title: ReactNode;
  description?: ReactNode;
  /** Breit und mit fester Höhe, z. B. für die Einstellungen */
  wide?: boolean;
  /** Inhalt, typischerweise `<DialogBody>` und `<DialogFooter>` */
  children: ReactNode;
}

/**
 * Modaler Dialog auf Basis von `<dialog>`: Fokusfalle, Escape und Top-Layer liefert der Browser.
 * Auf Mobil als Bottom-Sheet. Der Inhalt wird nur im offenen Zustand gerendert, sodass
 * Formulare beim nächsten Öffnen frisch beginnen.
 */
export function Dialog({ open, onClose, title, description, wide = false, children }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  const pressedOnBackdrop = useRef(false);
  const titleId = useId();
  const descriptionId = useId();

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      dialog.showModal();
      // Der Browser fokussiert sonst das erste Bedienelement (hier „Schließen“) samt Fokusring.
      dialog.focus();
    }
    if (!open && dialog.open) dialog.close();
  }, [open]);

  return (
    <dialog
      ref={ref}
      tabIndex={-1}
      aria-labelledby={titleId}
      aria-describedby={description ? descriptionId : undefined}
      // React reicht `close` verschachtelter Dialoge nach oben durch; nur das eigene zählt.
      onClose={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      // Nur schließen, wenn Drücken und Loslassen auf dem Hintergrund stattfanden; sonst
      // würde eine Textauswahl, die außerhalb endet, den Dialog schließen.
      onPointerDown={(e) => {
        pressedOnBackdrop.current = e.target === e.currentTarget;
      }}
      onClick={(e) => {
        if (pressedOnBackdrop.current && e.target === e.currentTarget) onClose();
      }}
      className={`m-auto max-h-[calc(100dvh-24px)] w-[calc(100%-24px)] flex-col overflow-hidden rounded-card border border-border bg-surface p-0 text-fg shadow-[var(--overlay-shadow)] outline-none backdrop:bg-black/55 open:flex max-sm:mb-3 max-sm:rounded-tile ${
        wide ? "h-[760px] max-w-[1040px]" : "max-w-[600px]"
      }`}
    >
      {open && (
        <>
          <header className="flex items-start justify-between gap-4 px-5 pt-5 pb-4 sm:px-6 sm:pt-6">
            <div className="min-w-0">
              <h2 id={titleId} className="text-[17px] font-semibold tracking-[-0.01em]">
                {title}
              </h2>
              {description && (
                <p id={descriptionId} className="mt-1 text-[13px] text-fg-secondary">
                  {description}
                </p>
              )}
            </div>
            <button
              type="button"
              onClick={onClose}
              aria-label="Schließen"
              className="-mt-1 -mr-1 grid size-8 shrink-0 place-items-center rounded-full text-fg-muted hover:bg-surface-hover hover:text-fg"
            >
              <X className="size-4" />
            </button>
          </header>
          {children}
        </>
      )}
    </dialog>
  );
}

/** Scrollbarer Inhalt; Kopf und Fußzeile bleiben stehen. */
export function DialogBody({ children }: { children: ReactNode }) {
  return <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-5 sm:px-6">{children}</div>;
}

export function DialogFooter({ children }: { children: ReactNode }) {
  return (
    <footer className="flex flex-wrap items-center justify-end gap-2 border-t border-border px-5 py-4 sm:px-6">
      {children}
    </footer>
  );
}
