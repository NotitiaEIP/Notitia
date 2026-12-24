# Architecture

## Vue d'ensemble

```
┌────────────────────────── Notitia (app macOS) ──────────────────────────┐
│  SwiftUI : barre latérale · liste · éditeur · inspecteur · réglages       │
│  AppKit  : BlockTextView (NSTextView) pour le texte des blocs             │
│  Contrôleurs : Workspace (fenêtre) · NoteEditorModel · RecordingController│
│  Core     : RustCore, le seul fichier qui voit le pont UniFFI              │
└──────────────────────────────┬───────────────────────────────────────────┘
                               │
┌──────────────────────────── NotitiaKit (package Swift) ──────────────────┐
│ Core     : MeetingCore (protocole), CoreSession, CoreWire (JSON),         │
│            MacEngines (moteurs prêtés), MeetingLinker, MeetingsKey        │
│ Models   : RichText, Block, NoteDocument, MindMap, TranscriptSegment,     │
│            TranscriptAnnotation,                                          │
│            Folder / Note / Tag / Recording (SwiftData)                    │
│ Editor   : BlockOperations, MarkdownShortcut, MindMapLayout,              │
│            TranscriptTimeline (pur, testé)                                │
│ AI       : TranscriptionEngine, AnnotationDetector, NoteAIService         │
│            (protocoles) + SpeechAnalyzer, SoundAnalysis, ToneAnalyzer,    │
│            FoundationModelsAIService (+ vérification des sources)         │
│ Audio    : AudioRecorder (AVAudioEngine)                                  │
│ Privacy  : AudioVault (AES-GCM), KeyStore (trousseau), RetentionPolicy,   │
│            TranscriptIntegrity (empreinte SHA-256)                        │
│ Storage  : AppPaths, NotitiaStore (suppression réelle, maintenance), SampleData │
│ Export   : MarkdownRenderer, DataExporter (portabilité RGPD)              │
│ Search   : NoteSearch                                                     │
└──────────────────────────────┬───────────────────────────────────────────┘
                               │ JSON (docs/adr/0004), son et clé
┌──────────────────────────── cœur Rust (core/) ───────────────────────────┐
│ réunions scellées · enregistrement · transcription · compte rendu ·       │
│ actions · recherche et réponses · conservation de l'audio                 │
└───────────────────────────────────────────────────────────────────────────┘
```

**Règle** : tout ce qui n'est pas de l'affichage va dans `NotitiaKit`, sous forme de fonctions pures
quand c'est possible, et avec des tests. L'app iOS réutilisera ce package tel quel.

## Le cœur Rust

Une réunion vit dans le cœur, comme sur les autres apps : son texte, son audio, son compte rendu et ses actions.

