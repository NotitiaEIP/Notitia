import { readFileSync } from "node:fs";

import { describe, expect, it } from "vitest";

import { initial, reduce } from "./state";
import { type Change, type CoreEvent, parseEvent } from "./wire";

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

  it("are not taken for an event when they are not", () => {
    expect(parseEvent("not json")).toBeUndefined();
    expect(parseEvent("42")).toBeUndefined();
    expect(parseEvent("null")).toBeUndefined();
  });
});
