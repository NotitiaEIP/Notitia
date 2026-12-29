import { describe, expect, it } from "vitest";

import { type Invitation, allActions, canRetry, floatingFace, initial, engineStatus, linkStep, matches, openActions, opening, owed, owedBy, placeOf, reduce } from "./state";
import type { ConnectionEnd, CoreEvent, Engines, Meeting, People, Refusal, Stage } from "./wire";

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

  // Fresh until its row shows, or until it is gone; a meeting changed again never arrives.
  it("keeps a meeting that arrived fresh, and forgets it once removed", () => {
    const link = { type: "link", key: "d7" } as const;
    const arrived = reduce(listed, { type: "changed", meeting: meeting("new"), at: 0, arrived: link });
    expect(arrived.fresh).toEqual({ new: link });
    expect(reduce(arrived, { type: "changed", meeting: meeting("new", { title: "Revue" }), at: 0 }).fresh).toEqual({ new: link });
    expect(reduce(listed, { type: "changed", meeting: meeting("a", { title: "Revue" }), at: 0 }).fresh).toEqual({});
    const glowing = { ...arrived, glowing: { b: { arrived: link, since: 0 } } };
    const removed = reduce(glowing, { type: "removed", meetings: ["new", "b"] });
    expect(removed.fresh).toEqual({});
    expect(removed.glowing).toEqual({});
  });

  it("keeps the state of the recorder without its type", () => {
    const after = reduce(listed, { type: "recorder", state: "recording", startedAt: "2026-11-10T09:30:00Z", recordedMs: 1200, level: 0.4 });
    expect(after.recorder).toEqual({ state: "recording", startedAt: "2026-11-10T09:30:00Z", recordedMs: 1200, level: 0.4 });
  });

  it("keeps the engines the core names", () => {
    const refused = [{ kind: "speech" as const, name: "b", why: "missing" as const }];
    const after = reduce(listed, { type: "engines", speech: [{ name: "a", remote: false }], text: [], embedding: [], refused });
    expect(after.engines).toEqual({ speech: [{ name: "a", remote: false }], text: [], embedding: [], refused });
  });

  it("keeps whether the computer is heard beside the microphone, as the app last told it", () => {
    const heard = reduce(listed, { type: "computerSound", heard: true });
    expect(heard.computerSound).toBe(true);
    expect(reduce(heard, { type: "computerSound", heard: false }).computerSound).toBe(false);
    expect(listed.computerSound).toBeUndefined();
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

describe("what the settings say of the engine of a kind", () => {
  const engines = (extra: Partial<Engines>): Engines => ({ speech: [], text: [], embedding: [], refused: [], ...extra });

  it("names the engine the core chose, whatever it refused besides", () => {
    const chosen = { name: "whisper-small-q5_1", remote: false };
    const status = engineStatus(engines({ speech: [chosen], refused: [{ kind: "speech", name: "whisper-small-q8_0", why: "crashed" }] }), "speech");
    expect(status).toEqual({ kind: "ready", engine: chosen });
    expect(canRetry(status)).toBe(false);
  });

  it("gives the reason of the model offered first, and offers to look again only when it may help", () => {
    const retried: Record<Refusal, boolean> = { missing: true, unreadable: true, failed: true, crashed: false, unsupported: false };
    for (const [why, retry] of Object.entries(retried) as [Refusal, boolean][]) {
      const status = engineStatus(engines({ refused: [{ kind: "text", name: "first", why }, { kind: "text", name: "second", why: "missing" }] }), "text");
      expect(status).toEqual({ kind: "refused", why });
      expect(canRetry(status), why).toBe(retry);
    }
  });

  it("never gives one kind the reason of the other", () => {
    const known = engines({ refused: [{ kind: "speech", name: "whisper-small-q8_0", why: "missing" }, { kind: "text", name: "notitia-proto", why: "failed" }] });
    expect(engineStatus(known, "speech")).toEqual({ kind: "refused", why: "missing" });
    expect(engineStatus(known, "text")).toEqual({ kind: "refused", why: "failed" });
    expect(engineStatus(engines({ refused: known.refused.slice(0, 1) }), "text")).toEqual({ kind: "none" });
  });

  it("says no engine before the core told any", () => {
    expect(engineStatus(initial.engines, "speech")).toEqual({ kind: "none" });
    expect(canRetry({ kind: "none" })).toBe(true);
  });
});

describe("the stage of each meeting, as the core tells it", () => {
  const heard: Stage = { type: "hearing", heardMs: 600_000, leftMs: 120_000 };
  const told = (events: CoreEvent[]) => events.reduce(reduce, initial).stages;

  it("comes with its meeting, and goes with it", () => {
    const listed: CoreEvent = { type: "listed", meetings: [meeting("a"), meeting("b")], stages: { a: heard } };
    expect(told([listed])).toEqual({ a: heard });
    expect(told([listed, { type: "changed", meeting: meeting("b"), at: 1, stage: { type: "writing" } }])).toEqual({ a: heard, b: { type: "writing" } });
    expect(told([listed, { type: "changed", meeting: meeting("a"), at: 0 }])).toEqual({});
    expect(told([listed, { type: "removed", meetings: ["a"] }])).toEqual({});
  });

  it("is the table the engines move, whole", () => {
    const listed: CoreEvent = { type: "listed", meetings: [meeting("a")], stages: { a: heard } };
    expect(told([listed, { type: "stages", meetings: { a: { type: "waitingToHear" } } }])).toEqual({ a: { type: "waitingToHear" } });
    expect(told([listed, { type: "stages", meetings: {} }])).toEqual({});
    expect(told([{ type: "listed", meetings: [meeting("a")] }])).toEqual({});
  });

  it("names the device that owes the rest while it is linked", () => {
    const away: Stage = { type: "elsewhere", device: "phone-1", owes: "minutes" };
    const devices = [{ key: "k", device: "phone-1", name: "Pixel 10" }];
    expect(owedBy(away, devices)).toBe("Pixel 10");
    expect(owedBy(away, [])).toBeUndefined();
    expect(owedBy(heard, devices)).toBeUndefined();
  });
});

describe("the small window of a recording", () => {
  const startedAt = "2026-12-11T10:00:00Z";

  it("shows the time, the level and a pause while sound comes in", () => {
    expect(floatingFace({ state: "recording", startedAt, recordedMs: 65_000, level: 0.4 })).toEqual({
      mark: "live",
      recordedMs: 65_000,
      level: 0.4,
      toggle: "pause",
    });
  });

  it("keeps the level within its bar", () => {
    expect(floatingFace({ state: "recording", startedAt, recordedMs: 0, level: 3 })?.level).toBe(1);
    expect(floatingFace({ state: "recording", startedAt, recordedMs: 0, level: -1 })?.level).toBe(0);
  });

  it("offers to resume a pause or an interruption, with no level", () => {
    expect(floatingFace({ state: "paused", startedAt, recordedMs: 9_000 })).toEqual({ mark: "paused", recordedMs: 9_000, toggle: "resume" });
    expect(floatingFace({ state: "interrupted", startedAt, recordedMs: 9_000 })).toEqual({ mark: "alert", recordedMs: 9_000, toggle: "resume" });
  });

  it("shows nothing once the recording is over or failed", () => {
    expect(floatingFace({ state: "idle" })).toBeUndefined();
    expect(floatingFace({ state: "failed", problem: "busy" })).toBeUndefined();
  });
});

describe("a meeting sent as a file", () => {
  it("warns that it leaves unfinished while its transcript or its minutes are owed", () => {
    const owing: Stage[] = [
      { type: "hearing", heardMs: 0 },
      { type: "waitingToHear" },
      { type: "writing" },
      { type: "waitingToWrite" },
      { type: "elsewhere", device: "phone-1", owes: "transcript" },
    ];
    for (const stage of owing) expect(owed(stage)).toBe(true);
    const settled: (Stage | undefined)[] = [{ type: "failed" }, { type: "neverWritten" }, { type: "nothingHeard" }, undefined];
    for (const stage of settled) expect(owed(stage)).toBe(false);
  });

  it("says a meeting deleted here rather than nothing, and a file of nothing is damaged", () => {
    expect(opening({ type: "imported", meetings: [], audios: 0, conflicts: [], deleted: ["a"] })).toEqual({ kind: "deleted" });
    expect(opening({ type: "imported", meetings: [], audios: 0, conflicts: [], deleted: [] })).toEqual({ kind: "told", why: "damaged" });
    expect(opening({ type: "imported", meetings: ["b"], audios: 1, conflicts: [], deleted: ["a"] })).toEqual({ kind: "opened", meeting: "b" });
  });
});

describe("the panel of a QR", () => {
  const phone = { key: "a".repeat(64), device: "phone-2", name: "Pixel de Lucas" };
  const invitation: Invitation = { qr: "NOTITIA1:K:S:192.168.1.20:52000", until: 300_000, endedBefore: 1 };
  const ended = (end: ConnectionEnd, count = 2) => ({ devices: [phone], connection: { end: { ...end, pairing: true as const }, count } });
  const routine = (end: ConnectionEnd, count = 2) => ({ devices: [phone], connection: { end, count } });

  it("shows the QR and the time left while it lives", () => {
    expect(linkStep(ended({ type: "cut", opened: true }, 1), invitation, 60_000)).toEqual({ kind: "showing", qr: invitation.qr, leftMs: 240_000 });
    expect(linkStep(ended({ type: "cut", opened: true }, 1), invitation, 300_000)).toEqual({ kind: "expired" });
  });

  it("says the phone linked, by the name it gave", () => {
    const synced: ConnectionEnd = { type: "synced", peer: phone.key, documents: 2, audios: 1, conflicts: [] };
    expect(linkStep(ended(synced), invitation, 60_000)).toEqual({ kind: "linked", name: "Pixel de Lucas" });
    expect(linkStep({ devices: [], connection: { end: { ...synced, pairing: true }, count: 2 } }, invitation, 60_000)).toEqual({ kind: "linked", name: undefined });
  });

  it("keeps the QR through the synchronisations of the devices already linked", () => {
    const synced: ConnectionEnd = { type: "synced", peer: phone.key, documents: 2, audios: 1, conflicts: [] };
    for (const end of [synced, { type: "cut", opened: true }, { type: "refused", why: "forgotten" }] as ConnectionEnd[]) {
      expect(linkStep(routine(end), invitation, 60_000)).toEqual({ kind: "showing", qr: invitation.qr, leftMs: 240_000 });
    }
  });

  it("keeps the QR through a stranger or an old code, which end before opening", () => {
    for (const end of [{ type: "refused", why: "broken" }, { type: "cut", opened: false }] as ConnectionEnd[]) {
      expect(linkStep(ended(end), invitation, 60_000).kind).toBe("showing");
      expect(linkStep(routine(end), invitation, 60_000).kind).toBe("showing");
    }
  });

  it("tells a connection cut after opening, a code used, and a device to update", () => {
    expect(linkStep(ended({ type: "cut", opened: true }), invitation, 60_000)).toEqual({ kind: "cut" });
    expect(linkStep(ended({ type: "refused", why: "expired" }), invitation, 60_000)).toEqual({ kind: "expired" });
    expect(linkStep(ended({ type: "refused", why: "newer" }), invitation, 60_000)).toEqual({ kind: "refused", why: "newer" });
  });

  it("stays linked when a stranger's connection ends after the phone's", () => {
    const synced: ConnectionEnd = { type: "synced", peer: phone.key, documents: 2, audios: 1, conflicts: [] };
    const linked = linkStep(ended(synced), invitation, 60_000);
    const stopped = { ...invitation, until: 0 };
    expect(linkStep(ended({ type: "cut", opened: false }, 3), stopped, 90_000, undefined, linked)).toEqual(linked);
    expect(linkStep(ended({ type: "cut", opened: false }, 3), stopped, 90_000)).toEqual({ kind: "expired" });
  });

  it("is idle before a QR is asked, and says why one could not be made", () => {
    expect(linkStep(initial, undefined, 0)).toEqual({ kind: "idle" });
    expect(linkStep(initial, undefined, 0, "offline")).toEqual({ kind: "failed", code: "offline" });
  });
});

describe("the colour of a name", () => {
  // Past nine people, Zoé shares Clément's place: in m2, where both are, Clément takes the next one free.
  const people: People = {
    colours: { Clément: 0, Clement: 0, Lucas: 1, Zoé: 0 },
    meetings: {
      m1: [{ name: "Clément", colour: 0 }, { name: "Lucas", colour: 1 }],
      m2: [{ name: "Zoé", colour: 0 }, { name: "Clément", colour: 1, otherSpellings: ["Clement"] }, { name: "Lucas", colour: 2 }],
    },
  };

  it("is the one of its person in its meeting, whatever its spelling there", () => {
    expect(["Zoé", "Clément", "Clement", "Lucas"].map((name) => placeOf(people, "m2", name))).toEqual([0, 1, 1, 2]);
  });

  it("is the one of its person outside it, and none for a name the core has not told", () => {
    expect(placeOf(people, "m1", "Zoé")).toBe(0);
    expect(placeOf(people, "m9", "Clément")).toBe(0);
    expect(placeOf(people, "m1", "Sophie")).toBeUndefined();
  });
});
