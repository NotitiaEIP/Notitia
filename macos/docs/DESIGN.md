# Identité visuelle — la maquette commune

## Intention

En novembre 2026, l'équipe a dessiné une maquette par système (iOS, macOS, Android, Windows, Linux) avec la même
base : un seul accent violet, les mêmes rubriques et la même façon d'ouvrir une réunion. L'app Mac la suit, dans
le style de macOS 26 (Liquid Glass). Le contenu de l'utilisateur reste ce qui attire l'œil.

## Principes

1. **Un seul accent, le violet** `Color.notitia` (#882DCD, plus clair en mode sombre), posé sur toute l'app par
   `.tint`. Il sert à agir, à sélectionner et à signaler. Le reste est en gris et en couleurs système.
2. **Deux exceptions** : le rouge pour Arrêter un enregistrement et pour supprimer, et une couleur par personne
   dans la transcription (`SpeakerPalette`). Un retard ou une action faite se dit en violet, en gras ou en mots,
   jamais avec une nouvelle couleur.
3. **SF Pro et SF Symbols.** Aucune police ni icône tierce. Pas d'emoji dans l'interface.
4. **Composants natifs d'abord** : `NavigationSplitView` à trois colonnes, `List(.sidebar)`, `Form(.grouped)`,
   `.inspector`, `ContentUnavailableView`, `Menu`, `Picker(.segmented)`, scène `Settings`.
5. **Liquid Glass pour ce qui flotte** : bouton « Enregistrer une réunion » (`.glassProminent`), barre
   d'enregistrement, lecteur audio, barre de génération et champ de « Demander à Notitia » (`.glassEffect`), réunis
   dans un `GlassEffectContainer`. La barre d'outils est en verre d'elle-même.

## Écrans

| Écran | Ce qu'on y voit |
|---|---|
| Barre latérale | « Enregistrer une réunion » en haut (l'enregistrement en cours à sa place), Notes, Réunions, Actions, Demander à Notitia, dossiers, tags, corbeille ; « Tout reste sur ce Mac » et les réglages en bas |
| Notes | Liste groupée par jour (Aujourd'hui, Hier, Cette semaine, puis par mois), épinglées en tête |
| Réunion | Onglets Note (modifiable, Résumer, Mise en forme, ajouter une action) et Transcription (verrouillée, lecteur en bas) |
| Enregistrement | Transcription en direct à gauche, notes à droite, barre flottante en bas |
| Actions | À faire puis faites, ou par réunion ; choisir une action ouvre sa note |
| Demander à Notitia | Historique de la session au milieu, questions et passages cités à droite |
| Réglages | Général, Transcription, Compte rendu, Mes données |

## Jetons (`apple/Notitia/DesignSystem/Theme.swift`)

| Jeton | Valeurs |
|---|---|
| `Spacing` | 2 · 4 · 8 · 12 · 16 · 24 · 40 |
| `Radius` | 6 (petit) · 10 (moyen) · 14 (grand) |
| `Metrics.readableWidth` | 760 pt (largeur de lecture d'une note) |
| `Metrics.indentWidth` | 24 pt par niveau d'indentation |

## Typographie de l'éditeur

| Bloc | Police |
|---|---|
| Titre de la note | SF Pro 34 Bold |
| Titre 1 / 2 / 3 | SF Pro 28 Bold / 22 Semibold / 18 Semibold |
| Texte, listes, citations | SF Pro 15, interligne 5 pt |
| Code | SF Mono 13 |

## Icône

Carré arrondi au gabarit macOS, fond papier légèrement ligné, « N » en serif New York graphite,
et une courte onde sonore bleu système : la prise de notes et la transcription.
Générée par script (CoreGraphics) dans `Resources/Assets.xcassets/AppIcon.appiconset`. Une version
Icon Composer (Liquid Glass, variantes sombre et teintée) reste à faire.

## Captures

Générées automatiquement (`-NotitiaDemoMode YES -NotitiaSnapshots YES`). La barre latérale et l'inspecteur
utilisent des matériaux translucides que cette méthode ne sait pas capturer : ils apparaissent vides sur les
images, mais s'affichent normalement dans l'application.

| | |
|---|---|
| ![Note claire](screenshots/1-note-light.png) | ![Note sombre](screenshots/5-note-dark.png) |
| ![Réunion](screenshots/2-meeting-light.png) | ![Carte mentale](screenshots/3-mindmap-light.png) |
| ![Aide](screenshots/4-help-light.png) | ![Aide, sombre](screenshots/4-help-dark.png) |
| ![Transcription enrichie](screenshots/6-transcript-light.png) | ![Citer avec le contexte](screenshots/7-quote-light.png) |

Transcription enrichie : les annotations sont des puces grises discrètes (SF Symbols, sans emoji), toujours suivies
de « automatique ». Le ton d'un passage est un bandeau dont le filet a un sens : vert pour un passage positif,
orange pour un passage tendu, gris sinon.

### Tutoriel du premier lancement

Sept pages : bienvenue, organiser, écrire, enregistrer, intelligence, confidentialité, choix de départ.
Chaque illustration reproduit l'interface réelle en version simplifiée. Navigation au clavier (← →, Entrée).
Les captures sont rendues hors écran (`ImageRenderer`) : les boutons AppKit, comme « Passer le tutoriel »,
y apparaissent comme des rectangles jaunes, mais s'affichent normalement dans l'application.

| | |
|---|---|
| ![Bienvenue](screenshots/tutorial-0-light.png) | ![Organiser](screenshots/tutorial-1-light.png) |
| ![Écrire](screenshots/tutorial-2-light.png) | ![Enregistrer](screenshots/tutorial-3-dark.png) |
| ![Intelligence](screenshots/tutorial-4-light.png) | ![Démarrer](screenshots/tutorial-6-light.png) |
