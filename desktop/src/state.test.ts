import { describe, expect, it } from "vitest";

import { allActions, initial, matches, openActions, reduce } from "./state";
import type { CoreEvent, Meeting } from "./wire";

function meeting(id: string, extra: Partial<Meeting> = {}): Meeting {
  return {
    id,
    startedAt: "2026-11-10T09:30:00Z",
    durationMs: 60_000,
    modifiedAt: "2026-11-10T10:00:00Z",
    device: "pc",
    minutes: { type: "writing" },
    ...extra,
  };
}

const ids = (state: { meetings: Meeting[] }) => state.meetings.map((candidate) => candidate.id);

describe("the events of the core, applied", () => {
  const listed = reduce(initial, { type: "listed", meetings: [meeting("a"), meeting("b"), meeting("c")] });

  it("lists the meetings in the order the core gives", () => {
    expect(listed.ready).toBe(true);
    expect(ids(listed)).toEqual(["a", "b", "c"]);
  });

  it("puts a changed meeting at the rank the core says, and not twice", () => {
    expect(ids(reduce(listed, { type: "changed", meeting: meeting("c"), at: 0 }))).toEqual(["c", "a", "b"]);
    expect(ids(reduce(listed, { type: "changed", meeting: meeting("new"), at: 1 }))).toEqual(["a", "new", "b", "c"]);
    expect(ids(reduce(listed, { type: "changed", meeting: meeting("new"), at: 99 }))).toEqual(["a", "b", "c", "new"]);
  });

  it("forgets a removed meeting, and lets go of it if it was open", () => {
    const open = { ...listed, selectedId: "b", detail: meeting("b") };
    const after = reduce(open, { type: "removed", meetings: ["b", "zz"] });
    expect(ids(after)).toEqual(["a", "c"]);
    expect(after.selectedId).toBeUndefined();
    expect(after.detail).toBeUndefined();
    expect(reduce(open, { type: "removed", meetings: ["a"] }).selectedId).toBe("b");
  });

  it("keeps the state of the recorder without its type", () => {
    const after = reduce(listed, { type: "recorder", state: "recording", startedAt: "2026-11-10T09:30:00Z", recordedMs: 1200, level: 0.4 });
    expect(after.recorder).toEqual({ state: "recording", startedAt: "2026-11-10T09:30:00Z", recordedMs: 1200, level: 0.4 });
  });

  it("keeps the engines the core names", () => {
    const after = reduce(listed, { type: "engines", speech: [{ name: "a", remote: false }], text: [], embedding: [] });
    expect(after.engines.speech).toEqual([{ name: "a", remote: false }]);
  });

  it("keeps how long the audio stays", () => {
    expect(reduce(listed, { type: "settings", keepAudio: "week" }).keepAudio).toBe("week");
  });

  it("leaves the state as it was for a kind of event it does not know", () => {
    const unknown = JSON.parse('{"type":"somethingNew","value":1}') as CoreEvent;
    expect(reduce(listed, unknown)).toBe(listed);
  });

  it("tells the meetings whose file is behind", () => {
    expect(reduce(listed, { type: "unsaved", meetings: ["a"] }).unsaved).toEqual(["a"]);
  });
});

describe("search and actions", () => {
  const written = meeting("w", {
    title: "Revue de sprint",
    minutes: {
      type: "written",
      minutes: {
        summary: "Point sur la démo.",
        decisions: ["La démo a lieu le 15 novembre."],
        actions: [
          { id: "1", text: "Préparer la démo", owner: "Lucas", due: "2026-11-20", done: false, reminder: false },
          { id: "2", text: "Écrire le registre", done: true, reminder: false },
          { id: "3", text: "Appeler le CHU", due: "2026-11-12", done: false, reminder: false },
          { id: "4", text: "Sans date", done: false, reminder: false },
        ],
      },
    },
  });

  it("finds a word without caring for accents or case", () => {
    expect(matches(written, "REVUE")).toBe(true);
    expect(matches(written, "demo")).toBe(true);
    expect(matches(written, "registre")).toBe(true);
    expect(matches(written, "lucas sprint")).toBe(true);
    expect(matches(written, "budget")).toBe(false);
    expect(matches(written, "   ")).toBe(true);
  });

  it("lists the open actions, the earliest due first and those without a day last", () => {
    const open = openActions(allActions([written]));
    expect(open.map(({ action }) => action.id)).toEqual(["3", "1", "4"]);
  });
});
