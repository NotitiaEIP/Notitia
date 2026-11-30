import "./style.css";

import { App } from "./app";
import { createDemo } from "./demo";
import { h, replace } from "./dom";
import { icon } from "./icons";
import { t } from "./strings";
import { insideTauri, tauri } from "./tauri";
import { actionsPane } from "./views/actions";
import { detailPane } from "./views/detail";
import { focusSearch, meetingList } from "./views/list";
import { openQuick } from "./views/quickOpen";
import { openSettings } from "./views/settings";
import { sidebar } from "./views/sidebar";

// In a window of Tauri the core answers. In a browser (npm run dev) a stand-in does, so the design can be worked on.
const app = new App(insideTauri() ? tauri : createDemo());

function toast(message: string): void {
  const note = h("div", { class: "toast", role: "status" }, message);
  document.body.append(note);
  setTimeout(() => note.remove(), 6000);
}
app.onMessage(toast);

function banners(): HTMLElement {
  const root = h("div", { class: "banners" });
  const render = () => {
    replace(root, app.store.state.demo && h("div", { class: "banner", role: "note" }, icon("alert", 16), t.demoBanner));
  };
  app.store.subscribe((state, previous) => {
    if (state.demo !== previous.demo) render();
  });
  render();
  return root;
}

function shell(): HTMLElement {
  const columns = h("div", { class: "columns", "data-section": app.store.state.nav.kind === "actions" ? "actions" : "meetings" });
  columns.append(
    sidebar(app, () => openSettings(app)),
    meetingList(app),
    detailPane(app),
    actionsPane(app),
  );
  app.store.subscribe((state, previous) => {
    if (state.nav !== previous.nav) columns.dataset["section"] = state.nav.kind === "actions" ? "actions" : "meetings";
  });
  return h("div", { class: "window" }, banners(), columns);
}

function failure(): HTMLElement {
  return h("div", { class: "empty" }, h("h2", {}, t.open.failedTitle), h("p", {}, t.open.failedBody));
}

const root = document.getElementById("app");
if (root) {
  replace(root, h("div", { class: "empty" }, h("p", {}, t.open.loading)));
  let built = false;
  // The language changed: every view is drawn again in the new one, and the old views stop listening. What is
  // recorded goes on, the core is not touched.
  app.onLanguage(() => {
    if (!built) return;
    app.store.dropViews();
    replace(root, shell());
  });
  app.store.subscribe(
    (state) => {
      if (state.openError && !built) {
        built = true;
        replace(root, failure());
      } else if (state.ready && !state.openError && !built) {
        built = true;
        replace(root, shell());
      }
    },
    { permanent: true },
  );
  void app.start();
}

window.addEventListener("keydown", (event) => {
  const modifier = event.ctrlKey || event.metaKey;
  if (!modifier) return;
  const key = event.key.toLowerCase();
  if (key === "f") {
    event.preventDefault();
    app.setNav({ kind: "all" });
    focusSearch();
  } else if (key === "k") {
    event.preventDefault();
    openQuick(app);
  } else if (event.key === ",") {
    event.preventDefault();
    openSettings(app);
  }
});
