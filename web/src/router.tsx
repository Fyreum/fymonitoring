// Minimaler Router für die wenigen Seiten der UI. Das Basecamp liefert für jeden unbekannten
// Pfad index.html aus (SPA-Fallback), Vite im Dev-Modus ebenso.

import { useMemo, useSyncExternalStore, type ComponentPropsWithoutRef } from "react";

export type Route =
  | { page: "overview" }
  | { page: "scouts" }
  | { page: "scout"; id: string }
  | { page: "alerts" }
  | { page: "settings" }
  | { page: "notFound" };

const NAVIGATE_EVENT = "fy:navigate";

function parse(pathname: string): Route {
  if (pathname === "/" || pathname === "") return { page: "overview" };
  if (/^\/scouts\/?$/.test(pathname)) return { page: "scouts" };
  if (/^\/settings\/?$/.test(pathname)) return { page: "settings" };
  const scout = /^\/scouts\/([^/]+)\/?$/.exec(pathname);
  if (scout) return { page: "scout", id: decodeURIComponent(scout[1]) };
  if (/^\/alerts\/?$/.test(pathname)) return { page: "alerts" };
  return { page: "notFound" };
}

function subscribe(onChange: () => void): () => void {
  window.addEventListener("popstate", onChange);
  window.addEventListener(NAVIGATE_EVENT, onChange);
  return () => {
    window.removeEventListener("popstate", onChange);
    window.removeEventListener(NAVIGATE_EVENT, onChange);
  };
}

export function useRoute(): Route {
  const pathname = useSyncExternalStore(subscribe, () => window.location.pathname);
  return useMemo(() => parse(pathname), [pathname]);
}

export const paths = {
  overview: () => "/",
  /** `query` ohne „?“, z. B. aus `URLSearchParams.toString()` */
  scouts: (query = "") => (query ? `/scouts?${query}` : "/scouts"),
  scout: (id: string) => `/scouts/${encodeURIComponent(id)}`,
  alerts: () => "/alerts",
  settings: () => "/settings",
};

function demoForced(): boolean {
  return new URLSearchParams(window.location.search).has("demo");
}

/** Hängt `demo` an die Query an, solange die UI im erzwungenen Demo-Modus läuft. */
function withSearch(path: string): string {
  if (!demoForced()) return path;
  return path.includes("?") ? `${path}&demo` : `${path}?demo`;
}

/**
 * Wohin der Zurück-Link einer Unterseite führt; liegt im History-Eintrag und übersteht damit
 * Neuladen sowie Vor/Zurück.
 */
export interface BackTarget {
  to: string;
  label: string;
}

interface HistoryState {
  back?: BackTarget;
}

export function navigate(
  path: string,
  { replace = false, back }: { replace?: boolean; back?: BackTarget } = {},
) {
  const url = withSearch(path);
  const state: HistoryState | null = back ? { back } : null;
  if (replace) window.history.replaceState(state, "", url);
  else window.history.pushState(state, "", url);
  window.dispatchEvent(new Event(NAVIGATE_EVENT));
  window.scrollTo(0, 0);
}

/** Zurück-Ziel des aktuellen History-Eintrags, sonst `fallback`. */
export function useBackTarget(fallback: BackTarget): BackTarget {
  const to = useSyncExternalStore(
    subscribe,
    () => (window.history.state as HistoryState | null)?.back?.to ?? null,
  );
  const label = useSyncExternalStore(
    subscribe,
    () => (window.history.state as HistoryState | null)?.back?.label ?? null,
  );
  return to != null && label != null ? { to, label } : fallback;
}

/** Query der aktuellen URL ohne den Demo-Schalter. */
export function useSearchParams(): URLSearchParams {
  const search = useSyncExternalStore(subscribe, () => window.location.search);
  return useMemo(() => {
    const params = new URLSearchParams(search);
    params.delete("demo");
    return params;
  }, [search]);
}

/**
 * Ersetzt die Query der aktuellen Seite, ohne einen History-Eintrag anzulegen: Filter sollen
 * Neuladen und Zurück überstehen, aber „Zurück“ nicht durch jede Filteränderung führen.
 */
export function setSearchParams(params: URLSearchParams) {
  const query = params.toString();
  const url = withSearch(query ? `${window.location.pathname}?${query}` : window.location.pathname);
  if (url === window.location.pathname + window.location.search) return;
  window.history.replaceState(window.history.state, "", url);
  window.dispatchEvent(new Event(NAVIGATE_EVENT));
}

/** Link für interne Seiten; Strg/Cmd-Klick und mittlere Maustaste öffnen wie gewohnt einen Tab. */
export function Link({
  to,
  back,
  onClick,
  ...rest
}: ComponentPropsWithoutRef<"a"> & { to: string; back?: BackTarget }) {
  return (
    <a
      href={withSearch(to)}
      onClick={(e) => {
        onClick?.(e);
        if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey) return;
        if (e.altKey || rest.target) return;
        e.preventDefault();
        navigate(to, { back });
      }}
      {...rest}
    />
  );
}
