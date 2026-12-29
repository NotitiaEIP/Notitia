import { readFileSync } from "node:fs";

import { describe, expect, it } from "vitest";

import { initial, opening, placeOf, reduce } from "./state";
import { type Change, type ConnectionEnd, type CoreEvent, type Edit, type FileEnd, type OrganisationChange, parseEvent } from "./wire";

// The examples of the bridge, which the tests of the core and of the phones read as well: a field renamed on one side
// only breaks a test here (docs/adr/0004-pont-json.md).
const fixture = <T>(name: string): T =>
  JSON.parse(readFileSync(new URL(`../../core/tests/fixtures/bridge/${name}.json`, import.meta.url), "utf8")) as T;

describe("the examples of the core", () => {
  // Every example that holds events, the board's included: a kind the window forgets must not cost it its state.
  it("are events the window understands and applies", () => {
    const events = [
      ...fixture<CoreEvent[]>("events"),
      ...fixture<{ events: CoreEvent[] }>("recorder").events,
      ...fixture<{ events: CoreEvent[] }>("engines").events,
      ...fixture<{ events: CoreEvent[] }>("settings").events,
      ...fixture<{ events: CoreEvent[] }>("board").events,
    ];
    let state = initial;
    for (const event of events) {
      expect(parseEvent(JSON.stringify(event))).toEqual(event);
      state = reduce(state, event);
      expect(state.meetings, event.type).toBeInstanceOf(Array);
    }
    expect(state.engines.speech.map((engine) => engine.name)).toEqual(["speech-analyzer", "gateway-transcribe"]);
    expect(state.recorder.state).toBe("interrupted");
    expect(state.keepAudio).toBe("month");
  });

  it("tell why a model offered is not used, as the window keeps it", () => {
    const [told] = fixture<{ events: CoreEvent[] }>("models").events;
    expect(told && parseEvent(JSON.stringify(told))).toEqual(told);
    const state = told ? reduce(initial, told) : initial;
    expect(state.engines.refused).toEqual([
      { kind: "speech", name: "whisper-small-q5_1", why: "missing" },
      { kind: "text", name: "qwen-1.5b", why: "unsupported" },
    ]);
  });

  it("show the minutes as the window reads them", () => {
    const events = fixture<CoreEvent[]>("events");
    const changed = events.find((event) => event.type === "changed");
    expect(changed?.type === "changed" && changed.meeting.minutes.type === "written").toBe(true);
    if (changed?.type === "changed" && changed.meeting.minutes.type === "written") {
      const [first] = changed.meeting.minutes.minutes.actions;
      expect(first?.owner).toBe("Lucas");
      expect(first?.source?.atMs).toBe(724_000);
    }
  });

  it("date an action with the day of the computer, from which the core counts the last day it accepts", () => {
    const dated = fixture<Change[]>("changes").filter((change) => change.type === "edit" && change.edit.type === "setDue");
    expect(dated).toEqual([
      { type: "edit", meeting: "recorded-1", edit: { type: "setDue", action: "0", due: "2026-11-20", today: "2026-11-11" } },
      { type: "edit", meeting: "recorded-1", edit: { type: "setDue", action: "0", today: "2026-11-11" } },
    ] satisfies Change[]);
  });

  it("are the changes the window writes", () => {
    const asked = fixture<Array<{ type: string }>>("changes").map((change) => change.type);
    const written: Change["type"][] = ["edit", "delete", "rewrite"];
    for (const type of written) expect(asked).toContain(type);
  });

  it("tell where each meeting stands, as the window shows it", () => {
    const { event, ready } = fixture<{ event: CoreEvent; ready: CoreEvent }>("stages");
    for (const told of [event, ready]) expect(parseEvent(JSON.stringify(told))).toEqual(told);
    const { stages } = reduce(initial, event);
    expect(stages["recorded-1"]).toEqual({ type: "hearing", heardMs: 600_000, leftMs: 120_000 });
    expect(stages["recorded-7"]).toEqual({ type: "elsewhere", device: "computer-1", owes: "minutes" });
    expect(Object.keys(stages)).toHaveLength(10);
    expect(reduce(reduce(initial, event), ready).stages).toEqual({});
    const listed = fixture<CoreEvent[]>("events").reduce(reduce, initial);
    expect(listed.stages["recorded-2"]).toEqual({ type: "hearing", heardMs: 600_000, leftMs: 120_000 });
    expect(listed.stages["recorded-3"], "removed with its meeting").toBeUndefined();
  });

  it("tell who is who, as the window colours a name in its meeting", () => {
    const { event, nobody, change } = fixture<{ event: CoreEvent; nobody: CoreEvent; change: CoreEvent }>("people");
    for (const told of [event, nobody, change]) expect(parseEvent(JSON.stringify(told))).toEqual(told);
    const { people } = reduce(initial, event);
    expect(placeOf(people, "recorded-1", "Clement")).toBe(0);
    expect(placeOf(people, "recorded-2", "Lucas")).toBe(1);
    expect(placeOf(people, "recorded-9", "Zoé")).toBe(2);
    expect(placeOf(people, "recorded-1", "Sophie")).toBeUndefined();
    expect(reduce(reduce(initial, event), nobody).people).toEqual(initial.people);
    // Then only what moved: the older meeting leaves, the newer is told again with every colour.
    const changed = reduce(reduce(initial, event), change).people;
    expect(Object.keys(changed.meetings)).toEqual(["recorded-2"]);
    expect(placeOf(changed, "recorded-2", "Zoé")).toBe(1);
    expect(changed.colours).toEqual({ Lucas: 0, Zoé: 1, clement: 2 });
  });

  it("keep the colours held when what moved does not tell them", () => {
    const { event } = fixture<{ event: CoreEvent }>("people");
    const held = reduce(initial, event).people;
    const moved = reduce(reduce(initial, event), { type: "people", meetings: { "recorded-5": [{ name: "Lucas", colour: 1 }] } });
    expect(moved.people.colours).toEqual(held.colours);
    expect(moved.people.meetings["recorded-1"]).toEqual(held.meetings["recorded-1"]);
  });

  it("file the meetings as the window reads and asks it", () => {
    const { requests, event } = fixture<{ requests: Array<{ type: string; change?: { type: string }; edit?: { type: string } }>; event: CoreEvent }>("organisation");
    const changes: OrganisationChange["type"][] = ["pin", "moveToFolder", "tags", "trash", "restore", "purge", "createFolder", "renameFolder", "deleteFolder"];
    const edits: Edit["type"][] = ["retypeSummary", "retypeDecisions", "retypeLine"];
    for (const request of requests) {
      if (request.type === "organise") expect(changes).toContain(request.change?.type);
      else expect(edits).toContain(request.edit?.type);
    }
    expect(parseEvent(JSON.stringify(event))).toEqual(event);
    const state = reduce(initial, event);
    expect(state.organisation.folders.map((folder) => folder.name)).toEqual(["Clients", "Confidentiel RH"]);
    expect(state.organisation.meetings["recorded-2"]?.trashedAt).toBe("2026-12-14T10:00:00Z");
  });

  it("tell the linked devices, and forget one as the window asks it", () => {
    const devices = fixture<{ forget: Change; event: CoreEvent; none: CoreEvent }>("devices");
    const linked = reduce(initial, devices.event);
    expect(linked.devices.map((device) => [device.name, device.syncedAt])).toEqual([
      ["Ordinateur de Clément", "2026-12-12T14:32:00Z"],
      ["Pixel de Lucas", undefined],
    ]);
    expect(reduce(linked, devices.none).devices).toEqual([]);
    const forget: Change = { type: "forgetDevice", key: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a" };
    expect(devices.forget).toEqual(forget);
  });

  it("tell the conflicts of the meetings, and dismiss them as the window asks it", () => {
    const conflicts = fixture<{ event: CoreEvent; none: CoreEvent; dismiss: Change; dismissShown: Change }>("conflicts");
    const told = reduce(initial, conflicts.event);
    const lines = told.conflicts?.meetings[0]?.lines ?? [];
    expect(lines.map((line) => [line.subject, line.kept, line.lost, line.shown.length])).toEqual([
      [{ of: "title" }, { is: "here" }, { is: "linked", name: "MacBook de Clément" }, 1],
      [{ of: "done", text: "Envoyer le devis" }, { is: "another" }, { is: "here" }, 1],
      [{ of: "other" }, undefined, undefined, 2],
    ]);
    expect(reduce(told, conflicts.none).conflicts?.meetings).toEqual([]);
    const dismiss: Change = { type: "dismissConflicts", meeting: "recorded-1" };
    expect(conflicts.dismiss).toEqual(dismiss);
    const shown: Change = { type: "dismissConflicts", meeting: "recorded-1", conflicts: [{ what: "actions/0/done", kept: "tablet-9", lost: "phone-2" }] };
    expect(conflicts.dismissShown).toEqual(shown);
  });

  it("tell a meeting that arrived and the ones not opened yet, and open one as the window asks it", () => {
    const arrived = fixture<CoreEvent[]>("events").flatMap((event) => (event.type === "changed" && event.arrived ? [event.arrived] : []));
    expect(arrived).toEqual([{ type: "link", key: "d7".repeat(32) }, { type: "file" }]);
    const unopened = fixture<{ event: CoreEvent; none: CoreEvent; opened: Change }>("unopened");
    for (const told of [unopened.event, unopened.none]) expect(parseEvent(JSON.stringify(told))).toEqual(told);
    const told = reduce(initial, unopened.event);
    expect(told.unopened).toEqual(["recorded-5", "recorded-6"]);
    expect(reduce(told, unopened.none).unopened).toEqual([]);
    const opened: Change = { type: "opened", meeting: "recorded-5" };
    expect(unopened.opened).toEqual(opened);
  });

  it("end a connection as the window reads it, each end counted", () => {
    const ends = fixture<{ synced: ConnectionEnd; refused: ConnectionEnd[]; cut: ConnectionEnd[]; broken: ConnectionEnd; pairing: ConnectionEnd[] }>(
      "connection",
    );
    let state = initial;
    for (const end of [ends.synced, ...ends.refused, ...ends.cut, ...ends.pairing, ends.broken]) {
      const event = parseEvent(JSON.stringify({ type: "connection", end }));
      expect(event).toEqual({ type: "connection", end });
      if (event) state = reduce(state, event);
    }
    expect(state.connection).toEqual({ end: ends.broken, count: 14 });
    expect(ends.pairing.every((end) => end.pairing === true) && [ends.synced, ...ends.refused, ...ends.cut].every((end) => end.pairing === undefined)).toBe(true);
    expect(ends.synced.type === "synced" && ends.synced.conflicts[1]?.meeting).toBeNull();
  });

  // What the window does with each end of a file the core writes: a field renamed on one side only breaks it here.
  it("end a file as the window reads it", () => {
    const ends = fixture<{ written: FileEnd; imported: FileEnd; refused: FileEnd[]; cut: FileEnd }>("file");
    expect(ends.written).toEqual({ type: "written", meetings: 1, audios: 1 });
    expect(opening(ends.imported)).toEqual({ kind: "opened", meeting: "recorded-1" });
    expect(ends.refused.map((end) => opening(end))).toEqual([
      { kind: "wrongCode" },
      { kind: "told", why: "foreign" },
      { kind: "told", why: "newer" },
      { kind: "told", why: "damaged" },
      { kind: "told", why: "failed" },
      { kind: "told", why: "failed" },
    ]);
    expect(opening(ends.cut)).toEqual({ kind: "told", why: "failed" });
  });

  it("are not taken for an event when they are not", () => {
    expect(parseEvent("not json")).toBeUndefined();
    expect(parseEvent("42")).toBeUndefined();
    expect(parseEvent("null")).toBeUndefined();
  });
});
