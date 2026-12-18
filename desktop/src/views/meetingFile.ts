import type { App } from "../app";
import { BackendError } from "../backend";
import { sheet } from "../dialog";
import { h, replace } from "../dom";
import { icon } from "../icons";
import { opening, owed, stageOf } from "../state";
import { t } from "../strings";
import type { FileSent, Meeting } from "../wire";

// A meeting sent to another device as a file (docs/adr/0020-lien-entre-appareils.md, rule 40): the sheet says what
// leaves, the dialog of the system saves the file, then the sheet shows the code to give apart.
export function sendMeeting(app: App, meeting: Meeting): void {
  const body = h("div", { class: "sheet-body narrow" });
  let saving = false;
  let failed: string | undefined;

  const draw = (sent?: FileSent & { code: string }) => {
    if (sent) {
      const code = sent.code;
      const copy = h("button", { class: "button", type: "button" }, t.file.copy);
      const shown = h("p", { class: "file-code", "aria-label": t.file.codeLabel(code.split("").join(" ")) }, code);
      copy.onclick = () => {
        navigator.clipboard.writeText(code).then(
          () => (copy.textContent = t.file.copied),
          () => getSelection()?.selectAllChildren(shown),
        );
      };
      return replace(
        body,
        h("h2", { class: "sheet-title" }, t.file.send),
        h("p", { class: "muted" }, sent.end.type === "written" && sent.end.audios === 0 ? t.file.writtenNoAudio : t.file.written),
        h("div", { class: "file-code-row" }, shown, copy),
        h("div", { class: "sheet-actions" }, h("button", { class: "button primary", type: "button", onclick: () => opened.close() }, t.close)),
      );
    }
    const save = h("button", { class: "button primary", type: "button", disabled: saving, onclick: () => void write() }, saving ? t.file.saving : t.file.save);
    replace(
      body,
      h("h2", { class: "sheet-title" }, t.file.send),
      h("p", { class: "muted" }, t.file.sendBody),
      owed(stageOf(app.store.state, meeting.id)) && h("p", { class: "notice-line" }, icon("alert", 15), t.file.unfinished),
      failed && h("p", { class: "notice-line", role: "alert" }, icon("alert", 15), failed),
      h("div", { class: "sheet-actions" }, h("button", { class: "button", type: "button", onclick: () => opened.close() }, t.cancel), save),
    );
  };

  const write = async () => {
    saving = true;
    failed = undefined;
    draw();
    try {
      const sent = await app.sendFile(meeting.id);
      saving = false;
      if (sent?.code !== undefined) return draw({ ...sent, code: sent.code });
      if (sent) failed = sent.end.type === "refused" && sent.end.why === "absent" ? t.file.unavailable : t.file.failed;
    } catch (error) {
      saving = false;
      failed = error instanceof BackendError && error.code === "unwritable" ? t.file.unwritable : t.file.failed;
    }
    draw();
  };

  draw();
  const opened = sheet(t.file.send, body);
}

let waiting: { again: () => void } | undefined;

// A meeting received as a file, waiting in the app for its code: picked in the dialog, dropped on the window, or opened
// with the app by the system. One sheet at a time: a file come since is the one the code opens.
export function openReceived(app: App): void {
  if (waiting) return waiting.again();
  const input = h("input", {
    class: "text-input file-code-input",
    type: "text",
    autocomplete: "off",
    autocapitalize: "characters",
    spellcheck: "false",
    maxlength: 16,
    placeholder: "XXXXX-XXXXX",
    "aria-label": t.file.code,
  });
  const problem = h("p", { class: "notice-line", role: "alert", hidden: true });
  const open = h("button", { class: "button primary", type: "button" }, t.file.open);
  let done = false;

  const say = (text?: string) => {
    problem.hidden = text === undefined;
    replace(problem, text !== undefined && icon("alert", 15), text);
  };

  const submit = async () => {
    if (open.disabled || input.value.trim() === "") return;
    open.disabled = true;
    open.textContent = t.file.opening;
    say();
    try {
      const told = opening(await app.openFile(input.value));
      if (told.kind === "wrongCode") return say(t.file.wrongCode);
      done = true;
      opened.close();
      if (told.kind === "opened") app.show(told.meeting);
      else app.say(told.kind === "deleted" ? t.file.deleted : t.file.told[told.why]);
    } catch (error) {
      const code = error instanceof BackendError ? error.code : "failed";
      if (code === "invalid") return say(t.file.wrongCode);
      say(t.file.told.failed);
    } finally {
      open.disabled = false;
      open.textContent = t.file.open;
      if (!done) input.focus();
    }
  };

  open.onclick = () => void submit();
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      void submit();
    }
  });
  const content = h(
    "div",
    { class: "sheet-body narrow" },
    h("h2", { class: "sheet-title" }, t.file.openTitle),
    h("p", { class: "muted" }, t.file.openBody),
    input,
    problem,
    h("div", { class: "sheet-actions" }, h("button", { class: "button", type: "button", onclick: () => opened.close() }, t.cancel), open),
  );
  const opened = sheet(t.file.openTitle, content, () => {
    waiting = undefined;
    app.forgetFile();
  });
  waiting = {
    again: () => {
      say();
      input.focus();
    },
  };
  input.focus();
}

// A file picked in the dialog of the system, then its code asked.
export function pickReceived(app: App): void {
  app.pickFile().then(
    (picked) => picked && openReceived(app),
    () => app.say(t.file.told.failed),
  );
}
