import type { App } from "../app";
import { h, replace } from "../dom";
import { allActions } from "../state";
import { t } from "../strings";
import { actionRow } from "./actionRow";

// Every action of every meeting in one place: what is still to do first, the earliest due first.
export function actionsPane(app: App): HTMLElement {
  const root = h("section", { class: "actions-pane" });

  const render = () => {
    const listed = allActions(app.store.state.meetings, app.store.state.organisation);
    if (listed.length === 0) {
      return replace(root, h("div", { class: "empty" }, h("h2", {}, t.actionsView.emptyTitle), h("p", {}, t.actionsView.emptyBody)));
    }
    const open = listed
      .filter(({ action }) => !action.done)
      .sort((a, b) => (a.action.due ?? "9999-99-99").localeCompare(b.action.due ?? "9999-99-99"));
    const finished = listed.filter(({ action }) => action.done);
    const group = (title: string, items: typeof listed) =>
      items.length > 0 &&
      h(
        "section",
        { class: "block" },
        h("h2", {}, `${title} · ${items.length}`),
        h("ul", { class: "actions" }, ...items.map(({ meeting, action }) => actionRow(app, meeting, action, { showMeeting: true }))),
      );
    replace(root, h("div", { class: "readable" }, h("header", { class: "detail-head" }, h("h1", { class: "page-title" }, t.nav.actions)), group(t.actionsView.open, open), group(t.actionsView.finished, finished)));
  };

  let editing = false;
  // Only a field being typed in holds the view back: a button that was pressed must show its result at once.
  root.addEventListener("focusin", (event) => (editing = event.target instanceof HTMLInputElement));
  root.addEventListener("focusout", () => {
    editing = false;
    queueMicrotask(() => !editing && render());
  });
  app.store.subscribe((state, previous) => {
    if ((state.meetings !== previous.meetings || state.organisation !== previous.organisation) && !editing) render();
  });
  render();
  return root;
}

