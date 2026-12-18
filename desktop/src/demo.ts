import { BackendError, type Backend, type RecordingCommand, SOUND_RATE } from "./backend";
import { dayKey } from "./format";
import type { Change, CoreEvent, Edit, Edited, Entry, FileEnd, FileSent, Info, Line, Meeting, Minutes, Organisation, OrganisationChange, Recorder, Stage } from "./wire";

const DEMO_CODE = "K7Q2M-XR9PD";

// A stand-in for the core, in memory, for `npm run dev` in a browser: it lets the design be worked on without a
// window of Tauri. Everything here is made up, and disappears with the page.

const MINUTE = 60_000;
const ago = (ms: number) => new Date(Date.now() - ms).toISOString();

interface Stored {
  meeting: Meeting;
  lines: Line[];
}

// A window of 30 s heard every 3 s: ten times faster than it was said, as a model on a recent computer.
const WINDOW_MS = 30_000;
const HEARD_EVERY_MS = 3_000;

// As the core says it (core/src/stage.rs), for the few stages the demo goes through: the time left at its own pace.
function stageOf(meeting: Meeting): Stage | undefined {
  const heard = meeting.transcribedMs;
  if (heard !== undefined) {
    const leftMs = ((meeting.durationMs - heard) / WINDOW_MS) * HEARD_EVERY_MS;
    return { type: "hearing", heardMs: Math.min(heard, meeting.durationMs), ...(heard > 0 ? { leftMs } : {}) };
  }
  switch (meeting.minutes.type) {
    case "writing":
      return { type: "writing" };
    case "failed":
      return { type: "failed" };
    case "unavailable":
      return { type: "neverWritten" };
    case "written":
      return undefined;
  }
}

function stagesOf(stored: Stored[]): Record<string, Stage> {
  return Object.fromEntries(
    stored.flatMap(({ meeting }) => {
      const stage = stageOf(meeting);
      return stage ? [[meeting.id, stage] as const] : [];
    }),
  );
}

function sample(): Stored[] {
  const sprint: Minutes = {
    summary:
      "L’équipe a fait le point sur la démo de fin de sprint. Le pont vers le cœur fonctionne sur les trois systèmes, il reste à brancher l’enregistrement de l’ordinateur. La revue du lundi est maintenue.",
    decisions: ["La démo a lieu le vendredi à 14 h.", "L’enregistrement de l’ordinateur passe avant la recherche."],
    actions: [
      {
        id: "a1",
        text: "Préparer le jeu de réunions d’exemple pour la démo",
        owner: "Lucas",
        due: dayKey(new Date(Date.now() + 2 * 86_400_000)),
        done: false,
        reminder: false,
        source: { quote: "Lucas, tu prépares les réunions d’exemple pour vendredi.", speaker: "Clément", atMs: 412_000 },
      },
      {
        id: "a2",
        text: "Tester l’enregistrement sur une machine Linux",
        owner: "Nathan",
        due: dayKey(new Date(Date.now() - 86_400_000)),
        done: false,
        reminder: false,
        source: { quote: "Je regarde ça sur ma Fedora demain.", speaker: "Nathan", atMs: 655_000 },
      },
      { id: "a3", text: "Rédiger le registre des traitements", done: true, reminder: false },
    ],
  };
  const lines: Line[] = [
    { atMs: 0, speaker: "Clément", text: "Bonjour à tous, on commence par la démo de vendredi." },
    { atMs: 21_000, speaker: "Lucas", text: "Côté Mac tout est prêt, il me manque seulement des réunions d’exemple." },
    { atMs: 412_000, speaker: "Clément", text: "Lucas, tu prépares les réunions d’exemple pour vendredi." },
    { atMs: 655_000, speaker: "Nathan", text: "Je regarde ça sur ma Fedora demain." },
    { atMs: 790_000, speaker: "Clément", text: "Parfait. On décide : la démo a lieu vendredi à 14 h." },
  ];
  const entretien: Minutes = {
    summary: "Entretien avec une cadre de santé : les réunions de service sont confidentielles et ne peuvent pas passer par un cloud.",
    decisions: ["Proposer la bêta à son équipe en janvier."],
    actions: [{ id: "b1", text: "Envoyer le lien de la bêta", owner: "Clément", done: false, reminder: false }],
  };
  return [
    {
      meeting: {
        id: "demo-4",
        startedAt: ago(40 * MINUTE),
        durationMs: 36 * MINUTE,
        transcribedMs: 9 * MINUTE,
        modifiedAt: ago(4 * MINUTE),
        device: "demo",
        title: "Point produit",
        minutes: { type: "writing" },
      },
      lines: [{ atMs: 0, speaker: "Clément", text: "On reprend la feuille de route du trimestre." }],
    },
    {
      meeting: {
        id: "demo-1",
        startedAt: ago(3 * 3_600_000),
        durationMs: 14 * MINUTE,
        modifiedAt: ago(2 * 3_600_000),
        device: "demo",
        title: "Revue de sprint",
        speakers: ["Clément", "Lucas", "Nathan"],
        minutes: { type: "written", minutes: sprint },
      },
      lines,
    },
    {
      meeting: {
        id: "demo-2",
        startedAt: ago(27 * 3_600_000),
        durationMs: 38 * MINUTE,
        modifiedAt: ago(26 * 3_600_000),
        device: "demo",
        title: "Entretien utilisateur : CHU",
        minutes: { type: "written", minutes: entretien },
      },
      lines: [{ atMs: 0, text: "Merci de me recevoir. Pouvez-vous décrire une de vos réunions de service ?" }],
    },
    {
      meeting: {
        id: "demo-3",
        startedAt: ago(5 * 86_400_000),
        durationMs: 52 * MINUTE,
        modifiedAt: ago(5 * 86_400_000),
        device: "demo",
        minutes: { type: "failed" },
      },
      lines: [],
    },
  ];
}

