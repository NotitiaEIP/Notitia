export interface Question {
  question: string;
  answer: string;
  // Also asked at the bottom of the home page.
  onHome?: boolean;
}

export const questions: Question[] = [
  {
    question: "Qu’est-ce que Notitia ?",
    answer:
      "Notitia est une application qui enregistre une réunion, la transcrit et en tire un compte rendu : le résumé, les décisions, et les actions avec leur responsable. Tout se passe sur votre téléphone ou votre ordinateur, sans cloud.",
  },
  {
    question: "Mes réunions partent-elles sur Internet ?",
    answer:
      "Non. Ni l’audio, ni la transcription, ni le compte rendu ne quittent vos appareils. L’app n’embarque aucun outil de statistiques, et son code est public.",
    onHome: true,
  },
  {
    question: "Notitia marche-t-elle avec Teams, Meet ou Zoom ?",
    answer:
      "Oui, depuis l’ordinateur, sans robot qui rejoint l’appel : Notitia enregistre votre micro et ce que joue l’ordinateur. C’est prêt sous Linux, et en préparation sous Windows.",
    onHome: true,
  },
  {
    question: "Et pour une réunion en salle ?",
    answer:
      "Posez le téléphone sur la table et touchez Enregistrer. À la fin, touchez Arrêter : le compte rendu s’écrit.",
  },
  {
    question: "Faut-il une connexion ?",
    answer:
      "Non. Enregistrer, transcrire et rédiger le compte rendu fonctionnent en mode avion. Le réseau ne sert qu’à installer l’app et ses modèles.",
    onHome: true,
  },
  {
    question: "Comment passer du téléphone à l’ordinateur ?",
    answer:
      "Scannez le QR code affiché par l’ordinateur. Vos réunions passent ensuite de l’un à l’autre sur votre Wi-Fi, chiffrées de bout en bout, sans compte ni serveur.",
  },
  {
    question: "Combien de temps l’audio est-il gardé ?",
    answer:
      "30 jours au plus, chiffré, puis il s’efface. Vous pouvez choisir moins. La transcription et le compte rendu restent jusqu’à ce que vous les effaciez.",
  },
  {
    question: "Comment vérifier ce qui est écrit ?",
    answer:
      "Chaque action garde la phrase d’où elle vient, avec le nom de la personne et le moment. Vous la relisez en un geste.",
  },
  {
    question: "Quelle différence avec Granola, Teams ou Copilot ?",
    answer:
      "Ces services transcrivent et résument vos réunions sur leurs serveurs. Notitia le fait sur votre appareil.",
    onHome: true,
  },
  {
    question: "Dois-je prévenir les participants ?",
    answer:
      "Oui. Prévenez-les et demandez leur accord avant d’enregistrer. Notitia ne garde aucune empreinte de voix et ne devine jamais les émotions.",
    onHome: true,
  },
  {
    question: "Combien coûte Notitia ?",
    answer:
      "Rien pendant la bêta. À la sortie, nous prévoyons une version gratuite sans limite de réunions, une version Plus à 6,99 € par mois ou 59 € par an, et une licence pour les organisations à 10 € par personne et par mois.",
  },
  {
    question: "Quand sort Notitia ?",
    answer:
      "La bêta ouvre en février 2027 sur Android et iPhone, puis sur ordinateur.",
  },
];
