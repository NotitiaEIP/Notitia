import type { App } from "../app";
import { dayKey, dayLabel, duration, time } from "../format";
import { h, replace } from "../dom";
import { icon } from "../icons";
import { titleOf, visibleMeetings } from "../state";
import { t } from "../strings";
import { type Meeting, minutesOf } from "../wire";

function status(meeting: Meeting): string | undefined {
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

function row(app: App, meeting: Meeting, selected: boolean, unsaved: boolean): HTMLElement {
  const started = new Date(meeting.startedAt);
  const summary = minutesOf(meeting)?.summary;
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
    h("span", { class: "meeting-line" }, h("span", { class: "meeting-title" }, titleOf(meeting)), h("span", { class: "meeting-time" }, time(started))),
    h("span", { class: "meeting-sub" }, summary ? summary : (status(meeting) ?? "")),
    h(
      "span",
      { class: "meeting-meta" },
      meeting.durationMs > 0 && h("span", {}, duration(meeting.durationMs)),
      unsaved && h("span", {}, t.list.unsaved),
    ),
  );
}

export function meetingList(app: App): HTMLElement {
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
  const root = h(
    "section",
    { class: "list-pane" },
    h("header", { class: "pane-header" }, h("h1", {}, t.sections.meetings)),
    h("div", { class: "search" }, icon("search", 15), search),
    list,
  );

  const render = () => {
    const state = app.store.state;
    const visible = visibleMeetings(state);
    if (!state.ready) return replace(list);
    if (visible.length === 0) {
      const searching = state.search.trim() !== "";
      const [title, body] = searching ? [t.list.noResultTitle, t.list.noResultBody] : [t.list.emptyTitle, t.list.emptyBody];
      return replace(list, h("div", { class: "empty small" }, h("h2", {}, title), h("p", {}, body)));
    }
    const rows: HTMLElement[] = [];
    let group = "";
    for (const meeting of visible) {
      const started = new Date(meeting.startedAt);
      if (state.prefs.sort !== "title" && dayKey(started) !== group) {
        group = dayKey(started);
        rows.push(h("h2", { class: "group" }, dayLabel(started)));
      }
      rows.push(row(app, meeting, meeting.id === state.selectedId, state.unsaved.includes(meeting.id)));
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

  app.store.subscribe((state, previous) => {
    const same =
      state.ready === previous.ready &&
      state.meetings === previous.meetings &&
      state.search === previous.search &&
      state.selectedId === previous.selectedId &&
      state.unsaved === previous.unsaved &&
      state.prefs === previous.prefs;
    if (!same) render();
  });
  render();
  return root;
}

export function focusSearch(): void {
  document.querySelector<HTMLInputElement>(".search-input")?.focus();
}
