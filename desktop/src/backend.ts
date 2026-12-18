import type { Change, CoreEvent, FileEnd, FileSent, Info, Meeting, OrganisationChange } from "./wire";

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
  // A meeting sent to another device as a file, saved where the user chooses in the dialog of the system: undefined
  // when the dialog is closed. `name` is the file's and `title` the dialog's, in the language of the window: the name
  // shows in clear wherever the file goes, so it never holds the meeting's title nor its date.
  sendFile(meeting: string, name: string, title: string): Promise<FileSent | undefined>;
  // A meeting received as a file, picked in the dialog of the system: false when the dialog is closed. The app keeps
  // the file until `forgetFile`; the window never names a path.
  pickFile(title: string): Promise<boolean>;
  // Calls `waiting` each time a file waits for its code: dropped on the window, or opened with the app by the system,
  // at this launch too.
  receiveFiles(waiting: () => void): Promise<void>;
  // The file waiting, read with the code typed. It waits on after a wrong code, to be typed again.
  openFile(code: string): Promise<FileEnd>;
  forgetFile(): Promise<void>;
  // The window, behind others, asks to be looked at the way its system does: the icon in the taskbar flashes, or
  // bounces in the Dock. No notification: nothing of the meeting leaves the window.
  requestAttention(): Promise<void>;
}

export const SOUND_RATE = 16_000;
// The longest the core gives in one call (core/src/session.rs).
export const SOUND_CHUNK_MS = 60_000;
