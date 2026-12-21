import {
  createContext,
  useContext,
  useLayoutEffect,
  useMemo,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";

export type ThemePreference = "auto" | "light" | "dark";
export type ResolvedTheme = "light" | "dark";

const STORAGE_KEY = "fy-theme";
const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");

function readPreference(): ThemePreference {
  try {
    const value = localStorage.getItem(STORAGE_KEY);
    if (value === "light" || value === "dark") return value;
  } catch {
    // Speicher nicht verfügbar (z. B. privater Modus) — dann eben Auto.
  }
  return "auto";
}

function writePreference(preference: ThemePreference) {
  try {
    if (preference === "auto") localStorage.removeItem(STORAGE_KEY);
    else localStorage.setItem(STORAGE_KEY, preference);
  } catch {
    // ignorieren
  }
}

function subscribeSystem(onChange: () => void) {
  darkQuery.addEventListener("change", onChange);
  return () => darkQuery.removeEventListener("change", onChange);
}

interface ThemeContextValue {
  preference: ThemePreference;
  resolved: ResolvedTheme;
  setPreference: (preference: ThemePreference) => void;
}

const ThemeContext = createContext<ThemeContextValue | null>(null);

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [preference, setPreferenceState] = useState(readPreference);
  const systemDark = useSyncExternalStore(subscribeSystem, () => darkQuery.matches);
  const resolved: ResolvedTheme =
    preference === "auto" ? (systemDark ? "dark" : "light") : preference;

  // Layout-Effekt: läuft vor den (passiven) Effekten der Kinder, damit Charts
  // beim Neuaufbau bereits die CSS-Variablen des neuen Themes lesen.
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = resolved;
    syncThemeColor(preference === "auto" ? null : cssVar("--bg"));
  }, [preference, resolved]);

  const value = useMemo<ThemeContextValue>(
    () => ({
      preference,
      resolved,
      setPreference: (next) => {
        writePreference(next);
        setPreferenceState(next);
      },
    }),
    [preference, resolved],
  );

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeContextValue {
  const ctx = useContext(ThemeContext);
  if (!ctx) throw new Error("useTheme muss innerhalb von <ThemeProvider> verwendet werden");
  return ctx;
}

/**
 * Farbe der Browser-/App-Leiste (`theme-color`). index.html enthält je einen Eintrag für Hell
 * und Dunkel (per `media`); bei „Auto“ gelten diese, sonst beide in der Farbe des gewählten Themes.
 */
function syncThemeColor(color: string | null) {
  for (const meta of document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')) {
    meta.dataset.color ??= meta.content;
    meta.content = color || meta.dataset.color;
  }
}

/** Liest ein Design-Token (CSS-Variable) des aktuell gesetzten Themes. */
export function cssVar(name: `--${string}`): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}
