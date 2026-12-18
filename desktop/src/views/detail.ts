import type { App } from "../app";
import { conflictLines, conflictText, conflictsOf } from "../conflicts";
import { clock, dateLong, defaultTitle, duration, time } from "../format";
import { h, replace } from "../dom";
import { icon } from "../icons";
import { daysLeft, editedLine, entryOf, hasEdits, minutesShown } from "../organisation";
import { isRecording, owedBy, placeOf, stageOf, titleOf } from "../state";
import { t } from "../strings";
import type { Edit, Line, Meeting, Stage } from "../wire";
import { actionRow } from "./actionRow";
import { sendMeeting } from "./meetingFile";
import { openSettings } from "./settings";

function emptyState(title: string, body: string): HTMLElement {
  return h("div", { class: "empty" }, h("h2", {}, title), h("p", {}, body));
}

function playerBar(app: App, meeting: Meeting): { bar: HTMLElement; release: () => void } {
  const { player } = app;
  const button = h("button", { class: "button", type: "button" });
  const range = h("input", { class: "seek", type: "range", min: 0, max: meeting.durationMs, step: 1000, value: 0, "aria-label": t.detail.listen });
  const where = h("span", { class: "player-time" });
  const draw = () => {
    const position = player.position();
    replace(button, icon(player.playing ? "pause" : "play", 16), player.playing ? t.detail.pause : t.detail.listen);
    if (document.activeElement !== range) range.value = String(position);
    where.textContent = `${clock(position)} / ${clock(meeting.durationMs)}`;
  };
  button.addEventListener("click", () => (player.playing ? player.pause() : void player.play()));
  range.addEventListener("change", () => void player.play(Number(range.value)));
  const stop = player.subscribe(draw);
  draw();
  return { bar: h("div", { class: "player" }, button, range, where), release: stop };
}

// A textarea that saves what the user typed when they leave it, and grows with it.
function field(value: string, label: string, save: (text: string) => void, rows = 3): HTMLTextAreaElement {
  const area = h("textarea", { class: "text-area", rows, "aria-label": label, spellcheck: "true" });
  area.value = value;
  const fit = () => {
    area.style.height = "auto";
    area.style.height = `${area.scrollHeight + 2}px`;
  };
  area.addEventListener("input", fit);
  area.addEventListener("change", () => save(area.value));
  queueMicrotask(fit);
  return area;
}

// What the minutes block says of minutes there is nothing to read of, as the phone's screen says it. owedBy names the
// device that recorded it, while it is linked to this computer.
function notice(stage: Stage | undefined, owedBy: string | undefined): string {
  switch (stage?.type) {
    case "hearing":
    case "waitingToHear":
      return t.detail.writingAfterTranscript;
    case "writing":
      return t.detail.writingEngine;
    case "waitingToWrite":
      return t.detail.writingNoEngine;
    case "elsewhere":
      return stage.owes === "transcript" ? t.detail.heardElsewhere(owedBy) : t.detail.writtenElsewhere(owedBy);
    case "failed":
      return t.detail.failed;
    default:
      return t.detail.unavailable;
  }
}

