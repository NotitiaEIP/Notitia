import type { App } from "../app";
import { arrivalLine } from "../arrivals";
import { conflictsOf } from "../conflicts";
import { dayKey, dayLabel, duration, time } from "../format";
import { h, replace } from "../dom";
import { icon } from "../icons";
import { daysLeft, entryOf, minutesShown } from "../organisation";
import { type State, isRecording, owed, owedBy, stageOf, titleOf, visibleMeetings } from "../state";
import { t } from "../strings";
import type { LinkedDevice, Meeting, Stage } from "../wire";

// What the line under the title says of a meeting that is not ready, as the card of the phone says it.
function stageLine(stage: Stage | undefined, share: number, devices: LinkedDevice[]): string | undefined {
  switch (stage?.type) {
    case undefined:
      return undefined;
    case "hearing":
      return t.list.hearing(Math.round(share * 100), stage.leftMs === undefined ? undefined : duration(stage.leftMs));
    case "waitingToHear":
    case "waitingToWrite":
      return t.list.waiting;
    case "writing":
      return t.list.pending;
    case "elsewhere":
      return t.list.elsewhere(owedBy(stage, devices));
    case "failed":
      return t.list.failed;
    case "neverWritten":
      return t.list.unavailable;
    case "nothingHeard":
      return t.list.nothingHeard;
  }
}

// The bar of a meeting heard glides to each window (GLIDE_MS, as the phone's), and a light crosses it while it moves:
// one pass, then a rest (LIGHT_MS, @keyframes progress-light in style.css).
const GLIDE_MS = 600;
const LIGHT_MS = 2400;
const EASE_OUT = "cubic-bezier(0.23, 1, 0.32, 1)";

// Each change of the state draws every row again: a bar drawn mid-glide goes on from where it was, and a row drawn
// for nothing new moves nothing. From the share each bar last went to, and since when.
const glides = new Map<string, { from: number; to: number; since: number }>();

function progress(id: string, share: number): HTMLElement {
  const now = performance.now();
  const last = glides.get(id);
  const glide = last?.to === share ? last : { from: last?.to ?? share, to: share, since: now };
  glides.set(id, glide);
  const width = (part: number) => `${(part * 100).toFixed(2)}%`;
  const fill = h("span", { class: "progress-fill" });
  // Through the CSSOM, which the window's policy allows where it refuses a style attribute. Every light on one clock,
  // so a row drawn again lights where it was.
  fill.style.width = width(glide.to);
  fill.style.setProperty("--light", `${-Math.round(now % LIGHT_MS)}ms`);
  const gone = now - glide.since;
  if (glide.from !== glide.to && gone < GLIDE_MS && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
    fill.animate([{ width: width(glide.from) }, { width: width(glide.to) }], { duration: GLIDE_MS, delay: -gone, easing: EASE_OUT });
  }
  return h("span", { class: "progress", "aria-hidden": "true" }, fill);
}

function row(app: App, meeting: Meeting, selected: boolean, recordingId: string | undefined, unsaved: boolean, inTrash: boolean): HTMLElement {
  const state = app.store.state;
  const entry = entryOf(state.organisation, meeting.id);
  const started = new Date(meeting.startedAt);
  const summary = minutesShown(meeting)?.summary;
  const live = meeting.id === recordingId;
  // The meeting being recorded is heard as it is said: its row says it records, without a bar.
  const stage = live ? undefined : stageOf(state, meeting.id);
  const share = stage?.type === "hearing" && meeting.durationMs > 0 ? Math.min(1, stage.heardMs / meeting.durationMs) : 0;
  const note = live ? t.list.recordingNow : stageLine(stage, share, state.devices);
  // What is owed is said before a summary, which a meeting heard again may still hold.
  const sub = live || owed(stage) ? note : summary || note;
  const tags = entry.tags ?? [];
  const toCheck = conflictsOf(state, meeting.id).length > 0;
  const unopened = state.unopened.includes(meeting.id);
  const glow = state.glowing[meeting.id];
  const element = h(
    "button",
    {
      class: ["meeting-row", selected && "selected", glow && "arriving"].filter(Boolean).join(" "),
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
      unopened && h("span", { class: "unopened-dot", role: "img", "aria-label": t.arrival.unopened }),
      entry.pinned && !inTrash && h("span", { class: "pinned-mark", title: t.nav.pinned }, icon("pin", 13)),
      h("span", { class: "meeting-title" }, titleOf(meeting)),
      h("span", { class: "meeting-time" }, time(started)),
    ),
    h("span", { class: sub === summary ? "meeting-sub" : "meeting-sub stage" }, sub ?? ""),
    glow
      ? h("span", { class: "meeting-meta arrival-from" }, arrivalLine(glow.arrived, state.devices))
      : h(
          "span",
          { class: "meeting-meta" },
          inTrash && entry.trashedAt !== undefined && h("span", {}, t.org.daysLeft(daysLeft(entry.trashedAt))),
          !live && meeting.durationMs > 0 && h("span", {}, duration(meeting.durationMs)),
          unsaved && h("span", {}, t.list.unsaved),
          toCheck && h("span", { class: "warn-text to-check" }, icon("alert", 13), t.conflicts.toCheck),
          ...tags.slice(0, 3).map((tag) => h("span", { class: "chip" }, tag)),
        ),
    stage?.type === "hearing" && progress(meeting.id, share),
  );
  // Each state change draws the rows again: the glow goes on from where it is, never starts over. Through the CSSOM,
  // which the window's policy allows where it refuses a style attribute.
  if (glow) element.style.setProperty("--arrived", `${-Math.round(performance.now() - glow.since)}ms`);
  return element;
}

