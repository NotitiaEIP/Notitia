import type { Change, CoreEvent, Info, Meeting, OrganisationChange } from "./wire";

// A refusal of the app, as a code: nothing a meeting holds ever rides on an error (product rule 1).
export class BackendError extends Error {
  constructor(readonly code: string) {
    super(code);
  }
}

export type RecordingCommand = "pause" | "resume" | "stop" | "dismiss";

// What the window asks of the app. Tauri answers it with the core; the demo answers it in memory, for the design.
export interface Backend {
  readonly demo: boolean;
  // Listens first, then opens, so no event is missed. Rejects with a code when the meetings cannot be opened.
  open(onEvent: (event: CoreEvent) => void): Promise<Info>;
  apply(change: Change): Promise<void>;
  // What the app keeps beside the core: folders, tags, pins, the trash, text retyped by hand.
  organise(change: OrganisationChange): Promise<void>;
  // Deletes what has been thirty days in the trash.
  maintain(): Promise<void>;
  meeting(id: string): Promise<Meeting>;
  // 16-bit samples at 16 kHz, one channel, a minute at most.
  sound(id: string, fromMs: number, lengthMs: number): Promise<Int16Array>;
  startRecording(offsetMinutes: number, device?: string): Promise<void>;
  recording(command: RecordingCommand): Promise<void>;
  microphones(): Promise<string[]>;
  // Looks at the models again, once one is put in place by hand or memory freed: the core answers with `engines`.
  retryModel(): Promise<void>;
  // The text of the QR a phone scans to link to this computer, which listens while it lives: 5 minutes at most, until a
  // phone is linked, or until `stopInviting`. `fallback` names the computer when its system gives no name. Rejects with
  // `offline` (no local network) or `locked` (the core cannot link now).
  invite(fallback: string): Promise<string>;
  stopInviting(): Promise<void>;
}

export const SOUND_RATE = 16_000;
// The longest the core gives in one call (core/src/session.rs).
export const SOUND_CHUNK_MS = 60_000;
