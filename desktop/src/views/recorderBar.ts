import type { App } from "../app";
import { clock } from "../format";
import { h, replace } from "../dom";
import { icon } from "../icons";
import { t } from "../strings";
import type { Recorder } from "../wire";

// The floating bar of a recording: always there while a meeting is recorded, so no one forgets the microphone is open.
// Built once for each state, and only its timer and its level move after that: a button redrawn ten times a second
// would lose the click.
export function recorderBar(app: App): HTMLElement {
  const root = h("div", { class: "recorder", role: "region", "aria-label": t.recorder.recording, hidden: true });
  let timer: HTMLElement | undefined;
  let meter: HTMLElement | undefined;
  // Whether the voices of a call are recorded: it can change mid-meeting, without the bar being built again.
  let heard: HTMLElement | undefined;
  let shown = "";

  const button = (label: string, glyph: "pause" | "play" | "stop", kind: string, command: "pause" | "resume" | "stop" | "dismiss") =>
    h("button", { class: `button ${kind}`, type: "button", onclick: () => void app.recording(command) }, icon(glyph, 16), label);

  const build = (recorder: Recorder) => {
    timer = undefined;
    meter = undefined;
    heard = undefined;
    root.dataset.state = recorder.state;
    switch (recorder.state) {
      case "idle":
        root.hidden = true;
        return replace(root);
      case "failed":
        root.hidden = false;
        return replace(
          root,
          icon("alert", 20),
          h("p", { class: "recorder-message", role: "alert" }, t.recorder.problems[recorder.problem]),
          h("button", { class: "button", type: "button", onclick: () => void app.recording("dismiss") }, t.recorder.dismiss),
        );
      case "interrupted":
        root.hidden = false;
        timer = h("span", { class: "timer" });
        return replace(
          root,
          icon("alert", 20),
          h("div", { class: "recorder-text" }, h("strong", {}, t.recorder.interrupted), h("span", { class: "muted" }, t.recorder.interruptedBody)),
          timer,
          button(t.recorder.resume, "play", "primary", "resume"),
          button(t.recorder.stop, "stop", "", "stop"),
        );
      case "paused":
        root.hidden = false;
        timer = h("span", { class: "timer" });
        return replace(
          root,
          h("span", { class: "pause-mark", "aria-hidden": "true" }, icon("pause", 14)),
          h("strong", { "aria-live": "polite" }, t.recorder.paused),
          timer,
          button(t.recorder.resume, "play", "primary", "resume"),
          button(t.recorder.stop, "stop", "", "stop"),
        );
      case "recording":
        root.hidden = false;
        timer = h("span", { class: "timer" });
        meter = h("span", { class: "meter" }, h("span", { class: "meter-fill" }));
        heard = h("span", { class: "badge", hidden: true });
        replace(
          root,
          h("span", { class: "live-dot", "aria-hidden": "true" }),
          h("strong", { "aria-live": "polite" }, t.recorder.recording),
          timer,
          meter,
          heard,
          h("span", { class: "badge" }, icon("lock", 13), t.recorder.onDevice),
          button(t.recorder.pause, "pause", "", "pause"),
          button(t.recorder.stop, "stop", "danger", "stop"),
        );
        return tell(app.store.state.computerSound);
    }
  };

  // Shown once the app has said it, as it does at each start and resume.
  const tell = (computer: boolean | undefined) => {
    if (!heard) return;
    heard.hidden = computer === undefined;
    heard.classList.toggle("warning", computer === false);
    heard.title = computer ? t.recorder.computerHeardHint : t.recorder.microphoneOnlyHint;
    replace(heard, icon(computer ? "computer" : "mic", 13), computer ? t.recorder.computerHeard : t.recorder.microphoneOnly);
  };

  const draw = (recorder: Recorder) => {
    const kind = recorder.state === "failed" ? `failed:${recorder.problem}` : recorder.state;
    if (kind !== shown) {
      shown = kind;
      build(recorder);
    }
    if (recorder.state === "idle" || recorder.state === "failed") return;
    if (timer) timer.textContent = clock(recorder.recordedMs);
    if (meter && recorder.state === "recording") meter.style.setProperty("--level", String(Math.min(1, Math.max(0, recorder.level))));
  };

  app.store.subscribe((state, previous) => {
    if (state.recorder !== previous.recorder) draw(state.recorder);
    if (state.computerSound !== previous.computerSound) tell(state.computerSound);
  });
  draw(app.store.state.recorder);
  return root;
}
