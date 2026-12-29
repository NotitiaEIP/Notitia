import { defaultTitle } from "./format";
import { empty, entryOf, hasTag, isTrashed, minutesShown } from "./organisation";
import { type Prefs, defaults } from "./prefs";
import type { Action, Arrival, ConnectionEnd, CoreEvent, EngineKind, EngineName, Engines, FileEnd, Info, KeepAudio, LinkedDevice, Meeting, Organisation, People, Recorder, Refusal, Stage, Verdict } from "./wire";

// What the list shows: every meeting, the pinned ones, a folder, a tag, or the trash. Actions is a page of its own.
export type Nav =
  | { kind: "all" }
  | { kind: "pinned" }
  | { kind: "actions" }
  | { kind: "folder"; id: string }
  | { kind: "tag"; name: string }
  | { kind: "trash" };

export interface State {
  // False until the core has listed the meetings.
  ready: boolean;
  // Why the core could not be opened, a code of the app.
  openError?: string;
  info?: Info;
  demo: boolean;
  // The most recent first, without their lines: the order the core gives them.
  meetings: Meeting[];
  // The stage of each meeting that is not ready, as the core says with the meeting: never one without the other.
  stages: Record<string, Stage>;
  // Meetings whose file is behind: the core is still writing them.
  unsaved: string[];
  recorder: Recorder;
  // Whether the recording under way hears the computer too, as the app last told it.
  computerSound?: boolean;
  engines: Engines;
  // How long the audio stays, as the core says once the meetings are listed.
  keepAudio?: KeepAudio;
  organisation: Organisation;
  // Who is who, as the core says before the meetings and at each change of a name.
  people: People;
  // The devices linked to this computer, as the core says once the meetings are listed and at each change.
  devices: LinkedDevice[];
  // The conflicts of meetings the user has not read, as the core says once the meetings are listed and at each change.
  conflicts?: Extract<CoreEvent, { type: "conflicts" }>;
  // The meetings that came from elsewhere and that the user has not opened here, as the core says once the meetings
  // are listed and at each change.
  unopened: string[];
  // The meetings arrived since the window opened whose row has not shown yet, with where each came from: their row
  // glows once, when it first shows. Never told by the core.
  fresh: Record<string, Arrival>;
  // The rows glowing, since when (performance.now()), with the line that says where they came from.
  glowing: Record<string, { arrived: Arrival; since: number }>;
  // The end of the last connection to this computer, and how many have ended: the panel of a QR reads only those that
  // ended after it showed it.
  connection?: { end: ConnectionEnd; count: number };
  prefs: Prefs;
  nav: Nav;
  search: string;
  selectedId?: string;
  // The selected meeting whole, with its lines.
  detail?: Meeting;
  detailError?: string;
}

export const initial: State = {
  ready: false,
  demo: false,
  meetings: [],
  stages: {},
  unsaved: [],
  unopened: [],
  fresh: {},
  glowing: {},
  recorder: { state: "idle" },
  engines: { speech: [], text: [], embedding: [], refused: [] },
  organisation: empty,
  people: { colours: {}, meetings: {} },
  devices: [],
  prefs: defaults,
  nav: { kind: "all" },
  search: "",
};

export function without<T>(record: Record<string, T>, ids: Iterable<string>): Record<string, T> {
  const left = { ...record };
  for (const id of ids) delete left[id];
  return left;
}

