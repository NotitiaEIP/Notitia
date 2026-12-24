import { describe, expect, it } from "vitest";

import { conflictText, conflictsOf } from "./conflicts";
import type { ConflictLine } from "./wire";

// The core names each conflict (core/src/library/conflicts.rs, where the rule is tested): this window only puts it in
// words.
const line = (more: Partial<ConflictLine>): ConflictLine => ({ subject: { of: "title" }, shown: [], ...more });

describe("the conflicts of a meeting", () => {
  it("are read as sentences", () => {
    expect(conflictText(line({ kept: { is: "linked", name: "Pixel de Lucas" }, lost: { is: "here" } }))).toBe(
      "Titre : la version de « Pixel de Lucas » a été gardée, pas celle de cet ordinateur.",
    );
    expect(conflictText(line({ subject: { of: "done" } }))).toBe("État d’une action : deux versions différentes, une seule a été gardée.");
  });

  it("name an action by its text, and a side the window does not know as another device", () => {
    const named = conflictText(line({ subject: { of: "owner", text: "Envoyer le devis" }, kept: { is: "here" }, lost: { is: "tablet" } }));
    expect(named).toContain("Envoyer le devis");
    expect(named).toBe(conflictText(line({ subject: { of: "owner", text: "Envoyer le devis" }, kept: { is: "here" }, lost: { is: "another" } })));
  });

  it("tell a value this window does not know as another change", () => {
    expect(conflictText(line({ subject: { of: "nickname" } }))).toBe(conflictText(line({ subject: { of: "other" } })));
  });

  it("are those of the meeting only", () => {
    const told = { type: "conflicts" as const, meetings: [{ meeting: "recorded-2", lines: [line({})] }] };
    expect(conflictsOf({ conflicts: told }, "recorded-2")).toHaveLength(1);
    expect(conflictsOf({ conflicts: told }, "recorded-1")).toEqual([]);
    expect(conflictsOf({}, "recorded-1")).toEqual([]);
  });
});