- **Compiler.** La cible Xcode `NotitiaCore` lance `apple/build-core.sh`, qui compile `core/ffi` en bibliothèque statique et
  génère le Swift du pont dans `apple/build/core/` (rien n'est commité). La cible est à part de l'app : le code généré ne
  supporte pas l'isolation `MainActor` par défaut.
- **Appeler.** `RustCore` tient le protocole `MeetingCore`. `CoreSession` l'appelle dans l'ordre, hors du fil principal, et
  publie son état ; les vues le lisent. Aucune règle métier dans ces deux fichiers.
- **Transcription.** Le cœur transcrit lui-même avec Whisper (docs/adr/0019), compilé par la feature `whisper`. `NotitiaModels`
  lui offre le modèle que le build a mis dans l'app, avant SpeechAnalyzer : si le modèle manque ou est refusé, Apple prend le
  relais, et `CoreSession.speech` dit qui sert et pourquoi. En quittant, l'app ferme d'abord le cœur : tué en pleine
  transcription, il compterait une faute au modèle.
- **Moteurs prêtés.** Le cœur ne sait pas encore écrire un compte rendu ni répondre seul : `MacEngines` lui prête Apple
  Intelligence et les plongements de phrases du système (docs/adr/0010), et SpeechAnalyzer en relais. Un moteur absent fait attendre la réunion, sans rien perdre.
- **Base de l'app.** Une réunion du cœur a un `Recording` (`meetingID`) rangé dans une note : `MeetingLinker` le crée, le met à
  jour et le retire. La base garde les notes, les dossiers, les annotations et les noms des voix, jamais le texte ni l'audio
  d'une réunion du cœur. La corbeille de l'app fait foi.
- **Réunions d'avant le cœur.** À l'ouverture, leur texte est écrit pour le cœur au format `.notitia`, qui le scelle : elles
  entrent dans la recherche et les réponses. Leur transcription et leur audio d'origine restent où ils étaient. Une réunion à
  la corbeille n'est pas reprise.

## Où est quoi (par fonctionnalité)

Chemins relatifs à `apple/`. App = `Notitia/`, Kit = `NotitiaKit/Sources/NotitiaKit/`,
Tests = `NotitiaKit/Tests/NotitiaKitTests/`.

| Fonctionnalité | App (interface) | Kit (logique) | Tests |
|---|---|---|---|
| Démarrage, fenêtre, menus | `App/NotitiaApp`, `RootView`, `Workspace` (sélection, glisser-déposer, alertes), `AppCommands`, `AppServices` (services partagés), `Preferences` | — | — |
| Organisation (dossiers, tags, corbeille) | `Features/Sidebar/SidebarView`, `Features/NoteList/NoteListView`, `Features/Inspector/InspectorView` | `Models/PersistentModels` (`Folder`, `Note`, `Tag`, `Recording`), `Storage/NotitiaStore` | `PrivacyTests` (« Base de données et RGPD ») |
| Recherche, ouverture rapide (⌘K) | `Features/Welcome/QuickOpenView`, `NoteListView` (ajoute les réunions que trouve le cœur) | `Search/NoteSearch`, `CoreSession.search` | `AITests` (« Recherche ») |
| Éditeur par blocs | `Features/Editor/NoteEditorView`, `NoteEditorModel` (annulation, sélection), `BlockRowView` (rendu d'un bloc, menu `/`, images), `BlockTextView` (NSTextView, collage), `RichTextView`, `RichTextConverter`, `BlockSelectionResponder` (+ `BlockPasteboard`), `App/AppCommands` (`EditorUndo`) | `Models/Block` (`BlockKind`, `NoteDocument`), `Models/RichText`, `Models/NoteColor`, `Editor/BlockOperations`, `Editor/BlockSelection`, `Editor/PasteOperations`, `Editor/EditHistory`, `Editor/MarkdownShortcut` | `BlockOperationsTests`, `BlockSelectionTests`, `PasteOperationsTests`, `EditHistoryTests`, `RichTextTests` |
| Enregistrement et transcription | `Features/Recording/RecordingController` (le micro → le cœur, et les analyses du Mac), `RecordingViews` (consentement, barre, bloc transcription), `AudioPlaybackController`, `CoreAudioPlayer` | `Audio/AudioRecorder`, `Core/CoreSession`, `Core/MacEngines`, `Models/TranscriptSegment`, `AI/AIProtocols` (`TranscriptionEngine`, `EngineCatalog`), `AI/AppleSpeechTranscriptionEngine` (SpeechAnalyzer), `AI/DemoTranscriptionEngine` | `TranscriptAnnotationTests` (« Transcription Apple et ton »), `AITests`, `AppleEnginesIntegrationTests` |
| Transcription enrichie (sons, volume, ton, citations, empreinte) | `RecordingViews` (`TranscriptBlockView` : puces, bandeau de ton, « Citer avec le contexte »), `Features/Inspector/InspectorView` (état de l'empreinte), `Features/Settings/SettingsView` (`TranscriptionSettings`) | `Models/TranscriptAnnotation`, `AI/AnnotationDetectors` (`SoundEventDetector`, `LevelAnnotationDetector`), `AI/SoundEventAggregator` (+ `LevelAnalyzer`), `AI/ToneAnalyzer` (+ `TonePassages`), `Editor/TranscriptTimeline` (+ `TranscriptLink`), `Privacy/TranscriptIntegrity` | `TranscriptAnnotationTests`, `AppleEnginesIntegrationTests` |
| Séparation des locuteurs | `RecordingController` (flux de mesures, attribution à l'arrêt), `RecordingViews` (participants dans le consentement, renommer un locuteur), `SettingsView` (« Distinguer les voix »), `App/DemoAudioImport` | `AI/SpeakerDiarization` (`VoiceFeatureExtractor`, `SpeakerDiarization`, `AgglomerativeClustering`), `AI/AppleSpeechTranscriptionEngine` (`TimedText.sentences` : découpage en phrases), `Recording.speakerNames` | `SpeakerDiarizationTests`, `SpeakerDiarizationIntegrationTests` |
| IA locale (résumé, mots-clés, carte mentale) | `Features/Editor/GenerationBar` (avancement, annulation), `Features/MindMap/MindMapViews`, `Features/Settings/SettingsView` (`IntelligenceSettings`), `Features/Editor/NoteEditorModel` (`aiSource`, `run`) | `AI/AIProtocols` (`NoteAIService`, `AISource`), `AI/FoundationModelsAIService` (par défaut), `AI/SourceGrounding` (`TextChunker`, `SourceVerifier`, `SourceLocator`), `AI/SummaryAssembler`, `AI/LocalExtractiveAIService` (repli), `AI/TextAnalysis`, `Models/MindMap`, `Editor/MindMapLayout` | `FoundationModelsAITests`, `AITests`, `AppleEnginesIntegrationTests` |
| Confidentialité, RGPD | `Features/Settings/SettingsView` (`PrivacySettings`), `Config/Notitia.entitlements`, `Resources/PrivacyInfo.xcprivacy` | `Privacy/AudioVault`, `Privacy/KeyStore`, `Privacy/RetentionPolicy`, `Export/DataExporter`, `Export/MarkdownRenderer`, `Storage/AppPaths` | `PrivacyTests` |
| Compte rendu automatique | `Features/Minutes/MinutesCard` | `Core/CoreWire` (`CoreMeeting.shownMinutes`), `Export/MarkdownRenderer` | `CoreTests`, `CoreNotesTests` |
| Pont avec le cœur Rust | `Core/RustCore`, `App/AppServices` | `Core/` | `CoreTests` |
| Réunions du cœur dans les notes, reprise des anciennes | `App/AppServices` | `Core/MeetingLinker`, `Core/LegacyMeeting` | `CoreNotesTests`, `CoreTests` |
| Actions (comptes rendus et cases à cocher des notes) | `Features/Actions/ActionsView`, `Workspace` (`toggle`, `open(noteID:scrollTo:)`) | `Editor/ActionIndex` | `ActionIndexTests` |
| Demander à Notitia | `Features/Ask/AskModel` (conversations de la session), `Features/Ask/AskViews` | `CoreSession.search`, `Search/QuestionSearch` | `ActionIndexTests` (« Demander à Notitia ») |
| Liste des notes par jour | `Features/NoteList/NoteListView` | `Search/NoteDateSection` | `ActionIndexTests` |
| Prise en main (tutoriel, note « Aide ») | `Features/Welcome/TutorialView` | `Storage/HelpContent`, `Storage/SampleData` (mode démo) | `HelpContentTests` |
| Identité visuelle | `DesignSystem/Theme` (jetons), `DesignSystem/Components`, `Resources/Assets.xcassets` | — | — |
| Captures (Debug) | `App/DebugSnapshots` | — | — |

Pour brancher un nouveau moteur de transcription ou d'IA :
1. ajouter son implémentation dans `AI/` (avec ses tests) ;
2. l'ajouter à `EngineCatalog.transcriptionEngines` / `aiServices` (les Réglages listent ce catalogue et grisent
   les moteurs indisponibles) ;
3. le choisir selon l'`id` dans `EngineCatalog.transcriptionEngine(id:)` / `aiService(id:)`.

## Format de données portable

Le contenu d'une note est un `NoteDocument` sérialisé en **JSON versionné**, stocké dans `Note.contentData` :

```json
{
  "version": 1,
  "blocks": [
    { "id": "…", "kind": "heading1", "text": [{ "text": "Les tons" }] },
    { "id": "…", "kind": "todo", "isChecked": true, "indent": 1,
      "text": [{ "text": "Réviser " }, { "text": "jeudi", "style": { "bold": true, "highlight": "yellow" } }] },
    { "id": "…", "kind": "transcript", "recordingID": "…" },
    { "id": "…", "kind": "mindMap", "mindMap": { "title": "…", "root": { … } } }
  ]
}
```

Les enregistrements (`Recording`) portent aussi des champs JSON hors du document :
`segmentsData` (`[TranscriptSegment]`), `annotationsData` (`[TranscriptAnnotation]`, facultatif) et
`speakerNamesData` (facultatif, par exemple `{"Locuteur 1": "Lucas"}`). Le `speaker` d'un segment est un libellé
neutre (« Locuteur 1 »), scellé dans l'empreinte ; le nom choisi par l'utilisateur ne l'est pas et s'applique à
l'affichage et à l'export. Les annotations :

```json
[
  { "id": "…", "kind": "laughter", "source": "soundAnalysis", "start": 18.2, "end": 19.1, "confidence": 0.86, "isHidden": false },
  { "id": "…", "kind": "tone", "source": "foundationModels", "start": 19.0, "end": 29.4, "confidence": 0.7,
    "label": "désaccord sur le budget", "polarity": -0.8, "isHidden": false }
]
```

`kind` : `laughter`, `applause`, `raisedVoice`, `longSilence`, `tone` (un type inconnu se lit `unknown`).
Les temps sont en secondes depuis le début de l'enregistrement, pauses exclues : la même horloge que les segments.

`integrityHash` vaut `v1:` suivi du SHA-256 (hexadécimal) d'une **représentation canonique** que chaque plateforme
doit reproduire à l'identique (`TranscriptIntegrity.canonical`). Chaque champ s'écrit `<longueur en octets UTF-8>:<valeur>;`,
les temps en millisecondes entières, dans cet ordre : l'en-tête `notitia-transcript-v1`, puis pour chaque segment
définitif non vide `S`, début, fin, locuteur (ou vide), texte, puis pour chaque annotation **observée** (pas le ton),
triée par début, fin et type : `A`, type, source, début, fin. `isHidden`, la confiance et le ton n'entrent pas
dans l'empreinte.

Ce format est **le contrat commun à toutes les plateformes** :
- le texte riche est une liste de fragments (`runs`) et de styles **sémantiques** (`bold`, `color: "blue"`…),
  et non des attributs propres à une plateforme ;
- les positions sont en **unités UTF-16**, comme dans `NSString`, Java/Kotlin et C# ;
- les couleurs sont des **noms** (`NoteColor`), traduits par chaque plateforme en couleur système ;
- un type de bloc inconnu est lu comme un paragraphe : une ancienne version ne casse pas une note récente.

Les futures apps Android, Windows et Linux doivent lire et écrire exactement ce format (et ré-implémenter
`BlockOperations` avec les mêmes tests).

## Persistance

- **SwiftData**, base locale dans le conteneur sandbox : `Application Support/Notitia/Notitia.store`.
- `Folder` est arborescent (`parent` / `children`, cascade). `Note` → `Folder` (nullify), `Tag` (N–N),
  `Recording` (cascade).
- Audio : `Application Support/Notitia/Recordings/<uuid>.naudio`, **chiffré** (voir PRIVACY.md).
- Images : `Application Support/Notitia/Attachments/`.
- `NotitiaStore` centralise les suppressions pour qu'elles touchent **à la fois** la base et les fichiers.

## Éditeur par blocs

- `NoteEditorModel` garde les blocs en mémoire. Chaque modification passe par `BlockOperations`
  (split, merge, indent, convert, move…) puis est enregistrée dans la note avec un délai de 0,5 s.
- **Choix de `NSTextView` plutôt que `TextEditor`.** Le plan prévoyait `TextEditor` (macOS 26) avec
  `NSTextView` en repli. Nous avons pris directement le repli : un éditeur par blocs doit intercepter
  Entrée, Retour arrière, Tab et les flèches *avant* le traitement du texte (`textView(_:doCommandBy:)`),
  ce que `TextEditor` ne permet pas de façon fiable sur macOS.
- `RichTextConverter` traduit `RichText` ↔ `NSAttributedString`. Le style d'origine est porté par un attribut
  privé (`com.notitia.style`) : la relecture ne dépend jamais du rendu (un titre est en gras visuellement
  sans que son texte soit « gras »).
- **Annulation** : une seule pile pour toute la note (`EditHistory`, photos des blocs et du curseur). `commit` et
  `updateText` y enregistrent l'état d'avant ; la frappe continue dans un bloc forme une étape (pause de 1,5 s).
  Les `NSTextView` n'ont plus d'annulation propre (`allowsUndo = false`) ; ⌘Z passe par `EditorUndo` (AppCommands),
  qui transmet la commande au champ de texte s'il s'agit d'un autre champ (titre, recherche). Un enregistrement
  supprimé n'est jamais restauré par ⌘Z.
- **Coller** : plusieurs lignes → `BlockOperations.paste` (`PastedText` : Markdown, retraits, blocs de code).
  Les blocs copiés dans Notitia passent par un type de presse-papiers interne (`BlockPasteboard`, JSON) en plus du
  Markdown ; les images collées ou dupliquées ont leurs propres fichiers (`AppPaths.copyingAttachments`).
- **Sélection de blocs** : `BlockSelection` (ancre, tête) dans `NoteEditorModel` ; pendant la sélection,
  `BlockSelectionResponder` (une `NSView` vide) a le focus clavier et traduit les touches et les commandes
  copier / couper / coller / tout sélectionner en opérations de `BlockOperations` (`delete(ids:)`, `shift(ids:)`…).
- Mise en forme : les menus envoient des actions dans la chaîne des répondeurs (`NSApp.sendAction`),
  reçues par le `BlockTextView` qui a le focus.
- Mesure de hauteur : un `NSLayoutManager` de mesure séparé, et des réponses de taille indépendantes du
  cadre courant. Sinon, boucle de mise en page avec Auto Layout (bogue rencontré et corrigé pendant le développement).

## Transcription et IA

```swift
protocol TranscriptionEngine: Sendable {
    var descriptor: EngineDescriptor { get }   // nom, hors ligne ?, disponible ?
    func transcribe(audio: AsyncStream<AudioChunk>, locale: Locale) -> AsyncThrowingStream<TranscriptSegment, any Error>
}

protocol NoteAIService: Sendable {
    func summarize(_ source: AISource, focus: [String]) async throws -> [Block]
    func keywords(_ source: AISource, limit: Int) async throws -> [String]
    func mindMap(_ source: AISource, focus: [String]) async throws -> MindMapDocument
}
```

protocol AnnotationDetector: Sendable {
    func detect(audio: AsyncStream<AudioChunk>) -> AsyncThrowingStream<TranscriptAnnotation, any Error>
}
```

- `AudioRecorder` capture le micro, écrit un `.m4a` temporaire (chiffré à l'arrêt) et publie des
  `AudioChunk` (échantillons copiés, donc `Sendable`), horodatés par leur position dans le fichier (`time`).
- **Une capture, plusieurs analyses, une seule chronologie.** `RecordingController` envoie chaque bloc au moteur
  de transcription et aux détecteurs d'annotations ; tous horodatent sur `AudioChunk.time`. À l'arrêt :
  fusion des annotations (`mergingOverlaps`), empreinte (`Recording.seal()`), puis ton des passages si activé.

```
AudioRecorder → AudioChunk ─┬─▶ TranscriptionEngine (SpeechAnalyzer ou démo) ─▶ segments
                            ├─▶ SoundEventDetector (SoundAnalysis) ──────────▶ rires, applaudissements, cris
                            ├─▶ LevelAnnotationDetector (niveau) ────────────▶ silences, volume élevé
                            └─▶ VoiceFeatureCollector (MFCC, hauteur) ───────▶ mesures en mémoire
   à l'arrêt : locuteurs (SpeakerDiarization), empreinte SHA-256, puis ToneAnalyzer (texte) ─▶ ton des passages
```

- Implémentations :
  - `AppleSpeechTranscriptionEngine` : **SpeechAnalyzer + SpeechTranscriber**, sur l'appareil. Résultats provisoires
    puis définitifs (`SpeechResultTracker`, pur et testé), conversion vers le format du modèle (16 kHz Int16 sur
    ce Mac), tags de la note passés comme `contextualStrings`. Moteur par défaut.
    SpeechTranscriber ne coupe qu'aux longues pauses : chaque résultat définitif est découpé en **phrases** avec
    l'horodatage de ses mots (`TimedText.sentences`), pour que chaque phrase ait son instant et son locuteur.
  - `DemoTranscriptionEngine` rejoue un script au rythme de l'audio, pour essayer l'app sans parler.
  - **Séparation des locuteurs** (aucune API Apple ne la fournit) : `VoiceFeatureExtractor` mesure chaque trame de
    25 ms (MFCC 1 à 12 et hauteur par autocorrélation, avec Accelerate) et cumule par blocs de 0,25 s, en mémoire.
    À l'arrêt, `SpeakerDiarization.label` fait la moyenne par phrase, normalise chaque mesure par sa dispersion à
    l'intérieur des phrases (le gain du micro n'intervient pas), puis regroupe les phrases (`AgglomerativeClustering` :
    liaison moyenne, arrêt au seuil 1,5 ou au nombre de participants indiqué ; les groupes de moins de 5 % de la
    parole sont rattachés au plus proche). Une seule voix : pas de locuteur. Réglé sur les trois voix de la réunion
    de test (100 % des phrases bien attribuées) ; à vérifier sur de vraies réunions.
  - `SoundEventDetector` : classifieur intégré (`SNClassifierIdentifier.version1`, fenêtres de 1,5 s), puis
    `SoundEventAggregator` (seuils, hystérésis, fusion). `LevelAnnotationDetector` : `LevelAnalyzer`, pur.
  - `ToneAnalyzer` : passages de quelques phrases (`TonePassages`) ; Foundation Models (`@Generable` : catégorie +
    sujet, le libellé est construit par Notitia) si disponible, sinon `NLTagger` (polarité, seuil 0,6).
  - `FoundationModelsAIService` (moteur de synthèse par défaut) : **reformule** résumés, mots-clés et cartes
    mentales. La source est découpée (`TextChunker`, taille tirée de `SystemLanguageModel.contextSize`), chaque
    morceau passe dans une session distincte avec une sortie `@Generable`, et chaque élément doit citer sa phrase.
    `SourceVerifier` écarte les citations introuvables ; `SourceLocator` relie la phrase à l'instant de
    l'enregistrement (repère `[mm:ss]` cliquable) ; `SummaryAssembler` produit les mêmes blocs que le moteur
    extractif. Repli automatique sur `LocalExtractiveAIService` si Apple Intelligence est indisponible ou
    n'aboutit pas. Piège rencontré : un type `@Generable` réutilisé par plusieurs listes faisait recopier au
    modèle la référence du schéma (`#/$defs/…`) au lieu de la citation ; d'où une liste unique avec une catégorie,
    et la citation demandée avant la reformulation.
  - `LocalExtractiveAIService` produit de vrais résultats hors ligne : sélection des phrases par fréquence des
    termes, repérage des décisions, actions et questions, entités nommées et dates (NaturalLanguage,
    NSDataDetector).
- Les résultats IA sont toujours des **blocs éditables** ; les annotations sont marquées « automatique » et
  masquables, la transcription d'origine reste en lecture seule.

## Ce qui vient de l'ancienne application (Flutter)

Seuls des **concepts** ont été repris, pas de code : la taxonomie des nœuds de carte mentale et la règle
« chaque nœud cite son passage source », la structure du résumé riche, les paramètres Deepgram.
NFC, réunions LAN, mascotte, abonnement et authentification Supabase ont été abandonnés pour cette version.
