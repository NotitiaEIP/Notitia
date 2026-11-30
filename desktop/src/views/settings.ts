import type { App } from "../app";
import { sheet } from "../dialog";
import { h, replace } from "../dom";
import { icon } from "../icons";
import { type Accent, type Sort, type Theme, accentColors, accents, sorts, themes } from "../prefs";
import { type Language, languageNames, languages, t } from "../strings";
import type { EngineName } from "../wire";
import { linkDevicePanel } from "./linkDevice";

export type Tab = "general" | "recording" | "engines" | "privacy" | "devices";
const tabs: Tab[] = ["general", "recording", "engines", "privacy", "devices"];

function engineLines(label: string, engines: EngineName[]): HTMLElement[] {
  return engines.map((engine) =>
    h("li", {}, h("strong", {}, `${label} : ${engine.name}`), h("span", { class: engine.remote ? "tag warn" : "tag" }, engine.remote ? t.settingsView.enginesRemote : t.settingsView.enginesLocal)),
  );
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

function engines(app: App): HTMLElement {
  const { engines: known } = app.store.state;
  const listed = [...engineLines(t.settingsView.enginesSpeech, known.speech), ...engineLines(t.settingsView.enginesText, known.text)];
  return h("div", { class: "panel" }, listed.length > 0 ? h("ul", { class: "engines" }, ...listed) : h("p", { class: "muted" }, t.settingsView.enginesNone));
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
  const nav = h("div", { class: "settings-tabs", role: "tablist", "aria-orientation": "vertical" });

  const draw = () => {
    replace(
      nav,
      ...tabs.map((value) =>
        h("button", { class: value === current ? "settings-tab selected" : "settings-tab", type: "button", role: "tab", "aria-selected": value === current ? "true" : "false", onclick: () => ((current = value), draw()) }, names[value]),
      ),
    );
    const panel =
      current === "general" ? general(app, draw, () => (opened.close(), openSettings(app, current))) : current === "recording" ? recording(app) : current === "engines" ? engines(app) : current === "privacy" ? privacy(app, () => opened.close()) : linkDevicePanel();
    replace(body, h("h2", { class: "panel-title" }, names[current]), panel);
  };

  const content = h(
    "div",
    { class: "settings" },
    h("div", { class: "settings-side" }, h("h2", { class: "sheet-title" }, t.settingsView.title), nav),
    h("div", { class: "settings-main" }, h("button", { class: "icon-button close", type: "button", "aria-label": t.close, onclick: () => opened.close() }, icon("close", 18)), body),
  );
  const opened = sheet(t.settingsView.title, content, undefined, true);
  draw();
}

