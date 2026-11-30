import qrcode from "qrcode-generator";

import { h, replace } from "../dom";
import { icon } from "../icons";
import { t } from "../strings";

// A code of twenty characters drawn at random, from letters and digits that are not mistaken for one another.
function previewCode(): string {
  const alphabet = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
  const bytes = crypto.getRandomValues(new Uint8Array(20));
  return Array.from(bytes, (byte) => alphabet[byte % alphabet.length]).join("");
}

// The QR code in the markup of the library, for the text given: it draws squares and nothing else.
export function qrSvg(text: string): string {
  const code = qrcode(0, "M");
  code.addData(text);
  code.make();
  return code.createSvgTag({ cellSize: 4, margin: 2, scalable: true });
}

// The place where a computer will be linked to a phone (docs/architecture/lien.md, step 2). The protocol is not
// written yet: it will have its own decision record before it is coded. Until then this draws a code that holds a
// random preview and nothing of the user, and says so: no meeting, no key, no name is in it, and it links nothing.
export function linkDevicePanel(): HTMLElement {
  const result = h("div", { class: "qr-result" });
  const generate = h(
    "button",
    {
      class: "button",
      type: "button",
      onclick: () => {
        const code = previewCode();
        const image = h("div", { class: "qr-frame", role: "img", "aria-label": t.devices.previewAlt });
        image.innerHTML = qrSvg(`notitia://link?v=0&preview=${code}`);
        replace(
          result,
          image,
          h("p", { class: "qr-code" }, h("span", { class: "muted" }, `${t.devices.codeLabel} : `), code),
          h("p", { class: "notice-line", role: "note" }, icon("alert", 15), t.devices.previewNotice),
        );
        generate.replaceChildren(icon("qr", 16), t.devices.regenerate);
      },
    },
    icon("qr", 16),
    t.devices.generate,
  );
  return h(
    "div",
    { class: "devices" },
    h("p", { class: "muted" }, t.devices.body),
    h("p", {}, h("span", { class: "chip" }, t.devices.soon)),
    generate,
    result,
  );
}
