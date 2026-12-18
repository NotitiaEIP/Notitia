import { describe, expect, it } from "vitest";

import { clock, dayKey, dayLabel, dueLabel, duration, isLate, size, syncedLabel } from "./format";

describe("what the user reads", () => {
  it("writes a timer", () => {
    expect(clock(0)).toBe("00:00");
    expect(clock(61_900)).toBe("01:01");
    expect(clock(3_723_000)).toBe("01:02:03");
    expect(clock(-5)).toBe("00:00");
  });

  it("writes how long a meeting lasted", () => {
    expect(duration(45_000)).toBe("45 s");
    expect(duration(12 * 60_000)).toBe("12 min");
    expect(duration(65 * 60_000)).toBe("1 h 05");
  });

  it("writes the size of a file in megabytes", () => {
    // The space before the unit is a no-break one.
    expect(size(264_464_607).replace(/\s/g, " ")).toBe("264 Mo");
    expect(size(574_041_195).replace(/\s/g, " ")).toBe("574 Mo");
  });

  it("names a day as the user would", () => {
    const now = new Date(2026, 10, 26, 15, 0);
    expect(dayLabel(new Date(2026, 10, 26, 9, 0), now)).toBe("Aujourd’hui");
    expect(dayLabel(new Date(2026, 10, 25, 23, 0), now)).toBe("Hier");
    expect(dayLabel(new Date(2026, 10, 12, 9, 0), now)).toMatch(/12 novembre/);
    expect(dayLabel(new Date(2025, 10, 12, 9, 0), now)).toMatch(/2025/);
  });

  it("says when a linked device last synchronised, with the day once it is not today", () => {
    const now = new Date(2026, 11, 13, 15, 0);
    expect(syncedLabel(new Date(2026, 11, 13, 14, 32).toISOString(), now)).toBe("Synchronisé aujourd’hui à 14:32");
    expect(syncedLabel(new Date(2026, 11, 12, 9, 5).toISOString(), now)).toBe("Synchronisé hier à 09:05");
    expect(syncedLabel(new Date(2026, 11, 7, 14, 32).toISOString(), now)).toBe("Synchronisé le lundi 7 décembre à 14:32");
    expect(syncedLabel(new Date(2025, 11, 7, 14, 32).toISOString(), now)).toBe("Synchronisé le 7 décembre 2025 à 14:32");
    expect(syncedLabel(undefined, now)).toBe("Pas encore synchronisé");
  });

  it("keys a day by the calendar of the user, not UTC", () => {
    expect(dayKey(new Date(2026, 0, 5, 23, 59))).toBe("2026-01-05");
  });

  it("tells when an action is late", () => {
    const now = new Date(2026, 10, 26, 8, 0);
    expect(isLate("2026-11-25", now)).toBe(true);
    expect(isLate("2026-11-26", now)).toBe(false);
    expect(dueLabel("2026-11-14", now)).toMatch(/14/);
    expect(dueLabel("2027-01-14", now)).toMatch(/2027/);
  });
});
