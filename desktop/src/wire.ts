// What crosses between the window and the core, as text: the types of core/src/ written out
// (docs/adr/0004-pont-json.md). core/tests/fixtures/bridge/ holds an example of each, which wire.test.ts reads.

export interface Source {
  quote: string;
  speaker?: string;
  atMs: number;
}

export interface Action {
  id: string;
  text: string;
  owner?: string;
  // A day on the calendar, "2026-11-14", the same in every time zone.
  due?: string;
  done: boolean;
  reminder: boolean;
  source?: Source;
}

export interface Minutes {
  summary: string;
  decisions: string[];
  actions: Action[];
}

export type MinutesState =
  | { type: "writing" }
  | { type: "written"; minutes: Minutes }
  | { type: "failed" }
  | { type: "unavailable" };

export interface Line {
  atMs: number;
  text?: string;
  speaker?: string;
}

// The lines come only with a meeting that was asked for whole.
export interface Meeting {
  id: string;
  startedAt: string;
  offsetMinutes?: number;
  durationMs: number;
  transcribedMs?: number;
  modifiedAt: string;
  device: string;
  title?: string;
  speakers?: string[];
  minutes: MinutesState;
  transcript?: Line[];
}

export type Problem = "denied" | "busy" | "unavailable" | "storage";

export type Recorder =
  | { state: "idle" }
  | { state: "failed"; problem: Problem }
  | { state: "recording"; meeting?: string; startedAt: string; recordedMs: number; level: number }
  | { state: "paused"; meeting?: string; startedAt: string; recordedMs: number }
  | { state: "interrupted"; meeting?: string; startedAt: string; recordedMs: number };

export interface EngineName {
  name: string;
  remote: boolean;
}

export interface Engines {
  speech: EngineName[];
  text: EngineName[];
  embedding: EngineName[];
}

export type CoreEvent =
  | { type: "listed"; meetings: Meeting[] }
  | { type: "changed"; meeting: Meeting; at: number }
  | { type: "removed"; meetings: string[] }
  | { type: "unsaved"; meetings: string[] }
  | ({ type: "recorder" } & Recorder)
  | ({ type: "engines" } & Engines);

export type Edit =
  | { type: "rename"; title: string }
  | { type: "setDone"; action: string; done: boolean }
  | { type: "setOwner"; action: string; owner?: string }
  | { type: "setDue"; action: string; due?: string }
  | { type: "setReminder"; action: string; on: boolean };

export type Change =
  | { type: "edit"; meeting: string; edit: Edit }
  | { type: "delete"; meetings: string[] }
  | { type: "rewrite"; meeting: string };

// What the settings show of the installation.
export interface Info {
  version: string;
  directory: string;
}

export function parseEvent(text: string): CoreEvent | undefined {
  try {
    const event: unknown = JSON.parse(text);
    if (typeof event === "object" && event !== null && "type" in event) return event as CoreEvent;
  } catch {
    // Not an event: a fault of the app, which the tests show.
  }
  return undefined;
}

export function minutesOf(meeting: Meeting): Minutes | undefined {
  return meeting.minutes.type === "written" ? meeting.minutes.minutes : undefined;
}
