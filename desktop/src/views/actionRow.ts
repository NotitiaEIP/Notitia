import type { App } from "../app";
import { clock, dayKey, dueLabel, isLate } from "../format";
import { h } from "../dom";
import { icon } from "../icons";
import { titleOf } from "../state";
import { t } from "../strings";
import type { Action, Meeting } from "../wire";

export interface ActionRowOptions {
  // The view of all the actions says which meeting each one comes from.
  showMeeting?: boolean;
  // Plays the meeting from the sentence the action was taken from.
  listen?: (atMs: number) => void;
}

// One action of the minutes: done, whose it is, due when, and the very sentence it comes from. Each edit is a
// request to the core; the row is drawn again from the event that answers.
export function actionRow(app: App, meeting: Meeting, action: Action, options: ActionRowOptions = {}): HTMLElement {
  const edit = (change: Parameters<typeof app.change>[0]) => void app.change(change);
  const late = !action.done && action.due !== undefined && isLate(action.due);

  const check = h(
    "button",
    {
      class: action.done ? "check done" : "check",
      type: "button",
      role: "checkbox",
      "aria-checked": action.done ? "true" : "false",
      "aria-label": `${t.detail.done} : ${action.text}`,
      onclick: () => edit({ type: "edit", meeting: meeting.id, edit: { type: "setDone", action: action.id, done: !action.done } }),
    },
    action.done && icon("checks", 18),
  );

  const owner = h("input", {
    class: "inline owner",
    type: "text",
    placeholder: t.detail.ownerNone,
    "aria-label": t.detail.owner,
    value: action.owner ?? "",
    maxlength: 80,
    onchange: (event: Event) => {
      const value = (event.target as HTMLInputElement).value.trim();
      edit({ type: "edit", meeting: meeting.id, edit: value ? { type: "setOwner", action: action.id, owner: value } : { type: "setOwner", action: action.id } });
    },
    onkeydown: (event: KeyboardEvent) => {
      if (event.key === "Enter") (event.target as HTMLInputElement).blur();
    },
  });

  const due = h("input", {
    class: late ? "inline due late" : "inline due",
    type: "date",
    "aria-label": t.detail.due,
    value: action.due ?? "",
    onchange: (event: Event) => {
      const value = (event.target as HTMLInputElement).value;
      const today = dayKey(new Date());
      edit({ type: "edit", meeting: meeting.id, edit: value ? { type: "setDue", action: action.id, due: value, today } : { type: "setDue", action: action.id, today } });
    },
  });

  const source = action.source;
  return h(
    "li",
    { class: action.done ? "action finished" : "action" },
    check,
    h(
      "div",
      { class: "action-body" },
      h("p", { class: "action-text" }, action.text),
      h(
        "div",
        { class: "action-meta" },
        owner,
        due,
        late && action.due && h("span", { class: "late-label" }, `${t.actionsView.late} · ${dueLabel(action.due)}`),
      ),
      source &&
        h(
          "p",
          { class: "quote" },
          h("span", {}, `« ${source.quote} »`),
          h(
            "button",
            {
              class: "link",
              type: "button",
              disabled: !options.listen,
              title: t.detail.listen,
              onclick: () => options.listen?.(source.atMs),
            },
            [source.speaker, clock(source.atMs)].filter(Boolean).join(" · "),
          ),
        ),
      options.showMeeting &&
        h(
          "button",
          {
            class: "link meeting-link",
            type: "button",
            onclick: () => {
              app.setNav({ kind: "all" });
              app.select(meeting.id);
            },
          },
          `${t.actionsView.inMeeting} ${titleOf(meeting)}`,
        ),
    ),
  );
}