const tone = (ms: number): Int16Array => {
  const samples = new Int16Array(Math.round((ms / 1000) * SOUND_RATE));
  samples.forEach((_, at) => {
    samples[at] = Math.round(Math.sin((at / SOUND_RATE) * 2 * Math.PI * 220) * 2_000 * (1 - (at % 8_000) / 8_000));
  });
  return samples;
};

function seedOrganisation(): Organisation {
  const day = 86_400;
  return {
    writable: true,
    folders: [{ id: "f1", name: "Clients" }],
    meetings: {
      "demo-1": { pinned: true, tags: ["sprint", "équipe"] },
      "demo-2": { folder: "f1", tags: ["entretien"] },
      "demo-3": { trashedAt: new Date(Date.now() - 3 * day * 1000).toISOString() },
    },
  };
}

// What the user retyped, as the core keeps it in the meeting: without its text, a value goes back to the core's.
function retyped(before: Edited, edit: Extract<Edit, { type: "retypeSummary" | "retypeDecisions" | "retypeLine" }>): Edited | undefined {
  const next: Edited = structuredClone(before);
  if (edit.type === "retypeSummary") {
    if (edit.text === undefined) delete next.summary;
    else next.summary = edit.text;
  } else if (edit.type === "retypeDecisions") {
    if (edit.decisions === undefined) delete next.decisions;
    else next.decisions = edit.decisions.map((line) => line.trim()).filter(Boolean);
  } else {
    const lines = (next.lines ??= {});
    if (edit.text === undefined) delete lines[String(edit.atMs)];
    else lines[String(edit.atMs)] = edit.text;
    if (Object.keys(lines).length === 0) delete next.lines;
  }
  return Object.keys(next).length === 0 ? undefined : next;
}

