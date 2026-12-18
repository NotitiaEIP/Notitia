import "./style.css";

import { App } from "./app";
import { createDemo } from "./demo";
import { h, replace } from "./dom";
import { icon } from "./icons";
import { isRecording } from "./state";
import { t } from "./strings";
import { insideTauri, tauri } from "./tauri";
import { actionsPane } from "./views/actions";
import { askBeforeRecording } from "./views/consent";
import { detailPane } from "./views/detail";
import { focusSearch, listShows, meetingList } from "./views/list";
import { openReceived } from "./views/meetingFile";
import { openQuick } from "./views/quickOpen";
import { recorderBar } from "./views/recorderBar";
import { openSettings } from "./views/settings";
import { sidebar } from "./views/sidebar";

// In a window of Tauri the core answers. In a browser (npm run dev) a stand-in does, so the design can be worked on.
const app = new App(insideTauri() ? tauri : createDemo());

const TOAST_MS = 6000;
const ARRIVAL_TOAST_MS = 4000;

function toast(message: string, action?: { label: string; run: () => void }, lasts = TOAST_MS): void {
  const note = h("div", { class: "toast", role: "status" }, h("span", {}, message));
  if (action) {
    const run = () => {
      note.remove();
      action.run();
    };
    note.append(h("button", { class: "toast-action", type: "button", onclick: run }, action.label));
  }
  document.body.append(note);
  setTimeout(() => note.remove(), lasts);
}
app.onMessage((message) => toast(message));

// Said to a screen reader, with nothing on screen: the row glowing in the list shows the rest.
const announcer = h("div", { class: "sr-only", role: "status" });
document.body.append(announcer);

// The list shows what came glowing: a toast says it only when the list does not, as WhatsApp does for another chat.
// Behind other windows, the window asks to be looked at, and says nothing more.
app.onArrivals((news) => {
  const message = t.arrival.received(news.meetings.length, news.from);
  if (!document.hasFocus()) void app.backend.requestAttention().catch(() => undefined);
  if (listShows(news.meetings)) {
    announcer.textContent = message;
    return;
  }
  const [first] = news.meetings;
  const one = news.meetings.length === 1 ? first : undefined;
  const all = () => {
    app.setNav({ kind: "all" });
    app.setSearch("");
  };
  toast(message, { label: one ? t.arrival.open : t.arrival.show, run: () => (one ? app.show(one) : all()) }, ARRIVAL_TOAST_MS);
});

function toggleRecording(): void {
  if (isRecording(app.store.state.recorder)) void app.recording("stop");
  else askBeforeRecording(app);
}

function banners(): HTMLElement {
  const root = h("div", { class: "banners" });
  const render = () => {
    const { demo, info } = app.store.state;
    replace(
      root,
      demo && h("div", { class: "banner", role: "note" }, icon("alert", 16), t.demoBanner),
      info &&
        info.key !== "ready" &&
        h("div", { class: "banner", role: "alert" }, icon("lock", 16), h("span", { class: "grow" }, t.banner.noKey), h("button", { class: "link", type: "button", onclick: () => openSettings(app, "privacy") }, t.banner.details)),
    );
  };
  app.store.subscribe((state, previous) => {
    if (state.demo !== previous.demo || state.info !== previous.info) render();
  });
  render();
  return root;
}

function shell(): HTMLElement {
  const columns = h("div", { class: "columns", "data-section": app.store.state.nav.kind === "actions" ? "actions" : "meetings" });
  columns.append(
    sidebar(app, () => openSettings(app)),
    meetingList(app, toggleRecording),
    detailPane(app),
    actionsPane(app),
    recorderBar(app),
  );
  app.store.subscribe((state, previous) => {
    if (state.nav !== previous.nav) columns.dataset["section"] = state.nav.kind === "actions" ? "actions" : "meetings";
  });
  return h("div", { class: "window" }, banners(), columns);
}

// `busy`: another Notitia keeps the meetings, and could not be brought to the front.
function failure(code: string): HTMLElement {
  const busy = code === "busy";
  return h("div", { class: "empty" }, h("h2", {}, busy ? t.open.busyTitle : t.open.failedTitle), h("p", {}, busy ? t.open.busyBody : t.open.failedBody));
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
        replace(root, failure(state.openError));
      } else if (state.ready && !state.openError && !built) {
        built = true;
        replace(root, shell());
        // Once the meetings are open: a file received before has nowhere to go.
        app.receiveFiles(() => openReceived(app));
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
  } else if (event.shiftKey && key === "r") {
    event.preventDefault();
    toggleRecording();
  } else if (event.key === ",") {
    event.preventDefault();
    openSettings(app);
  }
});
