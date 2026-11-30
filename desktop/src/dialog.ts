import { h } from "./dom";
import { t } from "./strings";

// A sheet over the window, with the focus kept inside and Escape to close: the native <dialog>.
export function sheet(label: string, content: HTMLElement, onClose?: () => void, wide = false): { close: () => void } {
  const dialog = h("dialog", { class: wide ? "sheet wide" : "sheet", "aria-label": label }, content);
  const close = () => {
    if (dialog.open) dialog.close();
  };
  dialog.addEventListener("close", () => {
    dialog.remove();
    onClose?.();
  });
  dialog.addEventListener("click", (event) => {
    if (event.target === dialog) close();
  });
  document.body.append(dialog);
  dialog.showModal();
  return { close };
}

export interface Confirmation {
  title: string;
  body: string;
  confirm: string;
  danger?: boolean;
}

export function confirmation(options: Confirmation): Promise<boolean> {
  return new Promise((resolve) => {
    let answer = false;
    const done = (value: boolean) => () => {
      answer = value;
      opened.close();
    };
    const content = h(
      "div",
      { class: "sheet-body narrow" },
      h("h2", { class: "sheet-title" }, options.title),
      h("p", { class: "muted" }, options.body),
      h(
        "div",
        { class: "sheet-actions" },
        h("button", { class: "button", type: "button", onclick: done(false) }, t.cancel),
        h("button", { class: options.danger ? "button danger" : "button primary", type: "button", onclick: done(true) }, options.confirm),
      ),
    );
    const opened = sheet(options.title, content, () => resolve(answer));
  });
}

// A single line of text asked for: the name of a folder.
export function promptName(title: string, label: string, initial = "", confirm: string = t.nav.create): Promise<string | undefined> {
  return new Promise((resolve) => {
    let answer: string | undefined;
    const input = h("input", { class: "text-input", type: "text", value: initial, maxlength: 60, "aria-label": label, placeholder: label });
    const done = () => {
      const value = input.value.trim();
      if (!value) return;
      answer = value;
      opened.close();
    };
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        done();
      }
    });
    const content = h(
      "div",
      { class: "sheet-body narrow" },
      h("h2", { class: "sheet-title" }, title),
      input,
      h(
        "div",
        { class: "sheet-actions" },
        h("button", { class: "button", type: "button", onclick: () => opened.close() }, t.cancel),
        h("button", { class: "button primary", type: "button", onclick: done }, confirm),
      ),
    );
    const opened = sheet(title, content, () => resolve(answer));
    input.focus();
    input.select();
  });
}
