import type { App } from "../app";
import { promptName } from "../dialog";
import { h, replace } from "../dom";
import { type IconName, icon } from "../icons";
import { allTags, isTrashed } from "../organisation";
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
    const { organisation, meetings } = state;
    const live = meetings.filter((meeting) => !isTrashed(organisation, meeting.id));
    const openCount = openActions(allActions(meetings, organisation)).length;
    const trashedCount = meetings.length - live.length;
    const pinnedCount = live.filter((meeting) => organisation.meetings[meeting.id]?.pinned).length;

    const item = (target: Nav, label: string, glyph: IconName, count: number, extra: Array<HTMLElement | false> = []) =>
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
        ...extra,
      );

    const folderTools = (id: string, name: string) => [
      h("button", { class: "row-tool", type: "button", "aria-label": `${t.nav.renameFolder} : ${name}`, title: t.nav.renameFolder, onclick: async () => {
        const next = await promptName(t.nav.renameFolder, t.nav.folderName, name, t.nav.rename);
        if (next) await app.organise({ type: "renameFolder", folder: id, name: next });
      } }, icon("pencil", 14)),
      h("button", { class: "row-tool", type: "button", "aria-label": `${t.nav.deleteFolder} : ${name}`, title: t.nav.deleteFolder, onclick: () => void app.deleteFolder(id) }, icon("trash", 14)),
    ];

    const tags = allTags(organisation);
    replace(
      nav,
      item({ kind: "all" }, t.nav.all, "meetings", 0),
      item({ kind: "pinned" }, t.nav.pinned, "pin", pinnedCount),
      item({ kind: "actions" }, t.nav.actions, "checks", openCount),

      h(
        "div",
        { class: "nav-heading" },
        h("span", { class: "grow" }, t.nav.folders),
        h("button", { class: "row-tool always", type: "button", "aria-label": t.nav.newFolder, title: t.nav.newFolder, onclick: async () => {
          const name = await promptName(t.nav.newFolder, t.nav.folderName);
          if (name) await app.organise({ type: "createFolder", name });
        } }, icon("plus", 14)),
      ),
      ...organisation.folders.map((folder) =>
        item(
          { kind: "folder", id: folder.id },
          folder.name,
          "folder",
          live.filter((meeting) => organisation.meetings[meeting.id]?.folder === folder.id).length,
          folderTools(folder.id, folder.name),
        ),
      ),
      organisation.folders.length === 0 && h("p", { class: "nav-empty" }, t.nav.noFolders),

      h("div", { class: "nav-heading" }, h("span", { class: "grow" }, t.nav.tags)),
      ...tags.map((tag) => item({ kind: "tag", name: tag }, tag, "tag", 0)),
      tags.length === 0 && h("p", { class: "nav-empty" }, t.nav.noTags),

      h("div", { class: "nav-spacer" }),
      item({ kind: "trash" }, t.nav.trash, "trash", trashedCount),
    );
  };

  app.store.subscribe((state, previous) => {
    if (state.meetings !== previous.meetings || state.nav !== previous.nav || state.organisation !== previous.organisation) render();
  });
  render();
  return root;
}
