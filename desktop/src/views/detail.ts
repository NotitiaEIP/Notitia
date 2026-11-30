import type { App } from "../app";
import { clock, dateLong, defaultTitle, duration, time } from "../format";
import { h, replace } from "../dom";
import { titleOf } from "../state";
import { t } from "../strings";
import type { Line, Meeting } from "../wire";
import { actionRow } from "./actionRow";

// One colour per voice in a meeting, next to the name (the colour carries a meaning, never decoration).
const voices = ["blue", "orange", "green", "pink", "teal", "yellow", "red"] as const;

function emptyState(title: string, body: string): HTMLElement {
  return h("div", { class: "empty" }, h("h2", {}, title), h("p", {}, body));
}

function transcriptList(meeting: Meeting, lines: Line[]): HTMLElement {
  const order = [...(meeting.speakers ?? [])];
  for (const line of lines) if (line.speaker && !order.includes(line.speaker)) order.push(line.speaker);
  return h(
    "ol",
    { class: "transcript" },
    ...lines.map((line) => {
      const said = line.text?.trim();
      const color = line.speaker ? voices[order.indexOf(line.speaker) % voices.length] : undefined;
      return h(
        "li",
        { class: said ? "line" : "line muted" },
        h("span", { class: "stamp" }, clock(line.atMs)),
        h(
          "div",
          { class: "line-body" },
          line.speaker && h("span", { class: `speaker voice-${color}` }, line.speaker),
          h("p", {}, said || t.detail.silent),
        ),
      );
    }),
  );
}

export function detailPane(app: App): HTMLElement {
  const root = h("section", { class: "detail-pane" });
  let pending = false;

  const render = () => {
    pending = false;
    const state = app.store.state;
    const summary = state.meetings.find((meeting) => meeting.id === state.selectedId);
    if (!summary) {
      return replace(root, emptyState(t.detail.noSelectionTitle, t.detail.noSelectionBody));
    }
    if (state.detailError) {
      return replace(root, emptyState(titleOf(summary), t.detail.unreadable));
    }
    const whole = state.detail?.id === summary.id ? state.detail : undefined;
    const meeting = whole ?? summary;
    const lines = whole?.transcript;
    const started = new Date(meeting.startedAt);

    const title = h("input", {
      class: "title-input",
      type: "text",
      value: meeting.title ?? "",
      placeholder: defaultTitle(meeting.startedAt),
      "aria-label": t.detail.title,
      maxlength: 120,
      onchange: (event: Event) =>
        void app.change({ type: "edit", meeting: meeting.id, edit: { type: "rename", title: (event.target as HTMLInputElement).value.trim() } }),
      onkeydown: (event: KeyboardEvent) => {
        if (event.key === "Enter") (event.target as HTMLInputElement).blur();
      },
    });

    const meta = [
      dateLong(started),
      time(started),
      meeting.durationMs > 0 ? duration(meeting.durationMs) : undefined,
      meeting.speakers?.length ? meeting.speakers.join(", ") : undefined,
    ].filter(Boolean);

    const sections: HTMLElement[] = [];
    const minutes = meeting.minutes;
    if (minutes.type === "written") {
      const { summary: text, decisions, actions } = minutes.minutes;
      sections.push(
        h("section", { class: "block" }, h("h2", {}, t.detail.summary), h("p", { class: "summary" }, text || t.detail.noSummary)),
        h(
          "section",
          { class: "block" },
          h("h2", {}, t.detail.decisions),
          decisions.length > 0
            ? h("ul", { class: "decisions" }, ...decisions.map((decision) => h("li", {}, decision)))
            : h("p", { class: "muted" }, t.detail.noDecisions),
        ),
        h(
          "section",
          { class: "block" },
          h("h2", {}, t.detail.actions),
          actions.length > 0
            ? h("ul", { class: "actions" }, ...actions.map((action) => actionRow(app, meeting, action)))
            : h("p", { class: "muted" }, t.detail.noActions),
        ),
      );
    } else {
      const noWriter = state.engines.text.length === 0;
      const message =
        minutes.type === "writing" ? (noWriter ? t.detail.writingNoEngine : t.detail.writingEngine) : minutes.type === "failed" ? t.detail.failed : t.detail.unavailable;
      sections.push(
        h(
          "section",
          { class: "block notice" },
          h("h2", {}, t.detail.summary),
          h("p", { class: "muted" }, message),
          minutes.type !== "writing" &&
            h(
              "button",
              { class: "button", type: "button", onclick: () => void app.change({ type: "rewrite", meeting: meeting.id }) },
              minutes.type === "failed" ? t.retry : t.detail.rewrite,
            ),
        ),
      );
    }

    const behind = meeting.transcribedMs !== undefined && meeting.transcribedMs < meeting.durationMs;
    sections.push(
      h(
        "section",
        { class: "block" },
        h("h2", {}, t.detail.transcript),
        lines === undefined
          ? false
          : lines.length > 0
            ? transcriptList(meeting, lines)
            : h("p", { class: "muted" }, state.engines.speech.length === 0 ? t.detail.noTranscriptNoEngine : t.detail.noTranscript),
        behind && lines !== undefined && lines.length > 0 && h("p", { class: "muted" }, t.detail.transcribedUpTo(clock(meeting.transcribedMs ?? 0), clock(meeting.durationMs))),
      ),
    );

    replace(
      root,
      h(
        "div",
        { class: "readable" },
        h("header", { class: "detail-head" }, title, h("p", { class: "muted meta" }, meta.join(" · "))),
        ...sections,
      ),
    );
  };

  // Typing a title or an owner is not interrupted by the core telling something else: the pane is drawn again once the
  // focus leaves it.
  root.addEventListener("focusout", () => {
    if (pending) queueMicrotask(() => !root.contains(document.activeElement) && render());
  });

  app.store.subscribe((state, previous) => {
    const meetingOf = (s: typeof state) => s.meetings.find((meeting) => meeting.id === s.selectedId);
    const same =
      state.selectedId === previous.selectedId &&
      state.detail === previous.detail &&
      state.detailError === previous.detailError &&
      meetingOf(state) === meetingOf(previous) &&
      state.engines === previous.engines;
    if (same) return;
    const active = document.activeElement;
    const typing = root.contains(active) && active instanceof HTMLInputElement;
    if (typing && state.selectedId === previous.selectedId) pending = true;
    else render();
  });
  render();
  return root;
}
