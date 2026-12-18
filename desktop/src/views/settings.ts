import type { App } from "../app";
import { sheet } from "../dialog";
import { h, replace } from "../dom";
import { size } from "../format";
import { icon } from "../icons";
import { type Accent, type Sort, type Theme, accentColors, accents, sorts, themes } from "../prefs";
import { canRetry, speechStatus } from "../state";
import { type Language, languageNames, languages, t } from "../strings";
import type { EngineName } from "../wire";
import { linkDevicePanel } from "./linkDevice";

export type Tab = "general" | "recording" | "engines" | "privacy" | "devices";
const tabs: Tab[] = ["general", "recording", "engines", "privacy", "devices"];

function engineLine(engine: EngineName): HTMLElement {
  return h("p", {}, h("strong", {}, engine.name), h("span", { class: engine.remote ? "tag warn" : "tag" }, engine.remote ? t.settingsView.enginesRemote : t.settingsView.enginesLocal));
}

function row(label: string, control: HTMLElement, help?: string): HTMLElement {
  return h("div", { class: "pref" }, h("div", { class: "pref-label" }, h("span", {}, label), help && h("span", { class: "muted small-text" }, help)), control);
}

function select<T extends string>(label: string, values: readonly T[], current: T, name: (value: T) => string, change: (value: T) => void): HTMLSelectElement {
  const element = h("select", { class: "select", "aria-label": label, onchange: (event: Event) => change((event.target as HTMLSelectElement).value as T) });
  for (const value of values) element.append(h("option", { value, selected: value === current }, name(value)));
  element.value = current;
  return element;
}

function general(app: App, again: () => void, relocalise: () => void): HTMLElement {
  const { prefs } = app.store.state;
  const themeName: Record<Theme, string> = { system: t.general.themeSystem, light: t.general.themeLight, dark: t.general.themeDark };
  const sortName: Record<Sort, string> = { recent: t.general.sortRecent, old: t.general.sortOld, title: t.general.sortTitle };

  const theme = h(
    "div",
    { class: "segmented", role: "radiogroup", "aria-label": t.general.theme },
    ...themes.map((value) =>
      h("button", { class: prefs.theme === value ? "segment selected" : "segment", type: "button", role: "radio", "aria-checked": prefs.theme === value ? "true" : "false", onclick: () => (app.setPrefs({ theme: value }), again()) }, themeName[value]),
    ),
  );
  const swatches = h(
    "div",
    { class: "swatches", role: "radiogroup", "aria-label": t.general.accent },
    ...accents.map((value: Accent) =>
      h("button", {
        class: prefs.accent === value ? `swatch selected ${value === "default" ? "system" : ""}` : `swatch ${value === "default" ? "system" : ""}`,
        type: "button",
        role: "radio",
        "aria-checked": prefs.accent === value ? "true" : "false",
        "aria-label": t.general.accents[value],
        title: t.general.accents[value],
        style: value === "default" ? false : `background:${accentColors[value]}`,
        onclick: () => (app.setPrefs({ accent: value }), again()),
      }),
    ),
  );

  return h(
    "div",
    { class: "panel" },
    row(t.general.language, select(t.general.language, languages, prefs.language, (value: Language) => languageNames[value], (language) => (app.setPrefs({ language }), relocalise())), t.general.languageHelp),
    row(t.general.theme, theme),
    row(t.general.accent, swatches, t.general.accentHelp),
    row(t.general.sortOrder, select(t.general.sortOrder, sorts, prefs.sort, (value: Sort) => sortName[value], (sort) => app.setPrefs({ sort }))),
    h("p", { class: "muted small-text about" }, `${t.app} · ${t.settingsView.version} ${app.store.state.info?.version ?? "—"}`),
  );
}

function recording(app: App): HTMLElement {
  const microphones = h("select", {
    class: "select",
    "aria-label": t.settingsView.microphone,
    onchange: (event: Event) => app.chooseMicrophone((event.target as HTMLSelectElement).value || undefined),
  });
  microphones.append(h("option", { value: "" }, t.settingsView.microphoneDefault));
  void app.backend
    .microphones()
    .then((names) => {
      const chosen = app.microphone();
      for (const name of names) microphones.append(h("option", { value: name, selected: name === chosen }, name));
      if (chosen && names.includes(chosen)) microphones.value = chosen;
    })
    .catch(() => undefined);

  const consent = h("input", {
    type: "checkbox",
    class: "switch",
    "aria-label": t.recordingTab.askConsent,
    checked: app.needsConsent(),
    onchange: (event: Event) => app.skipConsent(!(event.target as HTMLInputElement).checked),
  });
  return h(
    "div",
    { class: "panel" },
    row(t.settingsView.microphone, microphones, t.settingsView.microphoneHelp),
    row(t.recordingTab.askConsent, consent, t.recordingTab.askConsentHelp),
  );
}

