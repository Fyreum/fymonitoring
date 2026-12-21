// Minimaler Router für die wenigen Seiten der UI. Das Basecamp liefert für jeden unbekannten
// Pfad index.html aus (SPA-Fallback), Vite im Dev-Modus ebenso.

import { useMemo, useSyncExternalStore, type ComponentPropsWithoutRef } from "react";

export type Route =
  { page: "overview" } | { page: "scout"; id: string } | { page: "alerts" } | { page: "notFound" };

const NAVIGATE_EVENT = "fy:navigate";

function parse(pathname: string): Route {
  if (pathname === "/" || pathname === "") return { page: "overview" };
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
  scout: (id: string) => `/scouts/${encodeURIComponent(id)}`,
  alerts: () => "/alerts",
};

/** Hängt `?demo` an, solange die UI im erzwungenen Demo-Modus läuft. */
function withSearch(path: string): string {
  return new URLSearchParams(window.location.search).has("demo") ? `${path}?demo` : path;
}

export function navigate(path: string, { replace = false } = {}) {
  const url = withSearch(path);
  if (replace) window.history.replaceState(null, "", url);
  else window.history.pushState(null, "", url);
  window.dispatchEvent(new Event(NAVIGATE_EVENT));
  window.scrollTo(0, 0);
}

/** Link für interne Seiten; Strg/Cmd-Klick und mittlere Maustaste öffnen wie gewohnt einen Tab. */
export function Link({ to, onClick, ...rest }: ComponentPropsWithoutRef<"a"> & { to: string }) {
  return (
    <a
      href={withSearch(to)}
      onClick={(e) => {
        onClick?.(e);
        if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey) return;
        if (e.altKey || rest.target) return;
        e.preventDefault();
        navigate(to);
      }}
      {...rest}
    />
  );
}
