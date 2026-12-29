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
  // When the core erased the audio (docs/adr/0015-audio-30-jours.md): the transcript and the minutes stay.
  audioErasedAt?: string;
  modifiedAt: string;
  device: string;
  title?: string;
  speakers?: string[];
  edited?: Edited;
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

// How long the audio of a meeting stays, as the core applies it (docs/adr/0016-reglages-du-coeur.md).
export type KeepAudio = "untilHeard" | "day" | "week" | "month";

export interface EngineName {
  name: string;
  remote: boolean;
}

// Why the core does not use a model it was offered (core/src/engine/compiled.rs).
export type Refusal = "unsupported" | "missing" | "unreadable" | "failed" | "crashed";

// The work an engine does: what hears, what writes the minutes, what makes vectors.
export type EngineKind = "speech" | "text" | "embedding";

export interface Refused {
  kind: EngineKind;
  name: string;
  why: Refusal;
}

// Each kind, the chosen engine first, then the models offered and not used, in the order offered.
export interface Engines {
  speech: EngineName[];
  text: EngineName[];
  embedding: EngineName[];
  refused: Refused[];
}

export interface Folder {
  id: string;
  name: string;
}

// How the user filed a meeting, which the core keeps apart from it and syncs (docs/adr/0020-lien-entre-appareils.md,
// rule 39). A folder deleted since is left out.
export interface Entry {
  pinned?: boolean;
  folder?: string;
  tags?: string[];
  trashedAt?: string;
}

// What the user retyped by hand, laid over what the core wrote: lines by their place in the audio, in milliseconds.
export interface Edited {
  summary?: string;
  decisions?: string[];
  lines?: Record<string, string>;
}

export interface Organisation {
  folders: Folder[];
  meetings: Record<string, Entry>;
  // False when the key is missing: the filing is then empty and its changes are refused.
  writable: boolean;
}

export type OrganisationChange =
  | { type: "pin"; meeting: string; on: boolean }
  | { type: "moveToFolder"; meeting: string; folder: string | null }
  | { type: "tags"; meeting: string; tags: string[] }
  | { type: "trash"; meetings: string[] }
  | { type: "restore"; meetings: string[] }
  // For good, only what is in the trash: all of it when no meeting is named.
  | { type: "purge"; meetings?: string[] }
  | { type: "createFolder"; name: string }
  | { type: "renameFolder"; folder: string; name: string }
  | { type: "deleteFolder"; folder: string };

// A device linked to this one (docs/adr/0020-lien-entre-appareils.md, rule 19). The core never lists this one.
export interface LinkedDevice {
  key: string;
  device: string;
  name: string;
  // When it last synced with this computer: absent until it has.
  syncedAt?: string;
}

// Why two devices did not open, or one was refused on the way (rule 22).
export type Verdict = "newer" | "older" | "forgotten" | "unknown" | "expired" | "broken" | "locked";

// A value two devices wrote and one lost: meeting is null for the settings and the devices. Never a word of a meeting.
export interface Conflict {
  meeting: string | null;
  what: string;
  kept: string;
  lost: string;
}

// A conflict shown to the user, named as the core noted it: sent back, never read.
export type Shown = Pick<Conflict, "what" | "kept" | "lost">;

// What a conflict changed, as the core names it: of is its name of the value ("title", "done"...), text the action's,
// absent when the minutes no longer hold it.
export interface ConflictSubject {
  of: string;
  text?: string;
}

// Whose version a side is: "here", "linked" with the device's name, or "another".
export interface ConflictSide {
  is: string;
  name?: string;
}

// One line of a meeting's banner, as the core names it: kept and lost absent both when the two versions were written
// under one device's name, and shown the conflicts it says, sent back once the user has read them.
export interface ConflictLine {
  subject: ConflictSubject;
  kept?: ConflictSide;
  lost?: ConflictSide;
  shown: Shown[];
}

// How a connection ended (core/tests/fixtures/bridge/connection.json). `pairing` marks the end of a QR scanned, apart
// from the synchronisations of the devices already linked, which reach this computer at any time.
export type ConnectionEnd = (
  | { type: "synced"; peer: string; documents: number; audios: number; conflicts: Conflict[] }
  | { type: "refused"; why: Verdict }
  | { type: "cut"; opened: boolean }
) & { pairing?: true };

// How a meeting sent as a file ended, written or opened (core/tests/fixtures/bridge/file.json). An import names the
// meetings it added or changed, and apart the ones deleted on this computer, which it does not bring back.
export type FileEnd =
  | { type: "written"; meetings: number; audios: number }
  | { type: "imported"; meetings: string[]; audios: number; conflicts: Conflict[]; deleted: string[] }
  | { type: "refused"; why: "code" | "foreign" | "newer" | "broken" | "locked" | "absent" }
  | { type: "cut" };

// A file saved: how it ended, and once written the code that opens it, to give apart.
export interface FileSent {
  end: FileEnd;
  code?: string;
}

