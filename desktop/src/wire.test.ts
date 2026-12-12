import { readFileSync } from "node:fs";

import { describe, expect, it } from "vitest";

import { initial, reduce } from "./state";
import { type Change, type ConnectionEnd, type CoreEvent, parseEvent } from "./wire";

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
      { name: "whisper-small-q5_1", why: "missing" },
      { name: "qwen-1.5b", why: "unsupported" },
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

  it("are the changes the window writes", () => {
    const asked = fixture<Array<{ type: string }>>("changes").map((change) => change.type);
    const written: Change["type"][] = ["edit", "delete", "rewrite"];
    for (const type of written) expect(asked).toContain(type);
  });

  it("tell the linked devices, and forget one as the window asks it", () => {
    const devices = fixture<{ forget: Change; event: CoreEvent; none: CoreEvent }>("devices");
    const linked = reduce(initial, devices.event);
    expect(linked.devices.map((device) => device.name)).toEqual(["Ordinateur de Clément", "Pixel de Lucas"]);
    expect(reduce(linked, devices.none).devices).toEqual([]);
    const forget: Change = { type: "forgetDevice", key: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a" };
    expect(devices.forget).toEqual(forget);
  });

  it("end a connection as the window reads it, each end counted", () => {
    const ends = fixture<{ synced: ConnectionEnd; refused: ConnectionEnd[]; cut: ConnectionEnd[]; broken: ConnectionEnd }>("connection");
    let state = initial;
    for (const end of [ends.synced, ...ends.refused, ...ends.cut, ends.broken]) {
      const event = parseEvent(JSON.stringify({ type: "connection", end }));
      expect(event).toEqual({ type: "connection", end });
      if (event) state = reduce(state, event);
    }
    expect(state.connection).toEqual({ end: ends.broken, count: 11 });
    expect(ends.synced.type === "synced" && ends.synced.conflicts[1]?.meeting).toBeNull();
  });

  it("are not taken for an event when they are not", () => {
    expect(parseEvent("not json")).toBeUndefined();
    expect(parseEvent("42")).toBeUndefined();
    expect(parseEvent("null")).toBeUndefined();
  });
});
