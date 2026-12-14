import { describe, expect, it } from "vitest";

import { type ConflictLine, conflictLines, conflictText, conflictsOf } from "./conflicts";
import type { LinkedDevice, Meeting, Unread } from "./wire";

const here = "computer-1";
const phone: LinkedDevice = { key: "phone-key", device: "phone-2", name: "Pixel de Lucas" };

const action = (id: string, text: string) => ({ id, text, done: false, reminder: false });
const meeting = {
  id: "recorded-1",
  minutes: { type: "written", minutes: { summary: "", decisions: [], actions: [action("0", "Envoyer le devis"), action("1", "Réserver la salle")] } },
} as unknown as Meeting;

const conflict = (what: string, more: Partial<Unread> = {}): Unread => ({
  meeting: "recorded-1",
  what,
  field: what,
  kept: "phone-2",
  lost: here,
  ...more,
});

const lines = (conflicts: Unread[], devices = [phone], of = meeting) => conflictLines(of, conflicts, here, devices);
const subjects = (...conflicts: Unread[]) => lines(conflicts).map((line) => line.subject);

describe("the conflicts of a meeting", () => {
  it("name each value of the meeting as the user knows it", () => {
    expect(subjects(conflict("title"), conflict("minutes"), conflict("recording"), conflict("speakers"))).toEqual([
      { of: "title" },
      { of: "minutes" },
      { of: "transcript" },
      { of: "speakers" },
    ]);
  });

  it("name how the user filed the meeting, and what was retyped", () => {
    const fields = ["pinned", "folder", "tags", "trashed", "edited"];
    const told = fields.map((field) => conflict(field === "edited" ? "edited/summary" : field, { field }));
    expect(subjects(...told)).toEqual(fields.map((of) => ({ of })));
  });

  it("name a value of an action by the action's text", () => {
    const done = conflict("actions/0/done", { field: "done", action: "0" });
    const owner = conflict("actions/1/owner", { field: "owner", action: "1" });
    const due = conflict("actions/0/due", { field: "due", action: "0" });
    expect(subjects(done, owner, due)).toEqual([
      { of: "done", action: "Envoyer le devis" },
      { of: "owner", action: "Réserver la salle" },
      { of: "due", action: "Envoyer le devis" },
    ]);
  });

  it("say some action when the minutes no longer hold it", () => {
    expect(subjects(conflict("actions/7/done", { field: "done", action: "7" }))).toEqual([{ of: "done", action: null }]);
    const unwritten = { ...meeting, minutes: { type: "failed" } } as Meeting;
    expect(lines([conflict("actions/0/done", { field: "done", action: "0" })], [phone], unwritten)[0]?.subject).toEqual({ of: "done", action: null });
  });

  it("tell a value this app does not know as another change", () => {
    const later = conflict("actions/0/priority", { field: "priority", action: "0", kept: here, lost: "phone-2" });
    expect(subjects(conflict("agenda"), later)).toEqual([{ of: "other" }, { of: "other" }]);
  });

  it("say each side as this computer, a linked device by its name, or another", () => {
    expect(lines([conflict("title")])).toEqual<ConflictLine[]>([{ subject: { of: "title" }, kept: { is: "linked", name: "Pixel de Lucas" }, lost: { is: "here" } }]);
    expect(lines([conflict("title", { kept: here, lost: "tablet-3" })])[0]).toEqual({ subject: { of: "title" }, kept: { is: "here" }, lost: { is: "another" } });
    expect(lines([conflict("title")], [])[0]).toMatchObject({ kept: { is: "another" } });
  });

  it("say no side for two versions under one device's name", () => {
    expect(lines([conflict("title", { kept: "phone-2", lost: "phone-2" })])).toEqual([{ subject: { of: "title" }, oneDevice: true }]);
  });

  it("say once lines that read alike", () => {
    expect(lines([conflict("agenda"), conflict("place")])).toHaveLength(1);
  });

  it("are read as sentences", () => {
    expect(conflictText({ subject: { of: "title" }, kept: { is: "linked", name: "Pixel de Lucas" }, lost: { is: "here" } })).toBe(
      "Titre : la version de « Pixel de Lucas » a été gardée, pas celle de cet ordinateur.",
    );
    expect(conflictText({ subject: { of: "done", action: null }, oneDevice: true })).toBe("État d’une action : deux versions différentes, une seule a été gardée.");
  });

  it("are those of the meeting only", () => {
    const told = { type: "conflicts" as const, device: here, conflicts: [conflict("title"), { ...conflict("title"), meeting: "recorded-2" }] };
    expect(conflictsOf({ conflicts: told }, "recorded-2").map((one) => one.meeting)).toEqual(["recorded-2"]);
    expect(conflictsOf({}, "recorded-1")).toEqual([]);
  });
});
