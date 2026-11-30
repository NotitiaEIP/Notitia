import { describe, expect, it } from "vitest";

import { en } from "./locales/en";
import { fr } from "./locales/fr";
import { defaults, parse } from "./prefs";

describe("the choices of the user", () => {
  it("come back as they were saved", () => {
    const saved = { language: "en", theme: "dark", accent: "purple", sort: "title" };
    expect(parse(JSON.stringify(saved))).toEqual(saved);
  });

  it("fall back to the defaults when nothing was saved or what was saved is damaged", () => {
    expect(parse(null)).toEqual(defaults);
    expect(parse("not json")).toEqual(defaults);
    expect(parse("42")).toEqual(defaults);
    expect(parse(JSON.stringify({ language: "klingon", theme: 3, accent: "neon", sort: null }))).toEqual(defaults);
  });

  it("keep French as the language of the app until the Greenlight", () => {
    expect(defaults.language).toBe("fr");
  });
});

// The same keys in both languages, and the same kind of text: a function in one is a function in the other.
function shape(value: unknown): unknown {
  if (typeof value === "function") return "function";
  if (Array.isArray(value)) return value.map(shape);
  if (value !== null && typeof value === "object") return Object.fromEntries(Object.entries(value).map(([key, inner]) => [key, shape(inner)]));
  return typeof value;
}

describe("the two languages", () => {
  it("have the same texts", () => {
    expect(shape(en)).toEqual(shape(fr));
  });

  it("do not leave a text empty or copied from the other language by mistake", () => {
    expect(en.record).not.toBe(fr.record);
    expect(en.nav.trash).not.toBe(fr.nav.trash);
  });
});
