import type { App } from "../app";
import { h, replace } from "../dom";
import { type IconName, icon } from "../icons";
import { type Nav, allActions, openActions } from "../state";
import { t } from "../strings";

const same = (a: Nav, b: Nav) => JSON.stringify(a) === JSON.stringify(b);

export function sidebar(app: App, openSettings: () => void): HTMLElement {
  const nav = h("nav", { class: "sidebar-nav", "aria-label": t.app });
  const root = h(
    "aside",
    { class: "sidebar" },
    h("div", { class: "brand" }, icon("wave", 20), h("span", {}, t.app)),
    nav,
    h(
      "div",
      { class: "sidebar-foot" },
      h("div", { class: "privacy", title: t.onDeviceDetail }, icon("lock", 14), h("span", {}, t.onDevice)),
      h("button", { class: "icon-button", type: "button", "aria-label": t.settings, title: t.settings, onclick: openSettings }, icon("sliders", 18)),
    ),
  );

  const render = () => {
    const state = app.store.state;
    const openCount = openActions(allActions(state.meetings)).length;

    const item = (target: Nav, label: string, glyph: IconName, count: number) =>
      h(
        "div",
        { class: "nav-row" },
        h(
          "button",
          {
            class: same(state.nav, target) ? "nav-item selected" : "nav-item",
            type: "button",
            "aria-current": same(state.nav, target) ? "page" : false,
            onclick: () => app.setNav(target),
          },
          icon(glyph, 18),
          h("span", { class: "grow label" }, label),
          count > 0 && h("span", { class: "count" }, String(count)),
        ),
      );

    replace(nav, item({ kind: "all" }, t.nav.all, "meetings", 0), item({ kind: "actions" }, t.nav.actions, "checks", openCount));
  };

  app.store.subscribe((state, previous) => {
    if (state.meetings !== previous.meetings || state.nav !== previous.nav) render();
  });
  render();
  return root;
}
