import type { App } from "../app";
import { conflictsOf } from "../conflicts";
import { dayKey, dayLabel, duration, time } from "../format";
import { h, replace } from "../dom";
import { icon } from "../icons";
import { daysLeft, entryOf, minutesShown } from "../organisation";
import { type State, isRecording, titleOf, visibleMeetings } from "../state";
import { t } from "../strings";
import type { Meeting } from "../wire";

function status(meeting: Meeting, recordingId: string | undefined): string | undefined {
  if (meeting.id === recordingId) return t.list.recordingNow;
  switch (meeting.minutes.type) {
    case "writing":
      return t.list.pending;
    case "failed":
      return t.list.failed;
    case "unavailable":
      return t.list.unavailable;
    case "written":
      return undefined;
  }
}

function row(app: App, meeting: Meeting, selected: boolean, recordingId: string | undefined, unsaved: boolean, inTrash: boolean): HTMLElement {
  const state = app.store.state;
  const entry = entryOf(state.organisation, meeting.id);
  const started = new Date(meeting.startedAt);
  const summary = minutesShown(meeting, state.organisation)?.summary;
  const note = status(meeting, recordingId);
  const live = meeting.id === recordingId;
  const tags = entry.tags ?? [];
  const toCheck = conflictsOf(state, meeting.id).length > 0;
  return h(
    "button",
    {
      class: selected ? "meeting-row selected" : "meeting-row",
      type: "button",
      role: "option",
      "aria-selected": selected ? "true" : "false",
      "data-id": meeting.id,
      onclick: () => app.select(meeting.id),
    },
    h(
      "span",
      { class: "meeting-line" },
      live && h("span", { class: "live-dot", "aria-hidden": "true" }),
      entry.pinned && !inTrash && h("span", { class: "pinned-mark", title: t.nav.pinned }, icon("pin", 13)),
      h("span", { class: "meeting-title" }, titleOf(meeting)),
      h("span", { class: "meeting-time" }, time(started)),
    ),
    h("span", { class: "meeting-sub" }, summary ? summary : (note ?? "")),
    h(
      "span",
      { class: "meeting-meta" },
      inTrash && entry.trashedAt !== undefined && h("span", {}, t.org.daysLeft(daysLeft(entry.trashedAt))),
      !live && meeting.durationMs > 0 && h("span", {}, duration(meeting.durationMs)),
      unsaved && h("span", {}, t.list.unsaved),
      toCheck && h("span", { class: "warn-text to-check" }, icon("alert", 13), t.conflicts.toCheck),
      ...tags.slice(0, 3).map((tag) => h("span", { class: "chip" }, tag)),
    ),
  );
}

function title(state: State): string {
  switch (state.nav.kind) {
    case "pinned":
      return t.nav.pinned;
    case "trash":
      return t.nav.trash;
    case "tag":
      return `#${state.nav.name}`;
    case "folder": {
      const id = state.nav.id;
      return state.organisation.folders.find((folder) => folder.id === id)?.name ?? t.nav.folders;
    }
    default:
      return t.sections.meetings;
  }
}

function emptyFor(state: State): [string, string] {
  if (state.search.trim() !== "") return [t.list.noResultTitle, t.list.noResultBody];
  switch (state.nav.kind) {
    case "pinned":
      return [t.org.pinnedEmptyTitle, t.org.pinnedEmptyBody];
    case "trash":
      return [t.org.trashEmptyTitle, t.org.trashEmptyBody];
    case "folder":
      return [t.org.folderEmptyTitle, t.org.folderEmptyBody];
    case "tag":
      return [t.org.tagEmptyTitle, ""];
    default:
      return [t.list.emptyTitle, t.list.emptyBody];
  }
}

export function meetingList(app: App, record: () => void): HTMLElement {
  const search = h("input", {
    class: "search-input",
    type: "search",
    placeholder: t.search,
    "aria-label": t.search,
    autocomplete: "off",
    spellcheck: "false",
    value: app.store.state.search,
    oninput: (event: Event) => app.setSearch((event.target as HTMLInputElement).value),
  });
  const list = h("div", { class: "meeting-list", role: "listbox", "aria-label": t.sections.meetings });
  const heading = h("h1", {});
  const tools = h("div", { class: "pane-tools" });
  const root = h(
    "section",
    { class: "list-pane" },
    h("header", { class: "pane-header" }, heading, tools),
    h("div", { class: "search" }, icon("search", 15), search),
    list,
  );

  const render = () => {
    const state = app.store.state;
    const visible = visibleMeetings(state);
    const inTrash = state.nav.kind === "trash";
    const recordingId = "meeting" in state.recorder ? state.recorder.meeting : undefined;
    heading.textContent = title(state);

    if (inTrash) {
      replace(
        tools,
        h("button", { class: "button danger", type: "button", disabled: visible.length === 0, onclick: () => void app.emptyTrash() }, icon("trash", 16), t.org.emptyTrash),
      );
    } else {
      replace(tools, h("button", { class: "button record", type: "button", disabled: isRecording(state.recorder), onclick: record }, icon("mic", 16), t.record));
    }

    if (!state.ready) return replace(list);
    if (visible.length === 0) {
      const [heading2, body] = emptyFor(state);
      return replace(list, h("div", { class: "empty small" }, h("h2", {}, heading2), body && h("p", {}, body)));
    }
    const rows: HTMLElement[] = inTrash ? [h("p", { class: "trash-info" }, t.org.trashInfo)] : [];
    let group = "";
    for (const meeting of visible) {
      const started = new Date(meeting.startedAt);
      if (state.nav.kind === "all" && state.prefs.sort !== "title" && dayKey(started) !== group) {
        group = dayKey(started);
        rows.push(h("h2", { class: "group" }, dayLabel(started)));
      }
      rows.push(row(app, meeting, meeting.id === state.selectedId, recordingId, state.unsaved.includes(meeting.id), inTrash));
    }
    replace(list, ...rows);
  };

  // Up and down move the choice, as in any list of the system.
  list.addEventListener("keydown", (event) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const visible = visibleMeetings(app.store.state);
    const at = visible.findIndex((meeting) => meeting.id === app.store.state.selectedId);
    const next = visible[Math.min(visible.length - 1, Math.max(0, at + (event.key === "ArrowDown" ? 1 : -1)))];
    if (!next) return;
    event.preventDefault();
    app.select(next.id);
    queueMicrotask(() => list.querySelector<HTMLElement>(`[data-id="${CSS.escape(next.id)}"]`)?.focus());
  });

  const recordingOf = (state: State) => ("meeting" in state.recorder ? state.recorder.meeting : undefined);
  app.store.subscribe((state, previous) => {
    const same =
      state.ready === previous.ready &&
      state.meetings === previous.meetings &&
      state.search === previous.search &&
      state.selectedId === previous.selectedId &&
      state.unsaved === previous.unsaved &&
      state.nav === previous.nav &&
      state.organisation === previous.organisation &&
      state.conflicts === previous.conflicts &&
      state.prefs === previous.prefs &&
      recordingOf(state) === recordingOf(previous) &&
      isRecording(state.recorder) === isRecording(previous.recorder);
    if (!same) render();
  });
  render();
  return root;
}

export function focusSearch(): void {
  document.querySelector<HTMLInputElement>(".search-input")?.focus();
}