// What the core says, applied to what the window shows. The window keeps no copy that it changes itself
// (docs/adr/0004-pont-json.md): a request goes out, an event comes back.
export function reduce(state: State, event: CoreEvent): State {
  switch (event.type) {
    case "listed":
      return { ...state, ready: true, meetings: event.meetings, stages: event.stages ?? {} };
    case "changed": {
      const id = event.meeting.id;
      const others = state.meetings.filter((meeting) => meeting.id !== id);
      const at = Math.min(Math.max(event.at, 0), others.length);
      const meetings = [...others.slice(0, at), event.meeting, ...others.slice(at)];
      const stages = event.stage ? { ...state.stages, [id]: event.stage } : without(state.stages, [id]);
      if (!event.arrived) return { ...state, meetings, stages };
      return { ...state, meetings, stages, fresh: { ...state.fresh, [id]: event.arrived } };
    }
    case "stages":
      return { ...state, stages: event.meetings };
    case "removed": {
      const gone = new Set(event.meetings);
      const selectedGone = state.selectedId !== undefined && gone.has(state.selectedId);
      return {
        ...state,
        meetings: state.meetings.filter((meeting) => !gone.has(meeting.id)),
        stages: without(state.stages, gone),
        unsaved: state.unsaved.filter((id) => !gone.has(id)),
        fresh: without(state.fresh, gone),
        glowing: without(state.glowing, gone),
        selectedId: selectedGone ? undefined : state.selectedId,
        detail: selectedGone ? undefined : state.detail,
      };
    }
    case "unsaved":
      return { ...state, unsaved: event.meetings };
    case "recorder": {
      const { type: _type, ...recorder } = event;
      return { ...state, recorder };
    }
    case "engines": {
      const { type: _type, ...engines } = event;
      return { ...state, engines };
    }
    case "organisation": {
      const { type: _type, ...organisation } = event;
      // A folder that no longer exists is no longer the one shown.
      const nav = state.nav;
      const gone = nav.kind === "folder" && !organisation.folders.some((folder) => folder.id === nav.id);
      return { ...state, organisation, nav: gone ? { kind: "all" } : nav };
    }
    case "people": {
      const held = event.whole ? { colours: {}, meetings: {} } : state.people;
      const meetings = { ...held.meetings };
      for (const id of event.gone ?? []) delete meetings[id];
      Object.assign(meetings, event.meetings);
      return { ...state, people: { colours: event.colours ?? held.colours, meetings } };
    }
    case "settings":
      return { ...state, keepAudio: event.keepAudio };
    case "devices":
      return { ...state, devices: event.devices };
    case "conflicts":
      return { ...state, conflicts: event };
    case "unopened":
      return { ...state, unopened: event.meetings };
    case "connection":
      return { ...state, connection: { end: event.end, count: (state.connection?.count ?? 0) + 1 } };
    case "computerSound":
      return { ...state, computerSound: event.heard };
    // A kind a newer core tells and this window does not know yet: the window goes on as it was, it never loses
    // its state for it.
    default:
      return state;
  }
}

// The place of a name in the palette, in its meeting, whatever its spelling there; out of the meeting, that of its
// person. None for a name the core has not told: it shows without a colour.
export function placeOf(people: People, meeting: string, name: string): number | undefined {
  const here = people.meetings[meeting]?.find((person) => person.name === name || person.otherSpellings?.includes(name));
  return here?.colour ?? people.colours[name];
}

export function titleOf(meeting: Meeting): string {
  const title = meeting.title?.trim();
  return title ? title : defaultTitle(meeting.startedAt);
}