export function detailPane(app: App): HTMLElement {
  const root = h("section", { class: "detail-pane" });
  let release: (() => void) | undefined;
  let pending = false;
  // Whether the minutes and the transcript are being retyped: for the meeting shown, never kept for another.
  let editing: string | undefined;

  const seeEngines = () => h("button", { class: "link", type: "button", onclick: () => openSettings(app, "engines") }, t.detail.seeEngines);

  const render = () => {
    release?.();
    release = undefined;
    pending = false;
    const state = app.store.state;
    const summary = state.meetings.find((meeting) => meeting.id === state.selectedId);
    if (!summary) {
      return replace(root, emptyState(t.detail.noSelectionTitle, t.detail.noSelectionBody));
    }
    if (state.detailError) {
      return replace(root, emptyState(titleOf(summary), state.detailError === "locked" ? t.detail.audioLocked : t.detail.unreadable));
    }
    const { organisation } = state;
    const whole = state.detail?.id === summary.id ? state.detail : undefined;
    const meeting = whole ?? summary;
    const lines = whole?.transcript;
    const entry = entryOf(organisation, meeting.id);
    const trashed = entry.trashedAt !== undefined;
    const live = isRecording(state.recorder) && "meeting" in state.recorder && state.recorder.meeting === meeting.id;
    const started = new Date(meeting.startedAt);
    const editable = !trashed && !live;
    const retyping = editing === meeting.id && editable;
    if (editing !== meeting.id) editing = undefined;
    // The core erased the audio once its time was up (product rule 5): the transcript and the minutes stay.
    const audible = !live && meeting.durationMs > 0 && meeting.audioErasedAt === undefined;
    const listen = (atMs: number) => {
      if (!audible) return;
      void app.player.play(atMs);
    };
    const ask = (change: Parameters<typeof app.organise>[0]) => void app.organise(change);
    const retype = (edit: Edit) => void app.change({ type: "edit", meeting: meeting.id, edit });

    const title = h("input", {
      class: "title-input",
      type: "text",
      value: meeting.title ?? "",
      placeholder: defaultTitle(meeting.startedAt),
      "aria-label": t.detail.title,
      maxlength: 120,
      disabled: trashed,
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

    const player = audible ? playerBar(app, meeting) : undefined;
    release = player?.release;

    // Where the meeting is filed: pinned, in a folder, under tags. Beside the core, in the sealed file of the app.
    const folderSelect = h(
      "select",
      {
        class: "select compact",
        "aria-label": t.org.folder,
        disabled: trashed,
        onchange: (event: Event) => {
          const folder = (event.target as HTMLSelectElement).value;
          ask({ type: "moveToFolder", meeting: meeting.id, folder: folder === "" ? null : folder });
        },
      },
      h("option", { value: "" }, t.org.noFolder),
      ...organisation.folders.map((folder) => h("option", { value: folder.id, selected: entry.folder === folder.id }, folder.name)),
    );
    folderSelect.value = entry.folder ?? "";

    const tags = entry.tags ?? [];
    const tagInput = h("input", {
      class: "tag-input",
      type: "text",
      placeholder: t.org.addTag,
      "aria-label": t.org.addTag,
      maxlength: 30,
      disabled: trashed,
    });
    const addTag = () => {
      const tag = tagInput.value.trim();
      tagInput.value = "";
      if (tag && !tags.some((known) => known.toLowerCase() === tag.toLowerCase())) ask({ type: "tags", meeting: meeting.id, tags: [...tags, tag] });
    };
    tagInput.addEventListener("keydown", (event) => {
      if (event.key === "Enter" || event.key === ",") {
        event.preventDefault();
        addTag();
      }
    });
    tagInput.addEventListener("change", addTag);
    const tagRow = h(
      "div",
      { class: "tag-row" },
      icon("tag", 15),
      ...tags.map((tag) =>
        h(
          "span",
          { class: "chip big" },
          tag,
          !trashed &&
            h("button", { class: "chip-x", type: "button", "aria-label": `${t.org.removeTag} : ${tag}`, onclick: () => ask({ type: "tags", meeting: meeting.id, tags: tags.filter((known) => known !== tag) }) }, icon("close", 11)),
        ),
      ),
      tagInput,
    );

    const edited = hasEdits(meeting);
    const badge = (shown: boolean) => shown && h("span", { class: "chip edited" }, t.edit.byHand);

    const sections: HTMLElement[] = [];
    const minutes = meeting.minutes;
    const stage = stageOf(state, meeting.id);
    const shown = minutesShown(meeting);
    if (minutes.type === "written" && shown) {
      const { summary: text, decisions, actions } = shown;
      const summaryEdited = meeting.edited?.summary !== undefined;
      const decisionsEdited = meeting.edited?.decisions !== undefined;
      sections.push(
        h(
          "section",
          { class: "block" },
          h("h2", {}, t.detail.summary, badge(summaryEdited)),
          retyping
            ? h(
                "div",
                { class: "edit-block" },
                field(text, t.detail.summary, (value) => retype({ type: "retypeSummary", text: value }), 6),
                h("p", { class: "muted small-text" }, t.edit.summaryHelp),
                summaryEdited && h("button", { class: "link", type: "button", onclick: () => retype({ type: "retypeSummary" }) }, t.edit.revert),
              )
            : h("p", { class: "summary" }, text || (stage?.type === "nothingHeard" ? t.detail.nothingHeard : t.detail.noSummary)),
        ),
        h(
          "section",
          { class: "block" },
          h("h2", {}, t.detail.decisions, badge(decisionsEdited)),
          retyping
            ? h(
                "div",
                { class: "edit-block" },
                field(decisions.join("\n"), t.detail.decisions, (value) => retype({ type: "retypeDecisions", decisions: value.split("\n").map((line) => line.trim()).filter(Boolean) }), 4),
                h("p", { class: "muted small-text" }, t.edit.decisionsHelp),
                decisionsEdited && h("button", { class: "link", type: "button", onclick: () => retype({ type: "retypeDecisions" }) }, t.edit.revert),
              )
            : decisions.length > 0
              ? h("ul", { class: "decisions" }, ...decisions.map((decision) => h("li", {}, decision)))
              : h("p", { class: "muted" }, t.detail.noDecisions),
        ),
        h(
          "section",
          { class: "block" },
          h("h2", {}, t.detail.actions),
          actions.length > 0
            ? h("ul", { class: "actions" }, ...actions.map((action) => actionRow(app, meeting, action, { listen: audible ? listen : undefined })))
            : h("p", { class: "muted" }, t.detail.noActions),
        ),
      );
    } else {
      const message = notice(stage, owedBy(stage, state.devices));
      const again = (stage?.type === "failed" || stage?.type === "neverWritten") && !live && !trashed;
      // The transcript comes first: while no model hears it, the way to the engines is shown where the user looks.
      const noEar = stage?.type === "waitingToHear" && !live;
      sections.push(
        h(
          "section",
          { class: "block notice" },
          h("h2", {}, t.detail.summary),
          h("p", { class: "muted" }, live ? t.detail.writing : message),
          noEar && seeEngines(),
          again &&
            h(
              "button",
              { class: "button", type: "button", onclick: () => void app.change({ type: "rewrite", meeting: meeting.id }) },
              stage?.type === "failed" ? t.retry : t.detail.rewrite,
            ),
        ),
      );
    }

    const behind = meeting.transcribedMs !== undefined && meeting.transcribedMs < meeting.durationMs;
    const transcriptList = (all: Line[]) =>
      h(
        "ol",
        { class: "transcript" },
        ...all.map((line) => {
          const retyped = editedLine(meeting, line.atMs);
          const said = (retyped ?? line.text)?.trim();
          // The person's colour in the meeting, next to the name: the colour carries a meaning, never decoration.
          const place = line.speaker ? placeOf(state.people, meeting.id, line.speaker) : undefined;
          return h(
            "li",
            { class: said ? "line" : "line muted" },
            h("button", { class: "link stamp", type: "button", onclick: () => listen(line.atMs), title: t.detail.listen }, clock(line.atMs)),
            h(
              "div",
              { class: "line-body" },
              line.speaker && h("span", { class: place === undefined ? "speaker" : `speaker person-${place}` }, line.speaker),
              retyping
                ? h(
                    "div",
                    { class: "edit-block" },
                    field(retyped ?? line.text ?? "", t.edit.editLine, (value) => retype(value === (line.text ?? "") ? { type: "retypeLine", atMs: line.atMs } : { type: "retypeLine", atMs: line.atMs, text: value }), 2),
                    retyped !== undefined && h("button", { class: "link", type: "button", title: line.text ?? "", onclick: () => retype({ type: "retypeLine", atMs: line.atMs }) }, t.edit.revert),
                  )
                : h("p", { class: retyped !== undefined ? "retyped" : "", title: retyped !== undefined ? `${t.edit.original} : ${line.text ?? ""}` : "" }, said || t.detail.silent),
            ),
          );
        }),
      );
    sections.push(
      h(
        "section",
        { class: "block" },
        h("h2", {}, t.detail.transcript),
        retyping && lines !== undefined && lines.length > 0 && h("p", { class: "muted small-text" }, t.edit.lineHelp),
        lines === undefined
          ? false
          : lines.length > 0
            ? transcriptList(lines)
            : state.engines.speech.length === 0
              ? h(
                  "div",
                  {},
                  h("p", { class: "muted" }, t.detail.noTranscriptNoEngine),
                  seeEngines(),
                )
              : h("p", { class: "muted" }, t.detail.noTranscript),
        behind && lines !== undefined && lines.length > 0 && h("p", { class: "muted" }, t.detail.transcribedUpTo(clock(meeting.transcribedMs ?? 0), clock(meeting.durationMs))),
      ),
    );

    const canEdit = editable && (minutes.type === "written" || (lines?.length ?? 0) > 0);
    const tools = h(
      "div",
      { class: "detail-tools" },
      player?.bar,
      meeting.audioErasedAt !== undefined && h("p", { class: "muted small-text" }, t.detail.audioErased(dateLong(new Date(meeting.audioErasedAt)))),
      !trashed &&
        h(
          "button",
          { class: entry.pinned ? "icon-button on" : "icon-button", type: "button", "aria-pressed": entry.pinned ? "true" : "false", "aria-label": entry.pinned ? t.org.unpin : t.org.pin, title: entry.pinned ? t.org.unpin : t.org.pin, onclick: () => ask({ type: "pin", meeting: meeting.id, on: !entry.pinned }) },
          icon("pin", 18),
        ),
      canEdit &&
        h(
          "button",
          { class: retyping ? "button primary" : "button", type: "button", onclick: () => ((editing = retyping ? undefined : meeting.id), render()) },
          icon("pencil", 15),
          retyping ? t.edit.finish : t.edit.edit,
        ),
      !trashed &&
        !live &&
        h("button", { class: "icon-button", type: "button", "aria-label": t.file.send, title: t.file.send, onclick: () => sendMeeting(app, meeting) }, icon("share", 18)),
      !trashed &&
        h(
          "button",
          { class: "icon-button danger-icon", type: "button", "aria-label": t.org.trash, title: t.org.trash, disabled: live, onclick: () => void app.trash([meeting.id]) },
          icon("trash", 18),
        ),
    );

    // The version kept is the one shown, and the other is said: never lost without a word. Closing it dismisses the
    // ones shown, not one a sync noted since.
    const unread = conflictsOf(state, meeting.id);
    const conflictNotice =
      unread.length > 0 &&
      h(
        "div",
        { class: "conflict-notice", role: "status" },
        icon("alert", 18),
        h(
          "div",
          { class: "conflict-lines" },
          h("p", { class: "conflict-title" }, t.conflicts.title),
          ...conflictLines(meeting, unread, state.conflicts?.device, state.devices).map((line) => h("p", {}, conflictText(line))),
        ),
        h(
          "button",
          {
            class: "button",
            type: "button",
            onclick: () =>
              void app.change({
                type: "dismissConflicts",
                meeting: meeting.id,
                conflicts: unread.map(({ what, kept, lost }) => ({ what, kept, lost })),
              }),
          },
          t.conflicts.close,
        ),
      );

    const trashNotice =
      trashed &&
      entry.trashedAt !== undefined &&
      h(
        "div",
        { class: "notice trash-notice", role: "status" },
        h("p", {}, `${t.org.inTrash} ${t.org.daysLeft(daysLeft(entry.trashedAt))}.`),
        h(
          "div",
          { class: "row-actions" },
          h("button", { class: "button", type: "button", onclick: () => void app.restore([meeting.id]) }, icon("undo", 15), t.org.restore),
          h("button", { class: "button danger", type: "button", onclick: () => void app.deleteForever([meeting.id]) }, icon("trash", 15), t.org.deleteForever),
        ),
      );

    replace(
      root,
      h(
        "div",
        { class: "readable" },
        trashNotice,
        conflictNotice,
        h(
          "header",
          { class: "detail-head" },
          title,
          h("p", { class: "muted meta" }, meta.join(" · "), edited && h("span", { class: "chip edited" }, t.edit.byHand)),
          tools,
          !trashed && h("div", { class: "filing" }, icon("folder", 15), folderSelect, tagRow),
        ),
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
    const liveOf = (s: typeof state) => (isRecording(s.recorder) && "meeting" in s.recorder ? s.recorder.meeting : undefined);
    const same =
      state.selectedId === previous.selectedId &&
      state.detail === previous.detail &&
      state.detailError === previous.detailError &&
      meetingOf(state) === meetingOf(previous) &&
      state.engines === previous.engines &&
      stageOf(state, state.selectedId ?? "") === stageOf(previous, previous.selectedId ?? "") &&
      state.organisation === previous.organisation &&
      state.conflicts === previous.conflicts &&
      state.devices === previous.devices &&
      liveOf(state) === liveOf(previous);
    if (same) return;
    const active = document.activeElement;
    const typing =
      root.contains(active) &&
      ((active instanceof HTMLInputElement && active.type !== "range") || active instanceof HTMLTextAreaElement);
    if (typing && state.selectedId === previous.selectedId) pending = true;
    else render();
  });
  render();
  return root;
}
