import type { App } from "../app";
import { sheet } from "../dialog";
import { time } from "../format";
import { h, replace } from "../dom";
import { icon } from "../icons";
import { isTrashed } from "../organisation";
import { matches, titleOf } from "../state";
import { t } from "../strings";

// Go to a meeting by a few words of its title or its minutes (Ctrl+K), as ⌘K does on the Mac.
export function openQuick(app: App): void {
  let choice = 0;
  const list = h("div", { class: "quick-list", role: "listbox" });
  const input = h("input", { class: "text-input", type: "text", placeholder: t.quick.placeholder, "aria-label": t.quick.placeholder, autocomplete: "off", spellcheck: "false" });

  const found = () => {
    const { meetings, organisation } = app.store.state;
    return meetings.filter((meeting) => !isTrashed(organisation, meeting.id) && matches(meeting, input.value, organisation)).slice(0, 12);
  };

  const draw = () => {
    const results = found();
    choice = Math.min(choice, Math.max(0, results.length - 1));
    replace(
      list,
      ...(results.length === 0
        ? [h("p", { class: "muted quick-none" }, t.quick.none)]
        : results.map((meeting, index) =>
            h(
              "button",
              { class: index === choice ? "quick-row selected" : "quick-row", type: "button", role: "option", "aria-selected": index === choice ? "true" : "false", onclick: () => open(index) },
              icon("meetings", 16),
              h("span", { class: "grow" }, titleOf(meeting)),
              h("span", { class: "muted" }, time(new Date(meeting.startedAt))),
            ),
          )),
    );
  };

  const open = (index: number) => {
    const meeting = found()[index];
    if (!meeting) return;
    app.setNav({ kind: "all" });
    app.setSearch("");
    app.select(meeting.id);
    opened.close();
  };

  input.addEventListener("input", () => ((choice = 0), draw()));
  input.addEventListener("keydown", (event) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      choice = Math.max(0, Math.min(found().length - 1, choice + (event.key === "ArrowDown" ? 1 : -1)));
      draw();
    } else if (event.key === "Enter") {
      event.preventDefault();
      open(choice);
    }
  });

  const content = h("div", { class: "sheet-body" }, input, list, h("p", { class: "muted small-text" }, t.quick.hint));
  const opened = sheet(t.quick.title, content);
  draw();
  input.focus();
}
