import type { Entry, Meeting, Minutes, Organisation } from "./wire";
import { minutesOf } from "./wire";

export const TRASH_DAYS = 30;
const DAY = 86_400;

export const empty: Organisation = { folders: [], meetings: {}, writable: false };

export function entryOf(organisation: Organisation, id: string): Entry {
  return organisation.meetings[id] ?? {};
}

export function isTrashed(organisation: Organisation, id: string): boolean {
  return entryOf(organisation, id).trashedAt !== undefined;
}

// The minutes as shown: the core's, with what the user retyped by hand laid over them.
export function minutesShown(meeting: Meeting): Minutes | undefined {
  const minutes = minutesOf(meeting);
  const edited = meeting.edited;
  if (!minutes) return undefined;
  if (!edited) return minutes;
  return { ...minutes, summary: edited.summary ?? minutes.summary, decisions: edited.decisions ?? minutes.decisions };
}

export function editedLine(meeting: Meeting, atMs: number): string | undefined {
  return meeting.edited?.lines?.[String(atMs)];
}

export function hasEdits(meeting: Meeting): boolean {
  const edited = meeting.edited;
  return Boolean(edited && (edited.summary !== undefined || edited.decisions !== undefined || Object.keys(edited.lines ?? {}).length > 0));
}

// Days before the trash deletes it for good, at least 0. Only the device that trashed it deletes it then: elsewhere it
// stays in the trash until that one does.
export function daysLeft(trashedAt: string, now: Date = new Date()): number {
  const left = Date.parse(trashedAt) / 1000 + TRASH_DAYS * DAY - now.getTime() / 1000;
  return Math.max(0, Math.ceil(left / DAY));
}

export function allTags(organisation: Organisation): string[] {
  const tags = new Map<string, string>();
  for (const [, entry] of Object.entries(organisation.meetings)) {
    if (entry.trashedAt !== undefined) continue;
    for (const tag of entry.tags ?? []) if (!tags.has(tag.toLowerCase())) tags.set(tag.toLowerCase(), tag);
  }
  return [...tags.values()].sort((a, b) => a.localeCompare(b));
}

export function hasTag(entry: Entry, tag: string): boolean {
  return (entry.tags ?? []).some((known) => known.toLowerCase() === tag.toLowerCase());
}