// Lower case without accents: "reunion" finds "Réunion".
export function plain(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

export function matches(meeting: Meeting, query: string, organisation: Organisation = empty): boolean {
  const words = plain(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return true;
  const minutes = minutesShown(meeting);
  const haystack = plain(
    [
      titleOf(meeting),
      ...(meeting.speakers ?? []),
      ...(entryOf(organisation, meeting.id).tags ?? []),
      minutes?.summary ?? "",
      ...(minutes?.decisions ?? []),
      ...(minutes?.actions.flatMap((action) => [action.text, action.owner ?? ""]) ?? []),
    ].join("\n"),
  );
  return words.every((word) => haystack.includes(word));
}

function inNav(state: State, meeting: Meeting): boolean {
  const entry = entryOf(state.organisation, meeting.id);
  if (state.nav.kind === "trash") return entry.trashedAt !== undefined;
  if (entry.trashedAt !== undefined) return false;
  switch (state.nav.kind) {
    case "pinned":
      return entry.pinned === true;
    case "folder":
      return entry.folder === state.nav.id;
    case "tag":
      return hasTag(entry, state.nav.name);
    default:
      return true;
  }
}

// The meetings of the current view, found by the search, in the order the user chose. In the list of every meeting
// the pinned ones come first.
export function visibleMeetings(state: State): Meeting[] {
  const found = state.meetings.filter((meeting) => inNav(state, meeting) && matches(meeting, state.search, state.organisation));
  const by = state.prefs.sort;
  const ordered = [...found];
  if (by === "old") ordered.reverse();
  if (by === "title") ordered.sort((a, b) => titleOf(a).localeCompare(titleOf(b)));
  if (state.nav.kind === "all") {
    const pinned = (meeting: Meeting) => entryOf(state.organisation, meeting.id).pinned === true;
    return [...ordered.filter(pinned), ...ordered.filter((meeting) => !pinned(meeting))];
  }
  return ordered;
}

export interface Listed {
  meeting: Meeting;
  action: Action;
}

// Every action of every written minutes that is not in the trash, as the view of the actions shows them.
export function allActions(meetings: Meeting[], organisation: Organisation = empty): Listed[] {
  return meetings
    .filter((meeting) => !isTrashed(organisation, meeting.id))
    .flatMap((meeting) => (minutesShown(meeting)?.actions ?? []).map((action) => ({ meeting, action })));
}

// The ones still to do, the earliest due first, those with no due day last.
export function openActions(listed: Listed[]): Listed[] {
  const open = listed.filter(({ action }) => !action.done);
  return open.sort((a, b) => (a.action.due ?? "9999-99-99").localeCompare(b.action.due ?? "9999-99-99"));
}

// undefined for a meeting that is ready.
export function stageOf(state: State, id: string): Stage | undefined {
  return state.stages[id];
}

// Whether its transcript or its minutes are still owed: a file sent now carries what is written so far, as only the
// device that recorded it writes the rest (docs/adr/0020-lien-entre-appareils.md, rule 15). Each stage the core adds
// must be placed here.
export function owed(stage: Stage | undefined): boolean {
  if (stage === undefined) return false;
  switch (stage.type) {
    case "hearing":
    case "waitingToHear":
    case "writing":
    case "waitingToWrite":
    case "elsewhere":
      return true;
    case "failed":
    case "neverWritten":
    case "nothingHeard":
      return false;
    default:
      return stage satisfies never;
  }
}

// The name of the device a meeting waits for, while it is linked to this computer.
export function owedBy(stage: Stage | undefined, devices: LinkedDevice[]): string | undefined {
  if (stage?.type !== "elsewhere") return undefined;
  return devices.find((linked) => linked.device === stage.device)?.name;
}

// What the window does with the end of a file it opened: show the meeting, say it was deleted here, ask the code
// again, or tell why the file does not open.
export type Opening =
  | { kind: "opened"; meeting: string }
  | { kind: "deleted" }
  | { kind: "wrongCode" }
  | { kind: "told"; why: "foreign" | "newer" | "damaged" | "failed" };

export function opening(end: FileEnd): Opening {
  switch (end.type) {
    case "imported": {
      const [meeting] = end.meetings;
      if (meeting) return { kind: "opened", meeting };
      return end.deleted.length > 0 ? { kind: "deleted" } : { kind: "told", why: "damaged" };
    }
    case "refused":
      if (end.why === "code") return { kind: "wrongCode" };
      if (end.why === "foreign" || end.why === "newer") return { kind: "told", why: end.why };
      return { kind: "told", why: end.why === "broken" ? "damaged" : "failed" };
    default:
      return { kind: "told", why: "failed" };
  }
}

// What the settings say of the engine that hears, or of the one that writes: the engine the core chose, or why it uses
// none. This app offers its models of a kind the preferred first, so the first refused is the one to put right.
export type EngineStatus = { kind: "ready"; engine: EngineName } | { kind: "refused"; why: Refusal } | { kind: "none" };

export function engineStatus(engines: Engines, kind: EngineKind): EngineStatus {
  const [chosen] = engines[kind];
  if (chosen) return { kind: "ready", engine: chosen };
  const refused = engines.refused.find((model) => model.kind === kind);
  return refused ? { kind: "refused", why: refused.why } : { kind: "none" };
}

// Looking again helps once a file is put in place or memory freed: never a processor that lacks the instructions, nor
// a model set aside until the next update of the app.
export function canRetry(status: EngineStatus): boolean {
  if (status.kind === "refused") return status.why !== "unsupported" && status.why !== "crashed";
  return status.kind === "none";
}

// Whether the recorder holds a meeting: from the first sound to the stop.
export function isRecording(recorder: Recorder): boolean {
  return recorder.state === "recording" || recorder.state === "paused" || recorder.state === "interrupted";
}

// What the small window of a recording shows, above a call. Nothing once the recording is over: it is hidden then.
export interface FloatingFace {
  mark: "live" | "paused" | "alert";
  recordedMs: number;
  // Only while sound comes in, from 0 to 1.
  level?: number;
  toggle: "pause" | "resume";
}

export function floatingFace(recorder: Recorder): FloatingFace | undefined {
  switch (recorder.state) {
    case "recording":
      return { mark: "live", recordedMs: recorder.recordedMs, level: Math.min(1, Math.max(0, recorder.level)), toggle: "pause" };
    case "paused":
      return { mark: "paused", recordedMs: recorder.recordedMs, toggle: "resume" };
    case "interrupted":
      return { mark: "alert", recordedMs: recorder.recordedMs, toggle: "resume" };
    default:
      return undefined;
  }
}

// The QR shown in the panel « Appareils »: its text, until when it lives, and how many connections had ended before it.
export interface Invitation {
  qr: string;
  until: number;
  endedBefore: number;
}

// What the panel of a QR shows. A stranger on the network, or a phone that scanned an old code, ends its connection as
// broken or cut before opening: the QR still lives, and the phone tells its own user. Once the QR has given its answer
// (`before`: linked, refused, cut or expired), it stays, whatever a stranger's connection says after.
export type LinkStep =
  | { kind: "idle" }
  | { kind: "failed"; code: string }
  | { kind: "showing"; qr: string; leftMs: number }
  | { kind: "expired" }
  | { kind: "linked"; name?: string }
  | { kind: "refused"; why: Verdict }
  | { kind: "cut" };

export function linkStep(state: Pick<State, "connection" | "devices">, invitation: Invitation | undefined, now: number, failed?: string, before?: LinkStep): LinkStep {
  if (failed) return { kind: "failed", code: failed };
  if (!invitation) return { kind: "idle" };
  if (before && before.kind !== "idle" && before.kind !== "showing" && before.kind !== "failed") return before;
  const { connection } = state;
  // Only the end of a pairing answers the QR: a device already linked synchronises whenever it likes.
  if (connection && connection.count > invitation.endedBefore && connection.end.pairing) {
    const { end } = connection;
    if (end.type === "synced") return { kind: "linked", name: state.devices.find((device) => device.key === end.peer)?.name };
    if (end.type === "cut" && end.opened) return { kind: "cut" };
    if (end.type === "refused" && end.why === "expired") return { kind: "expired" };
    if (end.type === "refused" && end.why !== "broken") return { kind: "refused", why: end.why };
  }
  const leftMs = invitation.until - now;
  return leftMs > 0 ? { kind: "showing", qr: invitation.qr, leftMs } : { kind: "expired" };
}

type Listener = (state: State, previous: State) => void;

export class Store {
  state: State;
  // The views, which are built again when the language changes; and the app itself, which is built once.
  private views = new Set<Listener>();
  private permanent = new Set<Listener>();

  constructor(state: State = initial) {
    this.state = state;
  }

  subscribe(listener: Listener, options: { permanent?: boolean } = {}): () => void {
    const into = options.permanent ? this.permanent : this.views;
    into.add(listener);
    return () => into.delete(listener);
  }

  // Before the views are drawn again: the old ones no longer listen.
  dropViews(): void {
    this.views.clear();
  }

  set(change: Partial<State>): void {
    this.replace({ ...this.state, ...change });
  }

  dispatch(event: CoreEvent): void {
    this.replace(reduce(this.state, event));
  }

  private replace(next: State): void {
    const previous = this.state;
    this.state = next;
    for (const listener of [...this.permanent, ...this.views]) listener(next, previous);
  }
}
