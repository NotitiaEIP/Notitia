import type { State } from "./state";
import { t } from "./strings";
import type { LinkedDevice, Meeting, Unread } from "./wire";

// The value names the core gives `field`: those of its `key` (core/src/meeting/stamp.rs). One this app does not know,
// a newer app's, is told as another change.
type MeetingValue = "title" | "minutes" | "transcript" | "speakers" | "edited" | "pinned" | "folder" | "tags" | "trashed";
type ActionValue = "done" | "owner" | "due";
const meetingValues = new Map<string, MeetingValue>([
  ["title", "title"],
  ["minutes", "minutes"],
  ["recording", "transcript"],
  ["speakers", "speakers"],
  ["edited", "edited"],
  // How the user filed it, which the core keeps apart and tells on the meeting (ADR 0020, rule 39).
  ["pinned", "pinned"],
  ["folder", "folder"],
  ["tags", "tags"],
  ["trashed", "trashed"],
]);
const actionValues = new Set<string>(["done", "owner", "due"] satisfies ActionValue[]);

// What a conflict changed, in the user's words. action is the action's text, null when the minutes no longer hold it.
export type Subject =
  | { of: MeetingValue | "other" }
  | { of: ActionValue; action: string | null };

// Whose version a side of a conflict is: this computer, a linked device by its name, or one forgotten since, or never
// linked to this one.
export type Side = { is: "here" } | { is: "linked"; name: string } | { is: "another" };

// Both versions written under one device's name, a copy of an app's folder say: which side is lost then says nothing.
export type ConflictLine = { subject: Subject; kept: Side; lost: Side } | { subject: Subject; oneDevice: true };

// The conflicts of a meeting the user has not read, in the order the core told them.
export function conflictsOf(state: Pick<State, "conflicts">, meeting: string): Unread[] {
  return state.conflicts?.conflicts.filter((conflict) => conflict.meeting === meeting) ?? [];
}

export function conflictLines(meeting: Meeting, conflicts: Unread[], here: string | undefined, devices: LinkedDevice[]): ConflictLine[] {
  const actions = meeting.minutes.type === "written" ? meeting.minutes.minutes.actions : [];
  const side = (device: string): Side => {
    if (device === here) return { is: "here" };
    const linked = devices.find((one) => one.device === device);
    return linked ? { is: "linked", name: linked.name } : { is: "another" };
  };
  const subject = (conflict: Unread): Subject => {
    if (conflict.action === undefined) return { of: meetingValues.get(conflict.field) ?? "other" };
    if (!actionValues.has(conflict.field)) return { of: "other" };
    const text = actions.find((action) => action.id === conflict.action)?.text ?? null;
    return { of: conflict.field as ActionValue, action: text };
  };
  const lines = conflicts.map((conflict): ConflictLine => {
    const about = subject(conflict);
    return conflict.kept === conflict.lost ? { subject: about, oneDevice: true } : { subject: about, kept: side(conflict.kept), lost: side(conflict.lost) };
  });
  // Two values a newer app wrote read alike: one line says both.
  const said = new Set<string>();
  return lines.filter((line) => {
    const key = JSON.stringify(line);
    if (said.has(key)) return false;
    said.add(key);
    return true;
  });
}

function subjectText(subject: Subject): string {
  const words = t.conflicts;
  switch (subject.of) {
    case "title":
      return words.meetingTitle;
    case "minutes":
      return words.minutes;
    case "transcript":
      return words.transcript;
    case "speakers":
      return words.speakers;
    case "edited":
      return words.edited;
    case "pinned":
      return words.pinned;
    case "folder":
      return words.folder;
    case "tags":
      return words.tags;
    case "trashed":
      return words.trashed;
    case "other":
      return words.other;
    case "done":
      return subject.action === null ? words.someDone : words.done(subject.action);
    case "owner":
      return subject.action === null ? words.someOwner : words.owner(subject.action);
    case "due":
      return subject.action === null ? words.someDue : words.due(subject.action);
  }
}

function sideText(side: Side): string {
  switch (side.is) {
    case "here":
      return t.conflicts.ofHere;
    case "linked":
      return t.conflicts.ofDevice(side.name);
    case "another":
      return t.conflicts.ofAnother;
  }
}

export function conflictText(line: ConflictLine): string {
  const subject = subjectText(line.subject);
  return "oneDevice" in line ? t.conflicts.keptOne(subject) : t.conflicts.kept(subject, sideText(line.kept), sideText(line.lost));
}
