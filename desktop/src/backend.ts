import type { Change, CoreEvent, Info, Meeting } from "./wire";

// A refusal of the app, as a code: nothing a meeting holds ever rides on an error (product rule 1).
export class BackendError extends Error {
  constructor(readonly code: string) {
    super(code);
  }
}

// What the window asks of the app. Tauri answers it with the core; the demo answers it in memory, for the design.
export interface Backend {
  readonly demo: boolean;
  // Listens first, then opens, so no event is missed. Rejects with a code when the meetings cannot be opened.
  open(onEvent: (event: CoreEvent) => void): Promise<Info>;
  apply(change: Change): Promise<void>;
  meeting(id: string): Promise<Meeting>;
}
