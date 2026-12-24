import type { State } from "./state";
import { t } from "./strings";
import type { ConflictLine, ConflictSide, ConflictSubject } from "./wire";

// The lines of a meeting the user has not read, as the core named them (core/src/library/conflicts.rs): this window
// only puts them in words.
export function conflictsOf(state: Pick<State, "conflicts">, meeting: string): ConflictLine[] {
  return state.conflicts?.meetings.find((one) => one.meeting === meeting)?.lines ?? [];
}

// A name this app does not know, a newer core's, is another change.
function subjectText(subject: ConflictSubject): string {
  const words = t.conflicts;
  const action = subject.text;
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
    case "done":
      return action === undefined ? words.someDone : words.done(action);
    case "owner":
      return action === undefined ? words.someOwner : words.owner(action);
    case "due":
      return action === undefined ? words.someDue : words.due(action);
    default:
      return words.other;
  }
}

function sideText(side: ConflictSide): string {
  if (side.is === "here") return t.conflicts.ofHere;
  if (side.is === "linked" && side.name !== undefined) return t.conflicts.ofDevice(side.name);
  return t.conflicts.ofAnother;
}

// Without sides, both versions were written under one device's name.
export function conflictText(line: ConflictLine): string {
  const subject = subjectText(line.subject);
  return line.kept && line.lost ? t.conflicts.kept(subject, sideText(line.kept), sideText(line.lost)) : t.conflicts.keptOne(subject);
}
