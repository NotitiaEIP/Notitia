import { BackendError, type Backend } from "./backend";
import { dayKey } from "./format";
import type { Change, CoreEvent, Info, Line, Meeting, Minutes } from "./wire";

// A stand-in for the core, in memory, for `npm run dev` in a browser: it lets the design be worked on without a
// window of Tauri. Everything here is made up, and disappears with the page.

const MINUTE = 60_000;
const ago = (ms: number) => new Date(Date.now() - ms).toISOString();

interface Stored {
  meeting: Meeting;
  lines: Line[];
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

export function createDemo(): Backend {
  let stored = sample();
  let emit: (event: CoreEvent) => void = () => {};

  const rank = (id: string) => stored.findIndex((entry) => entry.meeting.id === id);
  const tell = (event: CoreEvent) => queueMicrotask(() => emit(event));
  const changed = (id: string) => {
    const at = rank(id);
    const entry = stored[at];
    if (entry) tell({ type: "changed", meeting: entry.meeting, at });
  };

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
      tell({ type: "engines", speech: [{ name: "démo", remote: false }], text: [{ name: "démo", remote: false }], embedding: [] });
      tell({ type: "listed", meetings: stored.map((entry) => entry.meeting) });
      return { version: "démo", directory: "(en mémoire)" };
    },

    async apply(change: Change): Promise<void> {
      if (change.type === "delete") {
        stored = stored.filter((entry) => !change.meetings.includes(entry.meeting.id));
        tell({ type: "removed", meetings: change.meetings });
        return;
      }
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
  };
}
