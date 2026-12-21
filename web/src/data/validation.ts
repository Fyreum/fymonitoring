// Prüfen und Normalisieren von Eingaben, wie sie das Basecamp erwartet.

import { ApiError } from "./api";

export type FieldErrors = Partial<
  Record<"address" | "fingerprint" | "name" | "tags" | "form", string>
>;

/** Akzeptiert dieselben Schreibweisen wie das Basecamp (Großbuchstaben, Doppelpunkte, ohne Präfix). */
export function normalizeFingerprint(raw: string): { value?: string; error?: string } {
  const s = raw.trim();
  if (!s) return {};
  const hex = s
    .replace(/^sha256:/i, "")
    .replaceAll(":", "")
    .toLowerCase();
  if (!/^[0-9a-f]{64}$/.test(hex)) {
    return { error: "Erwartet „sha256:“ gefolgt von 64 Hex-Zeichen." };
  }
  return { value: `sha256:${hex}` };
}

/** Muss zu `MIN_PASSWORD_CHARS` in crates/basecamp/src/auth.rs passen. */
export const MIN_PASSWORD_CHARS = 8;

export function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** Ordnet eine Fehlerantwort des Basecamps dem passenden Feld zu. */
export function fieldErrorFor(err: unknown): FieldErrors {
  const message = errorText(err);
  if (!(err instanceof ApiError) || (err.status !== 400 && err.status !== 409)) {
    return { form: message };
  }
  if (message.startsWith("Name")) return { name: message };
  if (message.startsWith("Tag") || message.includes("Tags")) return { tags: message };
  return { address: message };
}

/** Tags aus einer Eingabe wie „prod, web db“ */
export function parseTags(raw: string): string[] {
  return raw.split(/[\s,]+/).filter(Boolean);
}
