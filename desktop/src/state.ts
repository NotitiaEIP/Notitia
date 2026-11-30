import { defaultTitle } from "./format";
import { type Prefs, defaults } from "./prefs";
import { type Action, type CoreEvent, type Engines, type Info, type Meeting, type Recorder, minutesOf } from "./wire";

// What the window shows: the meetings, or the actions of all of them on a page of their own.
export type Nav = { kind: "all" } | { kind: "actions" };

export interface State {
  // False until the core has listed the meetings.
  ready: boolean;
  // Why the core could not be opened, a code of the app.
  openError?: string;
  info?: Info;
  demo: boolean;
  // The most recent first, without their lines: the order the core gives them.
  meetings: Meeting[];
  // Meetings whose file is behind: the core is still writing them.
  unsaved: string[];
  // Told by the core like everything else; no screen shows it yet.
  recorder: Recorder;
  engines: Engines;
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
  unsaved: [],
  recorder: { state: "idle" },
  engines: { speech: [], text: [], embedding: [] },
  prefs: defaults,
  nav: { kind: "all" },
  search: "",
};

// What the core says, applied to what the window shows. The window keeps no copy that it changes itself
// (docs/adr/0004-pont-json.md): a request goes out, an event comes back.
export function reduce(state: State, event: CoreEvent): State {
  switch (event.type) {
    case "listed":
      return { ...state, ready: true, meetings: event.meetings };
    case "changed": {
      const others = state.meetings.filter((meeting) => meeting.id !== event.meeting.id);
      const at = Math.min(Math.max(event.at, 0), others.length);
      return { ...state, meetings: [...others.slice(0, at), event.meeting, ...others.slice(at)] };
    }
    case "removed": {
      const gone = new Set(event.meetings);
      const selectedGone = state.selectedId !== undefined && gone.has(state.selectedId);
      return {
        ...state,
        meetings: state.meetings.filter((meeting) => !gone.has(meeting.id)),
        unsaved: state.unsaved.filter((id) => !gone.has(id)),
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
      const { speech, text, embedding } = event;
      return { ...state, engines: { speech, text, embedding } };
    }
  }
}

export function titleOf(meeting: Meeting): string {
  const title = meeting.title?.trim();
  return title ? title : defaultTitle(meeting.startedAt);
}

// Lower case without accents: "reunion" finds "Réunion".
export function plain(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

export function matches(meeting: Meeting, query: string): boolean {
  const words = plain(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return true;
  const minutes = minutesOf(meeting);
  const haystack = plain(
    [
      titleOf(meeting),
      ...(meeting.speakers ?? []),
      minutes?.summary ?? "",
      ...(minutes?.decisions ?? []),
      ...(minutes?.actions.flatMap((action) => [action.text, action.owner ?? ""]) ?? []),
    ].join("\n"),
  );
  return words.every((word) => haystack.includes(word));
}

// The meetings found by the search, in the order the user chose.
export function visibleMeetings(state: State): Meeting[] {
  const found = state.meetings.filter((meeting) => matches(meeting, state.search));
  const by = state.prefs.sort;
  if (by === "old") found.reverse();
  if (by === "title") found.sort((a, b) => titleOf(a).localeCompare(titleOf(b)));
  return found;
}

export interface Listed {
  meeting: Meeting;
  action: Action;
}

// Every action of every written minutes, as the view of the actions shows them.
export function allActions(meetings: Meeting[]): Listed[] {
  return meetings.flatMap((meeting) => (minutesOf(meeting)?.actions ?? []).map((action) => ({ meeting, action })));
}

// The ones still to do, the earliest due first, those with no due day last.
export function openActions(listed: Listed[]): Listed[] {
  const open = listed.filter(({ action }) => !action.done);
  return open.sort((a, b) => (a.action.due ?? "9999-99-99").localeCompare(b.action.due ?? "9999-99-99"));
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
