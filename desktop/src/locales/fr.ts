// Every text of the interface, in French, the language of the app until the Greenlight (docs/projet/cadre.md).
// English is a second dictionary of the same shape: src/locales/en.ts.

export const fr = {
  app: "Notitia",
  sections: { meetings: "Réunions", actions: "Actions" },
  onDevice: "Sur cet ordinateur",
  onDeviceDetail: "Tout reste sur cet ordinateur, chiffré. Rien n’est envoyé sur Internet.",
  search: "Rechercher dans les réunions",
  settings: "Réglages",
  close: "Fermer",
  cancel: "Annuler",
  locale: "fr-FR",
  today: "Aujourd’hui",
  yesterday: "Hier",
  defaultTitle: (date: string, hour: string) => `Réunion du ${date} à ${hour}`,
  retry: "Réessayer",
  demoBanner: "Mode démonstration : les réunions affichées sont inventées et rien n’est enregistré.",

  list: {
    emptyTitle: "Aucune réunion",
    emptyBody: "Les réunions de cet ordinateur apparaîtront ici, avec leur compte rendu.",
    noResultTitle: "Aucun résultat",
    noResultBody: "Aucune réunion ne correspond à cette recherche.",
    pending: "Compte rendu à venir",
    failed: "Compte rendu en échec",
    unavailable: "Sans compte rendu",
    unsaved: "Écriture en cours…",
  },

  detail: {
    noSelectionTitle: "Aucune réunion sélectionnée",
    noSelectionBody: "Choisissez une réunion dans la liste.",
    title: "Titre de la réunion",
    summary: "Résumé",
    decisions: "Décisions",
    actions: "Actions",
    transcript: "Transcription",
    noSummary: "Pas de résumé.",
    noActions: "Aucune action relevée.",
    noDecisions: "Aucune décision relevée.",
    owner: "Responsable",
    ownerNone: "Sans responsable",
    due: "Échéance",
    done: "Terminée",
    unreadable: "Cette réunion ne peut pas être lue.",
    writing: "Le compte rendu n’est pas encore écrit.",
    writingNoEngine:
      "Le compte rendu sera écrit dès qu’un moteur de rédaction sera disponible sur cet ordinateur. Aucun n’est installé pour l’instant.",
    writingEngine: "Le compte rendu s’écrit sur cet ordinateur.",
    failed: "Le compte rendu n’a pas pu être écrit.",
    unavailable: "Cette réunion n’a pas de compte rendu.",
    rewrite: "Écrire le compte rendu",
    noTranscriptNoEngine:
      "Aucune transcription : aucun moteur de transcription n’est installé sur cet ordinateur pour l’instant. L’audio est gardé, chiffré, et sera transcrit dès qu’un moteur arrivera.",
    noTranscript: "La transcription n’est pas encore écrite.",
    transcribedUpTo: (done: string, total: string) => `Transcrit jusqu’à ${done} sur ${total}.`,
    silent: "Passage non transcrit",
  },

  actionsView: {
    emptyTitle: "Aucune action",
    emptyBody: "Les actions relevées dans vos comptes rendus apparaissent ici, toutes réunions confondues.",
    open: "À faire",
    finished: "Terminées",
    late: "En retard",
    inMeeting: "Dans la réunion",
  },

  settingsView: {
    title: "Réglages",
    privacy: "Confidentialité",
    privacyPoints: [
      "Aucune donnée ne quitte cet ordinateur : l’application n’ouvre aucune connexion pour vos réunions.",
      "L’audio est compressé puis chiffré. La clé est gardée par le système, pas à côté des réunions.",
      "Aucune sauvegarde dans le cloud, aucune télémétrie, aucun rapport d’erreur envoyé.",
      "Ni empreinte vocale ni analyse d’émotion. Les locuteurs sont séparés réunion par réunion.",
    ],
    engines: "Moteurs",
    enginesNone: "Aucun moteur de transcription ni de rédaction n’est installé pour l’instant.",
    enginesSpeech: "Transcription",
    enginesText: "Compte rendu",
    enginesLocal: "sur cet ordinateur",
    enginesRemote: "hors de l’ordinateur",
    data: "Vos données",
    location: "Dossier des réunions",
    eraseAll: "Effacer toutes mes données",
    eraseTitle: "Effacer toutes les réunions ?",
    eraseBody: "Tous les audios, transcriptions et comptes rendus seront supprimés de cet ordinateur, sans retour possible.",
    version: "Version",
  },

  open: {
    failedTitle: "Notitia ne peut pas ouvrir vos réunions",
    failedBody: "Le dossier des réunions est illisible. Vérifiez qu’il existe et que vous pouvez y écrire.",
    loading: "Ouverture de vos réunions…",
  },

  nav: {
    all: "Toutes les réunions",
    actions: "Actions",
  },

  quick: {
    placeholder: "Aller à une réunion…",
    none: "Aucune réunion trouvée.",
    hint: "↑ ↓ pour choisir, Entrée pour ouvrir",
    title: "Ouverture rapide",
  },

  settingsTabs: {
    general: "Général",
    engines: "Moteurs",
    privacy: "Confidentialité",
    devices: "Appareils",
  },

  general: {
    language: "Langue",
    languageHelp: "La langue de l’interface. Les réunions, elles, gardent la langue dans laquelle elles ont été dites.",
    theme: "Apparence",
    themeSystem: "Système",
    themeLight: "Clair",
    themeDark: "Sombre",
    accent: "Couleur d’accent",
    accentHelp: "Elle sert à agir et à montrer ce qui est sélectionné.",
    accents: {
      default: "Bleu système",
      purple: "Violet",
      pink: "Rose",
      red: "Rouge",
      orange: "Orange",
      green: "Vert",
      graphite: "Graphite",
    },
    sortOrder: "Trier les réunions par",
    sortRecent: "Date, la plus récente d’abord",
    sortOld: "Date, la plus ancienne d’abord",
    sortTitle: "Titre",
  },

  devices: {
    body: "Reliez ce poste à votre téléphone pour retrouver vos réunions des deux côtés, sans compte et sans serveur.",
    soon: "Bientôt",
    generate: "Générer un QR code",
    regenerate: "Générer un autre code",
    previewNotice:
      "Aperçu seulement : le lien entre appareils n’est pas encore actif (prochaine étape de l’équipe). Ce code ne donne accès à aucune donnée et ne relie rien.",
    previewAlt: "QR code d’aperçu",
    codeLabel: "Code d’aperçu",
  },
};

export type Strings = typeof fr;