// A person of one meeting, with the place in the palette no other person of the meeting has while there are places
// left, and the other ways the meeting writes them: "Clement" in the minutes beside "Clément" who spoke.
export interface Named {
  name: string;
  colour: number;
  otherSpellings?: string[];
}

// Who is who, as the core colours people for every app (docs/adr/0024-personnes.md): each spelling with the place of
// its person, and the people of each meeting that names someone, each once.
export interface People {
  colours: Record<string, number>;
  meetings: Record<string, Named[]>;
}

// What the core tells of who is who: the whole table at launch, then only what moved, the meetings whose people
// changed, those that left the table, and every colour only when one moved.
export interface PeopleChange {
  whole?: boolean;
  colours?: Record<string, number>;
  meetings: Record<string, Named[]>;
  gone?: string[];
}

// Where a meeting new here came from: a linked device, by its key, or a file read.
export type Arrival = { type: "link"; key: string } | { type: "file" };

// Where a meeting stands, as the core says beside it (core/src/stage.rs, docs/adr/0025-etat-d-une-reunion.md). A
// meeting the core says nothing of is ready. leftMs once the core has seen its pace; device as LinkedDevice.device.
export type Stage =
  | { type: "hearing"; heardMs: number; leftMs?: number }
  | { type: "waitingToHear" }
  | { type: "writing" }
  | { type: "waitingToWrite" }
  | { type: "elsewhere"; device: string; owes: "transcript" | "minutes" }
  | { type: "failed" }
  | { type: "neverWritten" }
  // Minutes of no word, as the engine failed on every passage: not a meeting where nothing was said.
  | { type: "nothingHeard" };

export type CoreEvent =
  // With the stage of each meeting that is not ready.
  | { type: "listed"; meetings: Meeting[]; stages?: Record<string, Stage> }
  // arrived once, when it came new from another device or a file. stage left out when it is ready.
  | { type: "changed"; meeting: Meeting; at: number; arrived?: Arrival; stage?: Stage }
  // Every stage that is not ready, once the engines of this computer moved some: never at a change of a meeting.
  | { type: "stages"; meetings: Record<string, Stage> }
  | { type: "removed"; meetings: string[] }
  | { type: "unsaved"; meetings: string[] }
  | ({ type: "recorder" } & Recorder)
  | ({ type: "engines" } & Engines)
  | { type: "settings"; keepAudio: KeepAudio }
  | ({ type: "organisation" } & Organisation)
  // Before the meetings that bring a name, and after a removal: a name never shows without its colour.
  | ({ type: "people" } & PeopleChange)
  | { type: "devices"; devices: LinkedDevice[] }
  // The values of meetings two devices wrote, of which this one kept one, until the user reads them, named by the core.
  | { type: "conflicts"; meetings: { meeting: string; lines: ConflictLine[] }[] }
  // The meetings that came from elsewhere and that the user has not opened on this computer yet.
  | { type: "unopened"; meetings: string[] }
  // Told by the app, not the core, at the end of each connection to this computer (host/src/link.rs).
  | { type: "connection"; end: ConnectionEnd }
  // Told by the app at each start and resume, and when it changes mid-meeting: whether what the computer plays, the
  // voices of a call, is recorded beside the microphone.
  | { type: "computerSound"; heard: boolean };

export type Edit =
  | { type: "rename"; title: string }
  | { type: "setDone"; action: string; done: boolean }
  | { type: "setOwner"; action: string; owner?: string }
  // today is the computer's: the core counts from it the last day an action may be due on, and refuses a date out of
  // the days it offers (docs/adr/0017-tableau-des-actions.md).
  | { type: "setDue"; action: string; due?: string; today: string }
  | { type: "setReminder"; action: string; on: boolean }
  // Without its text, what the core wrote is shown again.
  | { type: "retypeSummary"; text?: string }
  | { type: "retypeDecisions"; decisions?: string[] }
  | { type: "retypeLine"; atMs: number; text?: string };

export type Change =
  | { type: "edit"; meeting: string; edit: Edit }
  | { type: "delete"; meetings: string[] }
  | { type: "rewrite"; meeting: string }
  // For good, on every linked device after the next synchronisation.
  | { type: "forgetDevice"; key: string }
  // The user read the conflicts of a meeting, on this computer only: the ones shown, so that one noted since stays
  // unread, or all of them when none is named.
  | { type: "dismissConflicts"; meeting: string; conflicts?: Shown[] }
  // The user opened a meeting, on this computer only: one that came from elsewhere is no longer unopened.
  | { type: "opened"; meeting: string };

// What the settings show of the installation.
export interface Info {
  version: string;
  directory: string;
  // "ready", or "vault" when the vault of the system does not answer: nothing is recorded or saved.
  key: "ready" | "vault";
  // The model to put in place by hand, and where: the settings show it while the core says it is missing.
  model: { folder: string; file: string; bytes: number } | null;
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
