import { type Language, languages, setLanguage } from "./strings";

// What the user chose for this window: the language, the look, the order of the list. Kept by the window itself, as
// plain choices with nothing of a meeting in them. When the browser refuses its storage the defaults hold.

export type Theme = "system" | "light" | "dark";
export type Accent = "default" | "purple" | "pink" | "red" | "orange" | "green" | "graphite";
export type Sort = "recent" | "old" | "title";

export interface Prefs {
  language: Language;
  theme: Theme;
  accent: Accent;
  sort: Sort;
}

export const themes: Theme[] = ["system", "light", "dark"];
export const accents: Accent[] = ["default", "purple", "pink", "red", "orange", "green", "graphite"];
export const sorts: Sort[] = ["recent", "old", "title"];

// Mid-tones that carry white text in both the light and the dark theme. The default is the system blue of the theme.
export const accentColors: Record<Exclude<Accent, "default">, string> = {
  purple: "#8e44ec",
  pink: "#d6336c",
  red: "#e5302b",
  orange: "#c76200",
  green: "#1f8a3b",
  graphite: "#5b5b63",
};

export const defaults: Prefs = { language: "fr", theme: "system", accent: "default", sort: "recent" };

const KEY = "notitia.prefs";

function pick<T extends string>(value: unknown, allowed: readonly T[], fallback: T): T {
  return typeof value === "string" && (allowed as readonly string[]).includes(value) ? (value as T) : fallback;
}

export function parse(text: string | null): Prefs {
  let raw: Record<string, unknown> = {};
  try {
    const parsed: unknown = text ? JSON.parse(text) : {};
    if (typeof parsed === "object" && parsed !== null) raw = parsed as Record<string, unknown>;
  } catch {
    // Unreadable: the defaults.
  }
  return {
    language: pick(raw["language"], languages, defaults.language),
    theme: pick(raw["theme"], themes, defaults.theme),
    accent: pick(raw["accent"], accents, defaults.accent),
    sort: pick(raw["sort"], sorts, defaults.sort),
  };
}

export function load(): Prefs {
  try {
    return parse(localStorage.getItem(KEY));
  } catch {
    return { ...defaults };
  }
}

export function save(prefs: Prefs): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(prefs));
  } catch {
    // Not kept: the defaults come back next time.
  }
}

// The theme, the accent and the language, put on the page.
export function apply(prefs: Prefs): void {
  const root = document.documentElement;
  if (prefs.theme === "system") root.removeAttribute("data-theme");
  else root.dataset["theme"] = prefs.theme;
  if (prefs.accent === "default") root.style.removeProperty("--accent");
  else root.style.setProperty("--accent", accentColors[prefs.accent]);
  setLanguage(prefs.language);
}
