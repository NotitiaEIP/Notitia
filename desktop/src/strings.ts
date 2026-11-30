import { en } from "./locales/en";
import { type Strings, fr } from "./locales/fr";

export type Language = "fr" | "en";
export const languages: Language[] = ["fr", "en"];
export const languageNames: Record<Language, string> = { fr: "Français", en: "English" };

const dictionaries: Record<Language, Strings> = { fr, en };

// The texts of the language in use. Views read `t.something` when they draw, never keep a piece of it, so changing
// the language and drawing again is enough.
export const t: Strings = { ...fr };

export function setLanguage(language: Language): void {
  Object.assign(t, dictionaries[language]);
  document.documentElement.lang = language;
}
