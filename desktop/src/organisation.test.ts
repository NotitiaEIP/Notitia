import { describe, expect, it } from "vitest";

import { allTags, daysLeft, editedLine, hasEdits, minutesShown } from "./organisation";
import { initial, reduce, visibleMeetings } from "./state";
import type { Meeting, Organisation } from "./wire";

const meeting = (id: string, extra: Partial<Meeting> = {}): Meeting => ({
  id,
  startedAt: "2026-11-10T09:30:00Z",
  durationMs: 60_000,
  modifiedAt: "2026-11-10T10:00:00Z",
  device: "pc",
  minutes: { type: "written", minutes: { summary: "Du core.", decisions: ["D1"], actions: [] } },
  ...extra,
});

const org = (meetings: Organisation["meetings"], folders: Organisation["folders"] = []): Organisation => ({ folders, meetings, writable: true });

function shown(organisation: Organisation, nav = initial.nav, search = "") {
  const listed = reduce(initial, { type: "listed", meetings: [meeting("a", { title: "Zèbre" }), meeting("b", { title: "Abeille" }), meeting("c", { title: "Mulet" })] });
  const { type: _t, ...rest } = { type: "organisation" as const, ...organisation };
  const state = reduce(listed, { type: "organisation", ...rest });
  return visibleMeetings({ ...state, nav, search }).map((found) => found.id);
}

describe("the views of the list", () => {
  const organisation = org(
    { a: { pinned: true, tags: ["Budget"] }, b: { folder: "f1" }, c: { trashedAt: 1_800_000_000 } },
    [{ id: "f1", name: "Clients" }],
  );

  it("shows what is not in the trash, the pinned first", () => {
    expect(shown(organisation)).toEqual(["a", "b"]);
  });

  it("shows the pinned, a folder, a tag, or the trash alone", () => {
    expect(shown(organisation, { kind: "pinned" })).toEqual(["a"]);
    expect(shown(organisation, { kind: "folder", id: "f1" })).toEqual(["b"]);
    expect(shown(organisation, { kind: "tag", name: "budget" })).toEqual(["a"]);
    expect(shown(organisation, { kind: "trash" })).toEqual(["c"]);
  });

  it("never finds a trashed meeting outside the trash, and finds the tags of the others", () => {
    expect(shown(organisation, { kind: "all" }, "mulet")).toEqual([]);
    expect(shown(organisation, { kind: "all" }, "budget")).toEqual(["a"]);
  });

  it("lists the tags of the meetings that are not in the trash, once each", () => {
    expect(allTags(org({ a: { tags: ["Budget", "rh"] }, b: { tags: ["budget"] }, c: { tags: ["secret"], trashedAt: 1 } }))).toEqual(["Budget", "rh"]);
  });

  it("forgets a folder that was deleted while it was shown", () => {
    const listed = reduce(initial, { type: "organisation", ...organisation });
    const inFolder = { ...listed, nav: { kind: "folder", id: "f1" } as const };
    expect(reduce(inFolder, { type: "organisation", ...org({}) }).nav).toEqual({ kind: "all" });
  });
});

describe("what the user retyped", () => {
  const organisation = org({ a: { edits: { summary: "À moi", lines: { "1000": "Corrigé" } } } });

  it("is laid over the minutes of the core, the rest left as it was", () => {
    const minutes = minutesShown(meeting("a"), organisation);
    expect(minutes?.summary).toBe("À moi");
    expect(minutes?.decisions).toEqual(["D1"]);
    expect(minutesShown(meeting("b"), organisation)?.summary).toBe("Du core.");
  });

  it("is told apart from the original", () => {
    expect(hasEdits(organisation, "a")).toBe(true);
    expect(hasEdits(organisation, "b")).toBe(false);
    expect(editedLine(organisation, "a", 1000)).toBe("Corrigé");
    expect(editedLine(organisation, "a", 2000)).toBeUndefined();
  });

  it("is found by the search", () => {
    expect(shown(organisation, { kind: "all" }, "à moi")).toEqual(["a"]);
  });
});

describe("the trash", () => {
  it("counts the days left of thirty, never below zero", () => {
    const now = new Date(2026, 10, 26, 12, 0);
    const at = Math.floor(now.getTime() / 1000);
    expect(daysLeft(at, now)).toBe(30);
    expect(daysLeft(at - 3 * 86_400, now)).toBe(27);
    expect(daysLeft(at - 40 * 86_400, now)).toBe(0);
  });
});
