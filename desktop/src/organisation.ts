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
export function minutesShown(meeting: Meeting, organisation: Organisation): Minutes | undefined {
  const minutes = minutesOf(meeting);
  const edits = entryOf(organisation, meeting.id).edits;
  if (!minutes) return undefined;
  if (!edits) return minutes;
  return { ...minutes, summary: edits.summary ?? minutes.summary, decisions: edits.decisions ?? minutes.decisions };
}

export function editedLine(organisation: Organisation, id: string, atMs: number): string | undefined {
  return entryOf(organisation, id).edits?.lines?.[String(atMs)];
}

export function hasEdits(organisation: Organisation, id: string): boolean {
  const edits = entryOf(organisation, id).edits;
  return Boolean(edits && (edits.summary !== undefined || edits.decisions !== undefined || Object.keys(edits.lines ?? {}).length > 0));
}

// Days before the trash deletes it for good, at least 0.
export function daysLeft(trashedAt: number, now: Date = new Date()): number {
  const left = trashedAt + TRASH_DAYS * DAY - now.getTime() / 1000;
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

