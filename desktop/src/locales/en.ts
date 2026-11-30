import type { Strings } from "./fr";

// The same texts in English. The shape is the French one's, which the compiler holds: a text added to one and not the
// other does not build.
export const en: Strings = {
  app: "Notitia",
  sections: { meetings: "Meetings", actions: "Actions" },
  onDevice: "On this computer",
  onDeviceDetail: "Everything stays on this computer, encrypted. Nothing is sent over the Internet.",
  search: "Search meetings",
  settings: "Settings",
  close: "Close",
  cancel: "Cancel",
  locale: "en-US",
  today: "Today",
  yesterday: "Yesterday",
  defaultTitle: (date: string, hour: string) => `Meeting on ${date} at ${hour}`,
  retry: "Try again",
  demoBanner: "Demo mode: the meetings shown are made up and nothing is recorded.",

  list: {
    emptyTitle: "No meetings",
    emptyBody: "The meetings of this computer will appear here, with their minutes.",
    noResultTitle: "No results",
    noResultBody: "No meeting matches this search.",
    pending: "Minutes to come",
    failed: "Minutes failed",
    unavailable: "No minutes",
    unsaved: "Saving…",
  },

  detail: {
    noSelectionTitle: "No meeting selected",
    noSelectionBody: "Pick a meeting in the list.",
    title: "Meeting title",
    summary: "Summary",
    decisions: "Decisions",
    actions: "Actions",
    transcript: "Transcript",
    noSummary: "No summary.",
    noActions: "No actions found.",
    noDecisions: "No decisions found.",
    owner: "Owner",
    ownerNone: "No owner",
    due: "Due date",
    done: "Done",
    unreadable: "This meeting cannot be read.",
    writing: "The minutes are not written yet.",
    writingNoEngine:
      "The minutes will be written as soon as a writing engine is available on this computer. None is installed yet.",
    writingEngine: "The minutes are being written on this computer.",
    failed: "The minutes could not be written.",
    unavailable: "This meeting has no minutes.",
    rewrite: "Write the minutes",
    noTranscriptNoEngine:
      "No transcript: no transcription engine is installed on this computer yet. The audio is kept, encrypted, and will be transcribed as soon as an engine arrives.",
    noTranscript: "The transcript is not written yet.",
    transcribedUpTo: (done: string, total: string) => `Transcribed up to ${done} of ${total}.`,
    silent: "Passage not transcribed",
  },

  actionsView: {
    emptyTitle: "No actions",
    emptyBody: "The actions found in your minutes appear here, across all meetings.",
    open: "To do",
    finished: "Done",
    late: "Late",
    inMeeting: "In the meeting",
  },

  settingsView: {
    title: "Settings",
    privacy: "Privacy",
    privacyPoints: [
      "No data leaves this computer: the app opens no connection for your meetings.",
      "The audio is compressed then encrypted. The key is kept by the system, not beside the meetings.",
      "No cloud backup, no telemetry, no error report sent.",
      "No voiceprint and no emotion analysis. Speakers are told apart meeting by meeting.",
    ],
    engines: "Engines",
    enginesNone: "No transcription or writing engine is installed yet.",
    enginesSpeech: "Transcription",
    enginesText: "Minutes",
    enginesLocal: "on this computer",
    enginesRemote: "outside the computer",
    data: "Your data",
    location: "Data folder",
    eraseAll: "Erase all my data",
    eraseTitle: "Erase all meetings?",
    eraseBody: "All audio, transcripts and minutes will be deleted from this computer, with no way back.",
    version: "Version",
  },

  open: {
    failedTitle: "Notitia cannot open your meetings",
    failedBody: "The meetings folder cannot be read. Check that it exists and that you can write to it.",
    loading: "Opening your meetings…",
  },

  nav: {
    all: "All meetings",
    actions: "Actions",
  },

  quick: {
    placeholder: "Go to a meeting…",
    none: "No meeting found.",
    hint: "↑ ↓ to choose, Enter to open",
    title: "Quick open",
  },

  settingsTabs: {
    general: "General",
    engines: "Engines",
    privacy: "Privacy",
    devices: "Devices",
  },

  general: {
    language: "Language",
    languageHelp: "The language of the interface. Meetings keep the language they were spoken in.",
    theme: "Appearance",
    themeSystem: "System",
    themeLight: "Light",
    themeDark: "Dark",
    accent: "Accent colour",
    accentHelp: "It marks what you can act on and what is selected.",
    accents: {
      default: "System blue",
      purple: "Purple",
      pink: "Pink",
      red: "Red",
      orange: "Orange",
      green: "Green",
      graphite: "Graphite",
    },
    sortOrder: "Sort meetings by",
    sortRecent: "Date, newest first",
    sortOld: "Date, oldest first",
    sortTitle: "Title",
  },

  devices: {
    body: "Link this computer to your phone to find your meetings on both, with no account and no server.",
    soon: "Soon",
    generate: "Generate a QR code",
    regenerate: "Generate another code",
    previewNotice:
      "Preview only: linking devices is not active yet (the team's next step). This code gives access to no data and links nothing.",
    previewAlt: "Preview QR code",
    codeLabel: "Preview code",
  },
};
