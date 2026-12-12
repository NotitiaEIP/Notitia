import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import { BackendError, type Backend, type RecordingCommand } from "./backend";
import { type Change, type CoreEvent, type Info, type Meeting, type OrganisationChange, parseEvent } from "./wire";

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw new BackendError(typeof error === "string" ? error : "failed");
  }
}

export const tauri: Backend = {
  demo: false,

  async open(onEvent: (event: CoreEvent) => void): Promise<Info> {
    await listen<string>("core", (message) => {
      const event = parseEvent(message.payload);
      if (event) onEvent(event);
    });
    return JSON.parse(await call<string>("core_open")) as Info;
  },

  async apply(change: Change): Promise<void> {
    await call("core_apply", { request: JSON.stringify(change) });
  },

  async organise(change: OrganisationChange): Promise<void> {
    await call("org_apply", { change: JSON.stringify(change) });
  },

  async maintain(): Promise<void> {
    await call("org_maintain");
  },

  async meeting(id: string): Promise<Meeting> {
    return JSON.parse(await call<string>("core_meeting", { id })) as Meeting;
  },

  async sound(id: string, fromMs: number, lengthMs: number): Promise<Int16Array> {
    const bytes = await call<ArrayBuffer>("core_sound", { id, fromMs, lengthMs });
    return new Int16Array(bytes, 0, bytes.byteLength >> 1);
  },

  async startRecording(offsetMinutes: number, device?: string): Promise<void> {
    await call("recording_start", { offsetMinutes, device: device ?? null });
  },

  async recording(command: RecordingCommand): Promise<void> {
    await call("recording_command", { command });
  },

  microphones(): Promise<string[]> {
    return call<string[]>("microphones");
  },

  async retryModel(): Promise<void> {
    await call("model_retry");
  },

  invite(fallback: string): Promise<string> {
    return call<string>("link_invite", { fallback });
  },

  async stopInviting(): Promise<void> {
    await call("link_stop");
  },
};

export function insideTauri(): boolean {
  return "__TAURI_INTERNALS__" in window;
}