// The meetings arrived out of sight in the list, above or below, and the first of them: what the pill says.
function away(list: HTMLElement, fresh: string[]): { first: HTMLElement; up: boolean; count: number } | undefined {
  const view = list.getBoundingClientRect();
  const rows = fresh
    .map((id) => list.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"]`))
    .filter((row): row is HTMLElement => row !== null && !halfShown(row, view));
  const first = rows.sort((a, b) => a.offsetTop - b.offsetTop)[0];
  if (!first) return undefined;
  return { first, up: first.getBoundingClientRect().top < view.top, count: rows.length };
}

// A row that only peeks has not been seen.
function halfShown(row: HTMLElement, view: DOMRect): boolean {
  const box = row.getBoundingClientRect();
  return (Math.min(view.bottom, box.bottom) - Math.max(view.top, box.top)) * 2 >= box.height;
}

// In front of the user: the window shown, the meetings' section, no sheet over it.
function inFront(): boolean {
  return document.visibilityState === "visible" && document.querySelector('.columns[data-section="meetings"]') !== null && document.querySelector("dialog[open]") === null;
}

// Whether the list shows the rows of these meetings, glowing or about to: then nothing else needs to say they came.
export function listShows(ids: string[]): boolean {
  return inFront() && ids.every((id) => document.querySelector(`.meeting-list [data-id="${CSS.escape(id)}"]`) !== null);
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
  const pill = h("button", { class: "arrivals-pill", type: "button", hidden: true });
  const root = h(
    "section",
    { class: "list-pane" },
    h("header", { class: "pane-header" }, heading, tools),
    h("div", { class: "search" }, icon("search", 15), search),
    h("div", { class: "list-frame" }, list, pill),
  );
  let target: HTMLElement | undefined;
  pill.addEventListener("click", () => {
    const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
    target?.scrollIntoView({ block: "center", behavior: reduced ? "auto" : "smooth" });
  });
  const showPill = () => {
    const found = inFront() ? away(list, Object.keys(app.store.state.fresh)) : undefined;
    target = found?.first;
    pill.hidden = found === undefined;
    if (found) replace(pill, icon("arrowUp", 14), t.arrival.waiting(found.count));
    pill.classList.toggle("down", found !== undefined && !found.up);
  };

  // A row of a meeting arrived is seen once at least half of it is in the list, in front of the user.
  let watching: IntersectionObserver | undefined;
  const watch = () => {
    watching?.disconnect();
    const fresh = Object.keys(app.store.state.fresh);
    if (fresh.length === 0) return;
    watching = new IntersectionObserver(
      (entries) => {
        if (!inFront()) return;
        const seen = entries.filter((entry) => entry.intersectionRatio >= 0.5).flatMap((entry) => (entry.target as HTMLElement).dataset["id"] ?? []);
        if (seen.length > 0) app.seen(seen);
      },
      { root: list, threshold: 0.5 },
    );
    for (const id of fresh) {
      const row = list.querySelector(`[data-id="${CSS.escape(id)}"]`);
      if (row) watching.observe(row);
    }
  };
  // Back in front: the rows on screen are looked at again. A list the language replaced looks no more.
  const look = () => {
    if (!root.isConnected) return watching?.disconnect();
    watch();
    showPill();
  };
  document.addEventListener("visibilitychange", look);
  document.addEventListener("close", look, true);
  list.addEventListener("scroll", showPill, { passive: true });

  const draw = () => {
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
    for (const id of glides.keys()) if (state.stages[id]?.type !== "hearing") glides.delete(id);
  };
  const render = () => {
    draw();
    look();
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
      state.stages === previous.stages &&
      state.search === previous.search &&
      state.selectedId === previous.selectedId &&
      state.unsaved === previous.unsaved &&
      state.nav === previous.nav &&
      state.organisation === previous.organisation &&
      state.conflicts === previous.conflicts &&
      state.unopened === previous.unopened &&
      state.fresh === previous.fresh &&
      state.glowing === previous.glowing &&
      state.devices === previous.devices &&
      state.prefs === previous.prefs &&
      recordingOf(state) === recordingOf(previous) &&
      isRecording(state.recorder) === isRecording(previous.recorder);
    if (!same) render();
  });
  draw();
  // Once the list is in the window.
  queueMicrotask(look);
  return root;
}

export function focusSearch(): void {
  document.querySelector<HTMLInputElement>(".search-input")?.focus();
}
