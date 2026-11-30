import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import { BackendError, type Backend } from "./backend";
import { type Change, type CoreEvent, type Info, type Meeting, parseEvent } from "./wire";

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

  async meeting(id: string): Promise<Meeting> {
    return JSON.parse(await call<string>("core_meeting", { id })) as Meeting;
  },
};

export function insideTauri(): boolean {
  return "__TAURI_INTERNALS__" in window;
}
