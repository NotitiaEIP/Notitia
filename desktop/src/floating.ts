import "./style.css";

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import { clock } from "./format";
import { h, replace } from "./dom";
import { icon } from "./icons";
import { apply, load } from "./prefs";
import { type FloatingFace, floatingFace } from "./state";
import { t } from "./strings";
import { type Recorder, parseEvent } from "./wire";

// The small window of a recording, above a call (src-tauri/src/lib.rs shows and hides it). It never opens the core,
// which the main window holds: it listens to what the core says, and sends the commands of the recorder bar.

const root = document.getElementById("floating");
let recorder: Recorder = { state: "idle" };
let shown = "";
let timer: HTMLElement | undefined;
let meter: HTMLElement | undefined;

// A command refused is told by the main window, brought to the front.
function send(command: "pause" | "resume" | "stop"): void {
  invoke("recording_command", { command }).catch(() => void invoke("main_front"));
}

function build(face: FloatingFace | undefined): void {
  timer = undefined;
  meter = undefined;
  if (!root) return;
  if (!face) return replace(root);
  timer = h("span", { class: "timer" });
  meter = face.level === undefined ? undefined : h("span", { class: "meter" }, h("span", { class: "meter-fill" }));
  const mark =
    face.mark === "live"
      ? h("span", { class: "live-dot", "aria-hidden": "true" })
      : face.mark === "paused"
        ? h("span", { class: "pause-mark", "aria-hidden": "true" }, icon("pause", 14))
        : h("span", { class: "alert-mark", "aria-hidden": "true" }, icon("alert", 15));
  const state = face.mark === "live" ? t.recorder.recording : face.mark === "paused" ? t.recorder.paused : t.recorder.interrupted;
  const toggle = face.toggle === "pause" ? t.recorder.pause : t.recorder.resume;
  replace(
    root,
    h(
      "div",
      { class: "floating-bar", "data-mark": face.mark, role: "region", "aria-label": t.recorder.floating },
      h("button", { class: "floating-back", type: "button", title: t.recorder.backToApp, "aria-label": `${state}, ${t.recorder.backToApp}`, onclick: () => void invoke("main_front") }, mark, timer),
      meter,
      h(
        "button",
        { class: "icon-button", type: "button", title: toggle, "aria-label": toggle, onclick: () => send(face.toggle) },
        icon(face.toggle === "pause" ? "pause" : "play", 16),
      ),
      h("button", { class: "icon-button floating-stop", type: "button", title: t.recorder.stop, "aria-label": t.recorder.stop, onclick: () => send("stop") }, icon("stop", 16)),
    ),
  );
}

function draw(): void {
  const face = floatingFace(recorder);
  const kind = face?.mark ?? "";
  if (kind !== shown) {
    shown = kind;
    build(face);
  }
  if (!face) return;
  if (timer) timer.textContent = clock(face.recordedMs);
  if (meter && face.level !== undefined) meter.style.setProperty("--level", String(face.level));
}

// The window has no frame: it is moved by any of it that is not a button.
root?.addEventListener("mousedown", (event) => {
  if (event.button === 0 && !(event.target instanceof Element && event.target.closest("button"))) void invoke("floating_drag");
});

// The language or the look changed in the main window, which keeps them in the storage both windows share.
window.addEventListener("storage", () => {
  apply(load());
  shown = "";
  draw();
});

apply(load());
void listen<string>("core", (message) => {
  const event = parseEvent(message.payload);
  if (event?.type !== "recorder") return;
  const { type: _type, ...next } = event;
  recorder = next;
  draw();
});