// The engine that hears, or why the core uses none and what the user can do about it: the reason is the core's, the
// window only words it.
function transcription(app: App): HTMLElement {
  const { engines: known, info } = app.store.state;
  const status = speechStatus(known);
  const title = h("h3", {}, t.settingsView.enginesSpeech);
  if (status.kind === "ready") return h("div", { class: "engine-block" }, title, engineLine(status.engine));
  // A reason a newer core gives, which this window does not know yet, is worded as no engine at all.
  const said = status.kind === "none" ? t.model.none : (t.model[status.why] ?? t.model.none);
  const where = status.kind === "refused" && status.why === "missing" ? info?.model : undefined;
  const retry = h("button", { class: "button", type: "button" }, t.retry);
  retry.addEventListener("click", () => {
    retry.disabled = true;
    // The core answers with the engines, which draw this panel again.
    void app.retryModel().finally(() => (retry.disabled = false));
  });
  return h(
    "div",
    { class: "engine-block" },
    title,
    h("p", { class: !canRetry(status) && "warn-text" }, said),
    where && h("p", {}, t.model.place(where.file, size(where.bytes))),
    where && h("p", { class: "path" }, where.folder),
    canRetry(status) && retry,
  );
}

function engines(app: App): HTMLElement {
  const [writer] = app.store.state.engines.text;
  return h(
    "div",
    { class: "panel" },
    transcription(app),
    h("div", { class: "engine-block" }, h("h3", {}, t.settingsView.enginesText), writer ? engineLine(writer) : h("p", { class: "muted" }, t.model.noWriter)),
  );
}

function privacy(app: App, close: () => void): HTMLElement {
  const { info } = app.store.state;
  const key = info?.key ?? "ready";
  const keyText = key === "ready" ? t.settingsView.keyReady : t.settingsView.keyVault;
  return h(
    "div",
    { class: "panel" },
    h("ul", { class: "points" }, ...t.settingsView.privacyPoints.map((point) => h("li", {}, point))),
    h("h3", {}, t.settingsView.data),
    h("dl", {}, h("dt", {}, t.settingsView.location), h("dd", { class: "path" }, info?.directory ?? "—"), h("dt", {}, t.settingsView.key), h("dd", { class: key === "ready" ? "" : "warn-text" }, keyText)),
    h("button", { class: "button danger", type: "button", onclick: () => void (close(), app.eraseAll()) }, icon("trash", 16), t.settingsView.eraseAll),
  );
}

export function openSettings(app: App, tab: Tab = "general"): void {
  let current = tab;
  const names: Record<Tab, string> = {
    general: t.settingsTabs.general,
    recording: t.settingsTabs.recording,
    engines: t.settingsTabs.engines,
    privacy: t.settingsTabs.privacy,
    devices: t.settingsTabs.devices,
  };
  const body = h("div", { class: "settings-body" });
  // What the panel shown needs to stop when it goes: the QR of « Appareils », which the computer listens for.
  let leave = () => {};
  const nav = h("div", { class: "settings-tabs", role: "tablist", "aria-orientation": "vertical" });

  const draw = () => {
    replace(
      nav,
      ...tabs.map((value) =>
        h("button", { class: value === current ? "settings-tab selected" : "settings-tab", type: "button", role: "tab", "aria-selected": value === current ? "true" : "false", onclick: () => ((current = value), draw()) }, names[value]),
      ),
    );
    leave();
    leave = () => {};
    let panel: HTMLElement;
    if (current === "devices") {
      const devices = linkDevicePanel(app);
      panel = devices.element;
      leave = devices.dispose;
    } else {
      panel =
        current === "general" ? general(app, draw, () => (opened.close(), openSettings(app, current))) : current === "recording" ? recording(app) : current === "engines" ? engines(app) : privacy(app, () => opened.close());
    }
    replace(body, h("h2", { class: "panel-title" }, names[current]), panel);
  };

  const content = h(
    "div",
    { class: "settings" },
    h("div", { class: "settings-side" }, h("h2", { class: "sheet-title" }, t.settingsView.title), nav),
    h("div", { class: "settings-main" }, h("button", { class: "icon-button close", type: "button", "aria-label": t.close, onclick: () => opened.close() }, icon("close", 18)), body),
  );
  // What the core says of its engines changes the panel that shows them, while the sheet is open.
  const stop = app.store.subscribe((state, previous) => {
    if (current !== "engines" || state.engines === previous.engines) return;
    const focused = body.contains(document.activeElement);
    draw();
    // A keyboard user who pressed « Réessayer » keeps the focus on what took its place.
    if (focused) (body.querySelector<HTMLElement>("button") ?? nav.querySelector<HTMLElement>(".selected"))?.focus();
  });
  const opened = sheet(t.settingsView.title, content, () => (stop(), leave()), true);
  draw();
}

