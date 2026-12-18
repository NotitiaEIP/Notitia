import { t } from "./strings";
import type { Arrival, LinkedDevice } from "./wire";

// A sync tells its meetings a few milliseconds apart: those told within this time are heard of together.
export const BATCH_MS = 500;
// The row lights up as it first shows, then fades, as a message come in on Slack; the line that says where it came
// from stays long enough to be read. The fade itself is the stylesheet's (arrival-glow).
export const LINE_MS = 3_000;

export interface Arrived {
  meeting: string;
  arrived: Arrival;
}

// What the user hears of meetings a sync brought, beside the glow of their rows: never of a file, which the user has
// just opened. `from` is the device's name: absent when it is no longer linked, or when several devices sent.
export interface ArrivalNews {
  meetings: string[];
  from?: string;
}

export function arrivalNews(batch: Arrived[], devices: LinkedDevice[]): ArrivalNews | undefined {
  const sent = batch.flatMap(({ meeting, arrived }) => (arrived.type === "link" ? [{ meeting, key: arrived.key }] : []));
  if (sent.length === 0) return undefined;
  const keys = new Set(sent.map(({ key }) => key));
  const only = keys.size === 1 ? [...keys][0] : undefined;
  const from = devices.find((device) => device.key === only)?.name;
  const meetings = [...new Set(sent.map(({ meeting }) => meeting))];
  return from === undefined ? { meetings } : { meetings, from };
}

// The line a row shows for a moment instead of its length, as it arrives.
export function arrivalLine(arrived: Arrival, devices: LinkedDevice[]): string {
  if (arrived.type === "file") return t.arrival.fromFile;
  const name = devices.find((device) => device.key === arrived.key)?.name;
  return name === undefined ? t.arrival.fromAnother : t.arrival.fromDevice(name);
}
