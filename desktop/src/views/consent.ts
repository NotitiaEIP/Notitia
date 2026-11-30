import type { App } from "../app";
import { sheet } from "../dialog";
import { h } from "../dom";
import { icon } from "../icons";
import { t } from "../strings";

// The reminder before a recording (RGPD): the voices of the participants are personal data, and they must know. Shown
// each time, unless the user turned it off, as on the Mac.
export function askBeforeRecording(app: App): void {
  if (!app.needsConsent()) {
    void app.startRecording();
    return;
  }
  let go = false;
  const confirmed = h("input", { type: "checkbox", id: "consent-confirmed" });
  const skip = h("input", { type: "checkbox", id: "consent-skip", disabled: true });
  const start = h("button", { class: "button primary", type: "button", disabled: true, onclick: () => ((go = true), opened.close()) }, icon("mic", 16), t.consent.start);
  confirmed.addEventListener("change", () => {
    start.disabled = !confirmed.checked;
    skip.disabled = !confirmed.checked;
    if (!confirmed.checked) skip.checked = false;
  });

  const content = h(
    "div",
    { class: "sheet-body" },
    h("div", { class: "sheet-head" }, icon("lock", 28), h("div", {}, h("h2", { class: "sheet-title" }, t.consent.title), h("p", { class: "muted" }, t.consent.subtitle))),
    h("p", {}, t.consent.body),
    h("ul", { class: "points" }, ...t.consent.points.map((point) => h("li", {}, point))),
    h("label", { class: "check-line", for: "consent-confirmed" }, confirmed, t.consent.confirm),
    h("label", { class: "check-line", for: "consent-skip" }, skip, t.consent.dontAsk),
    h("div", { class: "sheet-actions" }, h("button", { class: "button", type: "button", onclick: () => opened.close() }, t.cancel), start),
  );
  const opened = sheet(t.consent.title, content, () => {
    if (!go) return;
    if (skip.checked) app.skipConsent(true);
    void app.startRecording();
  });
}
