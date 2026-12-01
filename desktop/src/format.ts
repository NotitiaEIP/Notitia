import { t } from "./strings";

// Built when used, in the language in use: it can change while the app runs.
const fmt = (options: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(t.locale, options);
const day = () => fmt({ day: "numeric", month: "long" });
const dayLong = () => fmt({ weekday: "long", day: "numeric", month: "long" });
const dayShort = () => fmt({ day: "numeric", month: "short" });
const hourMinute = () => fmt({ hour: "2-digit", minute: "2-digit" });

export function dateLong(date: Date): string {
  return fmt({ weekday: "long", day: "numeric", month: "long", year: "numeric" }).format(date);
}

// A calendar day of the user, "2026-11-26": what the list is grouped by.
export function dayKey(date: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

export function dayLabel(date: Date, now: Date = new Date()): string {
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (dayKey(date) === dayKey(now)) return t.today;
  if (dayKey(date) === dayKey(yesterday)) return t.yesterday;
  const label = date.getFullYear() === now.getFullYear() ? dayLong().format(date) : `${day().format(date)} ${date.getFullYear()}`;
  return label.charAt(0).toUpperCase() + label.slice(1);
}

export function time(date: Date): string {
  return hourMinute().format(date);
}

export function defaultTitle(startedAt: string): string {
  const date = new Date(startedAt);
  return t.defaultTitle(dayShort().format(date), hourMinute().format(date));
}

// "1 h 05", "12 min", "45 s": how long a meeting lasted.
export function duration(ms: number): string {
  const seconds = Math.max(0, Math.round(ms / 1000));
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes} min`;
  return `${Math.floor(minutes / 60)} h ${String(minutes % 60).padStart(2, "0")}`;
}

// "264 Mo": the size of a file, a megabyte being a million bytes, as the systems show it.
export function size(bytes: number): string {
  return new Intl.NumberFormat(t.locale, { style: "unit", unit: "megabyte", maximumFractionDigits: 0 }).format(bytes / 1_000_000);
}

// "01:02:03" or "02:03": a timer and a place in a transcript.
export function clock(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const pad = (n: number) => String(n).padStart(2, "0");
  const hours = Math.floor(total / 3600);
  const rest = `${pad(Math.floor((total % 3600) / 60))}:${pad(total % 60)}`;
  return hours > 0 ? `${pad(hours)}:${rest}` : rest;
}

// A due day as the user reads it: "14 nov.", with the year when it is not this one.
export function dueLabel(due: string, now: Date = new Date()): string {
  const [year, month, dayOfMonth] = due.split("-").map(Number);
  if (!year || !month || !dayOfMonth) return due;
  const date = new Date(year, month - 1, dayOfMonth);
  const label = dayShort().format(date);
  return year === now.getFullYear() ? label : `${label} ${year}`;
}

export function isLate(due: string, now: Date = new Date()): boolean {
  return due < dayKey(now);
}