export function createDemo(): Backend {
  let stored = sample();
  let organisation = seedOrganisation();
  let emit: (event: CoreEvent) => void = () => {};
  let recorder: Recorder = { state: "idle" };
  let timer: ReturnType<typeof setInterval> | undefined;
  let recordingId: string | undefined;
  let linking: ReturnType<typeof setTimeout> | undefined;

  const rank = (id: string) => stored.findIndex((entry) => entry.meeting.id === id);
  const tell = (event: CoreEvent) => queueMicrotask(() => emit(event));
  const changed = (id: string) => {
    const at = rank(id);
    const entry = stored[at];
    const stage = entry && stageOf(entry.meeting);
    if (entry) tell({ type: "changed", meeting: entry.meeting, at, ...(stage ? { stage } : {}) });
  };
  // The meeting heard goes on a window at a time, then its minutes are written.
  const hear = () => {
    const entry = stored.find((candidate) => candidate.meeting.transcribedMs !== undefined);
    if (!entry || entry.meeting.transcribedMs === undefined) return clearInterval(hearing);
    const heard = entry.meeting.transcribedMs + WINDOW_MS;
    entry.meeting = { ...entry.meeting, transcribedMs: heard < entry.meeting.durationMs ? heard : undefined };
    changed(entry.meeting.id);
    if (entry.meeting.transcribedMs === undefined) setTimeout(() => write(entry.meeting.id), 1_500);
  };
  let hearing: ReturnType<typeof setInterval> | undefined;
  const setRecorder = (next: Recorder) => {
    recorder = next;
    tell({ type: "recorder", ...next });
  };

  const tellOrganisation = () => tell({ type: "organisation", ...organisation });

  // The same rules as the core (core/src/library/organisation.rs), in memory.
  function organise(change: OrganisationChange): void {
    const next: Organisation = structuredClone(organisation);
    const entry = (id: string): Entry => (next.meetings[id] ??= {});
    switch (change.type) {
      case "pin":
        entry(change.meeting).pinned = change.on;
        break;
      case "moveToFolder":
        if (change.folder !== null && !next.folders.some((folder) => folder.id === change.folder)) throw new BackendError("invalid");
        if (change.folder === null) delete entry(change.meeting).folder;
        else entry(change.meeting).folder = change.folder;
        break;
      case "tags":
        entry(change.meeting).tags = [...new Map(change.tags.map((tag) => [tag.trim().toLowerCase(), tag.trim()])).values()].filter(Boolean);
        break;
      case "trash":
        for (const id of change.meetings) entry(id).trashedAt ??= new Date().toISOString();
        break;
      case "restore":
        for (const id of change.meetings) delete entry(id).trashedAt;
        break;
      case "purge": {
        const ids = (change.meetings ?? Object.keys(next.meetings)).filter((id) => next.meetings[id]?.trashedAt !== undefined);
        stored = stored.filter((candidate) => !ids.includes(candidate.meeting.id));
        for (const id of ids) delete next.meetings[id];
        if (ids.length > 0) tell({ type: "removed", meetings: ids });
        break;
      }
      case "createFolder": {
        const name = change.name.trim();
        if (!name || next.folders.some((folder) => folder.name.toLowerCase() === name.toLowerCase())) throw new BackendError("invalid");
        next.folders.push({ id: `f${Date.now()}`, name });
        break;
      }
      case "renameFolder": {
        const name = change.name.trim();
        const folder = next.folders.find((candidate) => candidate.id === change.folder);
        if (!folder || !name) throw new BackendError("invalid");
        folder.name = name;
        break;
      }
      case "deleteFolder":
        next.folders = next.folders.filter((folder) => folder.id !== change.folder);
        for (const known of Object.values(next.meetings)) if (known.folder === change.folder) delete known.folder;
        break;
    }
    for (const [id, known] of Object.entries(next.meetings)) {
      if (!known.pinned) delete known.pinned;
      if (known.tags && known.tags.length === 0) delete known.tags;
      if (Object.keys(known).length === 0) delete next.meetings[id];
    }
    organisation = next;
    tellOrganisation();
  }

  function tellEngines() {
    tell({ type: "engines", speech: [{ name: "démo", remote: false }], text: [{ name: "démo", remote: false }], embedding: [], refused: [] });
  }

  function write(id: string) {
    const entry = stored.find((candidate) => candidate.meeting.id === id);
    if (!entry) return;
    entry.meeting = {
      ...entry.meeting,
      minutes: {
        type: "written",
        minutes: {
          summary: "Compte rendu d’exemple, écrit par la démonstration. Le vrai moteur de rédaction arrivera avec le cœur.",
          decisions: [],
          actions: [{ id: "n1", text: "Relire ce compte rendu d’exemple", done: false, reminder: false }],
        },
      },
    };
    entry.lines = [{ atMs: 0, text: "Ceci est une transcription d’exemple." }];
    changed(id);
  }

  return {
    demo: true,

    async open(onEvent): Promise<Info> {
      emit = onEvent;
      tellEngines();
      tell({ type: "listed", meetings: stored.map((entry) => entry.meeting), stages: stagesOf(stored) });
      clearInterval(hearing);
      hearing = setInterval(hear, HEARD_EVERY_MS);
      tellOrganisation();
      tell({ type: "recorder", ...recorder });
      return {
        version: "démo",
        directory: "(en mémoire)",
        key: "ready",
        model: { folder: "(en mémoire)/models", file: "ggml-small-q8_0.bin", bytes: 264_464_607 },
      };
    },

    async organise(change: OrganisationChange): Promise<void> {
      organise(change);
    },

    async maintain(): Promise<void> {},

    async apply(change: Change): Promise<void> {
      if (change.type === "delete") {
        stored = stored.filter((entry) => !change.meetings.includes(entry.meeting.id));
        tell({ type: "removed", meetings: change.meetings });
        return;
      }
      if (change.type === "forgetDevice") {
        tell({ type: "devices", devices: [] });
        return;
      }
      // The demo links no device and reads no file: no conflict to dismiss, nothing that arrived to open.
      if (change.type === "dismissConflicts" || change.type === "opened") return;
      const entry = stored.find((candidate) => candidate.meeting.id === change.meeting);
      if (!entry) throw new BackendError("not_found");
      if (change.type === "rewrite") {
        entry.meeting = { ...entry.meeting, minutes: { type: "writing" } };
        changed(entry.meeting.id);
        setTimeout(() => write(change.meeting), 1_500);
        return;
      }
      const { edit } = change;
      if (edit.type === "rename") {
        entry.meeting = { ...entry.meeting, title: edit.title.trim() || undefined };
      } else if (edit.type === "retypeSummary" || edit.type === "retypeDecisions" || edit.type === "retypeLine") {
        entry.meeting = { ...entry.meeting, edited: retyped(entry.meeting.edited ?? {}, edit) };
      } else if (entry.meeting.minutes.type === "written") {
        const minutes = entry.meeting.minutes.minutes;
        const actions = minutes.actions.map((action) => {
          if (action.id !== edit.action) return action;
          switch (edit.type) {
            case "setDone":
              return { ...action, done: edit.done };
            case "setOwner": {
              const { owner: _gone, ...rest } = action;
              return edit.owner ? { ...rest, owner: edit.owner } : rest;
            }
            case "setDue": {
              const { due: _gone, ...rest } = action;
              return edit.due ? { ...rest, due: edit.due } : rest;
            }
            case "setReminder":
              return { ...action, reminder: edit.on };
          }
        });
        entry.meeting = { ...entry.meeting, minutes: { type: "written", minutes: { ...minutes, actions } } };
      }
      changed(entry.meeting.id);
    },

    async meeting(id: string): Promise<Meeting> {
      const entry = stored.find((candidate) => candidate.meeting.id === id);
      if (!entry) throw new BackendError("not_found");
      return { ...entry.meeting, transcript: entry.lines };
    },

    async sound(id: string, fromMs: number, lengthMs: number): Promise<Int16Array> {
      const entry = stored.find((candidate) => candidate.meeting.id === id);
      if (!entry) throw new BackendError("not_found");
      return tone(Math.max(0, Math.min(lengthMs, entry.meeting.durationMs - fromMs)));
    },

    async startRecording(): Promise<void> {
      if (recorder.state !== "idle") return;
      const startedAt = new Date().toISOString();
      recordingId = `demo-${Date.now()}`;
      let recordedMs = 0;
      setRecorder({ state: "recording", startedAt, recordedMs, level: 0 });
      tell({ type: "computerSound", heard: true });
      timer = setInterval(() => {
        recordedMs += 100;
        const level = Math.min(1, Math.max(0, 0.35 + Math.sin(recordedMs / 230) * 0.25 + Math.random() * 0.25));
        if (recordedMs === 100 && recordingId) {
          stored.unshift({
            meeting: { id: recordingId, startedAt, durationMs: 0, modifiedAt: startedAt, device: "demo", minutes: { type: "writing" } },
            lines: [],
          });
          changed(recordingId);
          setRecorder({ state: "recording", meeting: recordingId, startedAt, recordedMs, level });
        } else {
          setRecorder({ state: "recording", ...(recordingId ? { meeting: recordingId } : {}), startedAt, recordedMs, level });
        }
        const entry = stored.find((candidate) => candidate.meeting.id === recordingId);
        if (entry && recordedMs % 10_000 === 0) {
          entry.meeting = { ...entry.meeting, durationMs: recordedMs };
          changed(entry.meeting.id);
        }
      }, 100);
    },

    async recording(command: RecordingCommand): Promise<void> {
      if (recorder.state === "idle" || recorder.state === "failed") {
        if (command === "dismiss") setRecorder({ state: "idle" });
        return;
      }
      const { startedAt, recordedMs } = recorder;
      const meeting = "meeting" in recorder && recorder.meeting ? { meeting: recorder.meeting } : {};
      if (command === "pause") {
        clearInterval(timer);
        setRecorder({ state: "paused", ...meeting, startedAt, recordedMs });
      } else if (command === "resume") {
        let ms = recordedMs;
        clearInterval(timer);
        timer = setInterval(() => {
          ms += 100;
          setRecorder({ state: "recording", ...meeting, startedAt, recordedMs: ms, level: 0.3 + Math.random() * 0.4 });
        }, 100);
      } else if (command === "stop") {
        clearInterval(timer);
        const id = recordingId;
        const entry = stored.find((candidate) => candidate.meeting.id === id);
        if (entry) {
          entry.meeting = { ...entry.meeting, durationMs: recordedMs };
          changed(entry.meeting.id);
        }
        setRecorder({ state: "idle" });
        if (id) setTimeout(() => write(id), 2_500);
        recordingId = undefined;
      }
    },

    async microphones(): Promise<string[]> {
      return ["Microphone intégré (démo)", "Casque USB (démo)"];
    },

    async retryModel(): Promise<void> {
      tellEngines();
    },

    // A phone of the demo scans the code a few seconds after it shows: the panel goes through each of its steps.
    async invite(): Promise<string> {
      clearTimeout(linking);
      linking = setTimeout(() => {
        const key = "d".repeat(64);
        tell({ type: "devices", devices: [{ key, device: "phone-demo", name: "Pixel de démo", syncedAt: new Date().toISOString() }] });
        tell({ type: "connection", end: { type: "synced", peer: key, documents: stored.length, audios: 0, conflicts: [], pairing: true } });
      }, 6_000);
      return "NOTITIA1:DEMO:DEMO:127.0.0.1:0";
    },

    async stopInviting(): Promise<void> {
      clearTimeout(linking);
    },

    // The demo saves no file: it gives the code of its example, which opens its first meeting again.
    async sendFile(): Promise<FileSent> {
      await new Promise((done) => setTimeout(done, 800));
      return { end: { type: "written", meetings: 1, audios: 1 }, code: DEMO_CODE };
    },

    async pickFile(): Promise<boolean> {
      return true;
    },

    async receiveFiles(): Promise<void> {},

    async openFile(code: string): Promise<FileEnd> {
      await new Promise((done) => setTimeout(done, 800));
      const [first] = stored;
      if (code.toUpperCase().replace(/[\s-]/g, "") !== DEMO_CODE.replace("-", "") || !first) return { type: "refused", why: "code" };
      return { type: "imported", meetings: [first.meeting.id], audios: 0, conflicts: [], deleted: [] };
    },

    async forgetFile(): Promise<void> {},

    async requestAttention(): Promise<void> {},
  };
}
