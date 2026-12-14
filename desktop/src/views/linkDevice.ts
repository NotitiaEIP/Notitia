import qrcode from "qrcode-generator";

import type { App } from "../app";
import { BackendError } from "../backend";
import { h, replace } from "../dom";
import { clock, syncedLabel } from "../format";
import { icon } from "../icons";
import { type Invitation, type LinkStep, linkStep } from "../state";
import { t } from "../strings";
import { pickReceived } from "./meetingFile";

// As long as the core keeps the QR (core/src/opening.rs), and the app listens for it (host/src/link.rs).
const INVITED_MS = 5 * 60_000;

// The QR code in the markup of the library, for the text given: it draws squares and nothing else. The core writes the
// text of its QR in capitals, for the alphanumeric mode of the QR, which holds it in fewer squares than bytes.
export function qrSvg(text: string): string {
  const code = qrcode(0, "M");
  code.addData(text, /^[0-9A-Z $%*+\-./:]*$/.test(text) ? "Alphanumeric" : "Byte");
  code.make();
  return code.createSvgTag({ cellSize: 4, margin: 2, scalable: true });
}

function deviceList(app: App): HTMLElement {
  const { devices } = app.store.state;
  if (devices.length === 0) return h("p", { class: "muted" }, t.devices.none);
  return h(
    "ul",
    { class: "device-list" },
    ...devices.map((device) =>
      h(
        "li",
        { class: "device-row" },
        h("span", { class: "device-name" }, h("span", {}, device.name), h("span", { class: "muted small-text" }, syncedLabel(device.syncedAt))),
        h("button", { class: "button", type: "button", onclick: () => void app.forgetDevice(device) }, t.devices.forget),
      ),
    ),
  );
}

function stepView(step: LinkStep, show: () => void): HTMLElement[] {
  const again = (label: string) => h("button", { class: "button", type: "button", onclick: show }, icon("qr", 16), label);
  const said = (text: string, warn = false) => h("p", { class: warn ? "notice-line" : "", role: "status" }, warn && icon("alert", 15), text);
  switch (step.kind) {
    case "idle":
      return [h("p", { class: "muted" }, t.devices.body), h("button", { class: "button primary", type: "button", onclick: show }, icon("qr", 16), t.devices.show)];
    case "showing": {
      const image = h("div", { class: "qr-frame", role: "img", "aria-label": t.devices.qrAlt });
      image.innerHTML = qrSvg(step.qr);
      return [image, h("p", {}, t.devices.scan), h("p", { class: "muted small-text", role: "timer" }, t.devices.left(clock(step.leftMs)))];
    }
    case "linked":
      return [said(step.name ? t.devices.linkedTo(step.name) : t.devices.linked), again(t.devices.another)];
    case "expired":
      return [said(t.devices.expired, true), again(t.devices.newCode)];
    case "cut":
      return [said(t.devices.cut, true), again(t.devices.newCode)];
    case "refused":
      return [said(t.devices.refused[step.why] ?? t.devices.refused.broken, true), again(t.devices.newCode)];
    case "failed":
      return [said(step.code === "offline" ? t.devices.offline : step.code === "locked" ? t.devices.locked : t.devices.failed, true), again(t.retry)];
  }
}

// « Appareils » in the settings: the devices linked to this computer, when each last synchronised, and the QR a phone
// scans to join them (docs/adr/0020-lien-entre-appareils.md). The computer listens while a device is linked or the QR
// shows: `dispose`, when the panel goes, gives up the QR, and the door with it if no device is linked.
export function linkDevicePanel(app: App): { element: HTMLElement; dispose: () => void } {
  const list = h("div", {});
  const link = h("div", { class: "qr-result" });
  let invitation: Invitation | undefined;
  let failed: string | undefined;
  let step: LinkStep | undefined;
  let shown = "";

  const draw = () => {
    replace(list, deviceList(app));
    step = linkStep(app.store.state, invitation, Date.now(), failed, step);
    // The QR is drawn again only when it changes, the time left every second.
    const kind = step.kind === "showing" ? `showing:${step.qr}` : JSON.stringify(step);
    if (kind === shown && step.kind === "showing") {
      const timer = link.querySelector('[role="timer"]');
      if (timer) timer.textContent = t.devices.left(clock(step.leftMs));
      return;
    }
    shown = kind;
    replace(link, ...stepView(step, show));
    // Once a phone is linked, or the code is no longer good, nothing more is listened for.
    if (invitation && step.kind !== "showing") stop();
  };

  const stop = () => {
    if (!invitation || invitation.until === 0) return;
    app.stopInviting();
    invitation = { ...invitation, until: 0 };
  };

  const show = () => {
    failed = undefined;
    step = undefined;
    app
      .invite()
      .then((qr) => {
        invitation = { qr, until: Date.now() + INVITED_MS, endedBefore: app.store.state.connection?.count ?? 0 };
      })
      .catch((error: unknown) => {
        invitation = undefined;
        failed = error instanceof BackendError ? error.code : "failed";
      })
      .finally(draw);
  };

  const unsubscribe = app.store.subscribe((state, previous) => {
    if (state.devices !== previous.devices || state.connection !== previous.connection) draw();
  });
  const timer = setInterval(() => {
    if (invitation && invitation.until > 0) draw();
  }, 1_000);
  draw();

  return {
    element: h(
      "div",
      { class: "panel devices" },
      h("h3", {}, t.devices.mine),
      list,
      h("h3", {}, t.devices.linkPhone),
      link,
      h("h3", {}, t.file.byFile),
      h("p", { class: "muted" }, t.file.byFileBody),
      h("div", {}, h("button", { class: "button", type: "button", onclick: () => pickReceived(app) }, t.file.pick)),
    ),
    dispose: () => {
      clearInterval(timer);
      unsubscribe();
      stop();
    },
  };
}
