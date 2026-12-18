# ADR 0025 : le cœur dit où en est chaque réunion

| | |
| --- | --- |
| Statut | Proposée le 18 décembre 2026, acceptée à la fusion de sa PR |
| Proposée par | Clément |
| Relue par | Alexandre pour le cœur |
| Tâche d'origine | T-164 (#418), troisième des cinq tâches de T-61 (#192) |

## Contexte

Avant cette décision, l'état d'une réunion (en cours de transcription, en attente d'un modèle, compte rendu à venir, en échec, prêt) se calculait dans deux apps, chacune à sa façon :

- **Le téléphone**, en Kotlin :
  - `Meeting.status` et `minutesNotice` déduisaient l'état de la réunion et des moteurs (`Abilities`) ;
  - `everyPassageFailed` relisait les lignes à l'ouverture du compte rendu ;
  - `TranscriptionPace` mesurait le temps restant sur l'horloge de l'app.
- **L'ordinateur**, en TypeScript, avec `owedMinutes`, `unfinished` et `transcribedMs < durationMs`, sans temps restant ni « rien entendu ».

Les deux copies se trompaient sur un point. Seul l'appareil qui a enregistré une réunion l'entend et écrit son compte rendu (ADR 0020, règle 15). Pourtant, la copie d'une réunion du téléphone affichait sur l'ordinateur « Transcription 40 % », « En attente d'un modèle » ou « Le compte rendu s'écrit sur cet ordinateur », alors que rien ne la ferait avancer ici. Le cœur est le seul à tenir ensemble ce qu'il faut savoir :
- la réunion ;
- l'appareil qui l'a enregistrée ;
- les moteurs de cet appareil ;
- le rythme auquel il l'entend.

## Décision

| # | Sujet | Décision |
| --- | --- | --- |
| 1 | Un seul calcul | `core/src/stage.rs`. Le cœur rend un état, jamais une phrase : les mots et la couleur sont ceux de chaque app |
| 2 | Les neuf états | Voir le tableau ci-dessous. `ready` n'est jamais écrit : une réunion absente d'une table est prête |
| 3 | Les moteurs | `Able { hear, write }` lit le catalogue avec le même prédicat que le traitement (`speech()` et `text()`). Avant la première offre de l'app, le cœur ne sait rien : une réunion due est dite en cours. Le premier `retell` de la session, qui vient avant toute offre et porte un catalogue vide, ne change aucun état : un drapeau `offered`, posé par `Session::offer`, l'en empêche. Dans le cas courant, où l'appareil a un modèle, la liste ne change donc pas à l'écran au lancement. Sans modèle, la première offre la passe en attente, sous l'écran de démarrage |
| 4 | `elsewhere` | Une réunion due dont `recordedOn` désigne un autre appareil est `elsewhere`, avec cet appareil (`device`) et ce qu'il reste (`owes` : `transcript` ou `minutes`). L'app nomme l'appareil grâce à `devices`, et dit « un autre appareil » s'il n'est plus relié. Un compte rendu redemandé ici pour une réunion du téléphone est aussi `elsewhere` : c'est le téléphone qui l'écrira, après la synchro. Une réunion d'exemple n'a pas de `recordedOn` : elle suit les moteurs d'ici |
| 5 | Rien entendu | `nothingHeard` : un compte rendu écrit vide, alors que la réunion a des lignes et qu'aucune ne dit rien (`line.said()`), car chaque passage a échoué. C'est la règle de `everyPassageFailed`. Une réunion sans aucune ligne est une réunion silencieuse : elle est prête. Les lignes retapées sur l'ordinateur ne comptent pas, car la phrase parle de ce que le moteur a entendu |
| 6 | Le drapeau `unheard` | Le cœur ne garde pas les lignes en mémoire. `Transcript::Written` porte donc `unheard`, calculé quand les lignes quittent la mémoire (`written()`) et au chargement d'un fichier, avant que ses lignes soient retirées. Les lignes ne changent qu'en mémoire (`Heard`, la réception, `reconcile`) : le drapeau ne peut pas vieillir. L'index privé le garde (`Kept.unheard`, `index::VERSION` 2). Le format `.notitia` ne change pas |
| 7 | Le temps restant | `Hearing` porte `heardMs`, borné à `durationMs`, et `leftMs` une fois le rythme vu. Le rythme se mesure depuis le dernier moment où la réunion était immobile, avant qu'elle bouge : `left = (durée − entendu) × temps écoulé / part entendue depuis`. Le calcul se fait en `u128` et n'est jamais négatif. À chaque changement, toute autre réunion entendue qui n'a pas encore bougé est revue immobile : le temps passé à attendre son tour derrière une autre réunion ne compte pas. Seule une réunion `hearing` garde une marque. Une réunion qui a attendu un modèle, ou qu'on entend de nouveau depuis le début, repart d'une marque neuve. Rien n'est stocké : le rythme d'un lancement ne dit rien du suivant |
| 8 | L'horloge | `Library::open` lit `std::time::Instant` une seule fois, à côté de l'heure murale, et le cœur reçoit le temps écoulé depuis (`Elapsed`). Les tests donnent leur horloge. C'est l'horloge de `TimeSource.Monotonic` en Kotlin : elle ne recule jamais, et ne compte pas la veille, où rien n'est transcrit non plus. `clippy.toml` interdit aussi `Instant::elapsed` et `SystemTime::elapsed`, qui relisent une horloge sans la nommer (ADR 0009) |
| 9 | Le transport | `listed` porte `stages`, la table des réunions qui ne sont pas prêtes. `changed` porte `stage`, omis quand la réunion est prête. L'état voyage donc dans l'événement de la réunion qu'il décrit, jamais après elle. Un nouvel événement, `stages`, porte la table entière. Il n'est dit que lorsque les moteurs changent (une offre, un modèle refusé), et seulement si la table diffère de la dernière dite. Aucun état ne bouge sans que sa réunion change, sauf par les moteurs. Le rythme, lui, n'avance qu'au `changed` de la réunion entendue |
| 10 | L'ordre | Les états sont tenus sous un verrou `stages`, pris après `behind`, après `meetings` ou seul. L'état d'un `changed` ou d'un `listed` se calcule dans `changing()`, sous `behind`. `Library::able` prend `behind` lui aussi : une offre qui croise une fenêtre entendue ne laisse jamais un état calculé avec l'ancien catalogue après celui calculé avec le nouveau. La session appelle `able` avant de dire `engines` : un écouteur qui panique sur `engines` laisse les états justes |
| 11 | Le pont | `events.json` porte `stages` et `stage`. `stages.json` porte chaque état et la table vide. Les deux sont relus par les tests Rust, Kotlin (`BridgeContractTest`) et TypeScript (`wire.test.ts`) |
| 12 | Le téléphone | `MeetingStage`, une interface scellée dont le sous-type `Owed` désigne les états où la réunion n'est pas finie (le fichier qui part, la feuille d'envoi). `Meeting.stage`, hors du JSON de la réunion, est posé par `CoreSession` dans la même mise à jour que la liste : une carte n'a jamais un état sans sa réunion. `MeetingStatus`, `TranscriptionPace`, `minutesNotice`, `everyPassageFailed`, `Abilities` et la lecture des lignes du compte rendu partent. Des moteurs, l'app ne lit plus que `canAsk` : une question peut-elle avoir une réponse. La coque SwiftUI de l'iPhone lit aussi l'état (`MeetingProgress`, qui gagne `Waiting` pour l'attente d'un modèle et pour une copie due ailleurs) : elle disait « Transcription en cours » à leur place. Sur la carte, `failed`, `neverWritten` et `nothingHeard` s'affichent comme une réunion prête, sans badge (`DESIGN.md`). Seules les réunions dues ont une ligne |
| 13 | L'ordinateur | `state.stages`, mis à jour dans la même réduction que l'événement. `owed(stage)` classe chaque état dans un `switch` exhaustif : un état ajouté oblige chaque app à le classer. La ligne sous le titre suit l'état, l'enregistrement en cours gardant la priorité. Les avis du compte rendu se lisent dans l'état |
| 14 | La barre | Sur l'ordinateur comme sur la carte du téléphone, la part entendue glisse vers sa nouvelle valeur en 600 ms, avec la sortie douce de `DESIGN.md`, au lieu de sauter à chaque fenêtre de 30 s. Une lumière parcourt la partie remplie en 1,4 s, puis se repose 1 s : c'est la lumière de la recherche (`DESIGN.md`, « Chargement »), et elle veut dire « ça avance ». Une réunion qui attend un modèle, ou qui est sur l'autre appareil, n'a ni barre ni lumière, seulement ses mots, immobiles. Les chiffres sont tabulaires. « Réduire les animations » retire le glissement et la lumière |

Les neuf états :

| Type JSON | Quand | Données |
| --- | --- | --- |
| `hearing` | `transcribedMs` présent, la réunion enregistrée ici, un moteur de voix | `heardMs`, et `leftMs` une fois le rythme vu |
| `waitingToHear` | même chose, mais sans moteur de voix | — |
| `writing` | transcription entière, compte rendu `writing`, la réunion enregistrée ici, un moteur de texte | — |
| `waitingToWrite` | même chose, mais sans moteur de texte | — |
| `elsewhere` | la transcription ou le compte rendu reste dû, et `recordedOn` désigne un autre appareil | `device`, `owes` |
| `failed` | compte rendu `failed` | — |
| `neverWritten` | compte rendu `unavailable` | — |
| `nothingHeard` | compte rendu écrit vide, et chaque passage a échoué (point 5) | — |
| `ready` | tout le reste | jamais écrit |

**Sur l'ordinateur, la barre court au pied de la ligne de la liste**, sur 3 px, dans ses marges, comme la barre de chargement sous la barre d'adresse de Safari. Elle ne prend aucune place : la ligne garde sa hauteur. La liste reconstruit toutes ses lignes à chaque changement, donc au moins toutes les 30 s pendant une transcription. Une transition CSS sur un élément neuf ne jouerait jamais, et une animation repartirait de zéro. Il y a donc deux parades :
- le module garde la dernière part montrée de chaque réunion, et une ligne reconstruite glisse de celle-ci vers la nouvelle ;
- la lumière suit une horloge commune à toute la liste : un `animation-delay` négatif la reprend là où elle en était.

## Options écartées

| Option | Pourquoi non |
| --- | --- |
| Chaque app calcule l'état, comme jusqu'ici | Deux règles, et toutes deux fausses pour la copie d'une réunion enregistrée ailleurs, que seul le cœur sait reconnaître |
| L'heure donnée par l'app, par un rappel UniFFI | Le rythme se mesure quand le traitement finit une fenêtre, sur son propre fil, où aucune demande de l'app n'arrive. Un rappel aurait changé `NotitiaCore`, `RustCore.kt`, `RustCore.swift` et l'hôte de l'ordinateur, contre l'ADR 0004 |
| La table entière à chaque changement | Une première synchro la redirait pour chaque réunion reçue, comme `people` avant T-167 (#421) : un coût au carré du nombre de réunions |
| L'état dans le JSON de la réunion | La réunion est une donnée stockée et synchronisée. L'état dépend de cet appareil, de ses moteurs et de son horloge |
| Lire les lignes des fichiers au lancement pour `nothingHeard` | Un lancement lirait chaque compte rendu écrit vide. Le drapeau de l'index coûte un booléen par réunion |
| Un état `nothingHeard` qui compte les lignes retapées | La phrase parle de ce que le moteur a entendu. Le Kotlin ne les lisait pas non plus |
| La vague de Material 3 Expressive pour la barre | Elle ferait Android sur l'ordinateur, sobre comme un Mac |
| Une barre à rayures qui défilent | Trop bruyante pour une attente de plusieurs minutes |
| Une barre ou une lumière pour l'attente d'un modèle | Le mouvement dirait que ça avance, ce qui est faux |

**Les écarts avec le Kotlin et le TypeScript remplacés**, voulus :
- La copie d'une réunion enregistrée ailleurs dit « En cours sur Pixel 10 » au lieu d'un pourcentage ou d'une attente qui ne finira pas ici.
- Le lancement ne montre plus d'éclair « En attente d'un modèle » : le Kotlin partait de `Abilities.None` jusqu'à la première offre.
- L'ordinateur dit maintenant le temps restant et « Rien n'a pu être transcrit ».
- « Transcrit jusqu'à… », dans le détail de l'ordinateur, lit toujours `transcribedMs` : c'est une donnée de la réunion, vraie aussi pendant l'attente d'un modèle.

## Conséquences

- **Règle produit 1** : un état ne porte aucun texte de réunion, seulement des durées et l'identifiant d'un appareil.
- **Le premier lancement après la mise à jour reconstruit l'index**, à partir des fichiers : environ 67 ms au lieu de 6,5 ms pour 300 réunions sur l'ordinateur (`cargo run --release --example opening`). Il le fait une seule fois.
- Le téléphone ne relit plus les lignes d'une réunion à l'ouverture de son compte rendu pour savoir si chaque passage a échoué : seul l'onglet de la transcription les lit.

## La mesure

`cargo run --release --example stages` prête à une session des réunions toutes dues, soit le plus grand nombre d'états qu'une table puisse porter. On mesure trois choses :
- la liste et sa table ;
- trente offres qui font basculer chaque état, de « en cours » à « en attente » et retour ;
- trente renommages d'une réunion.

Le 18 décembre 2026, sur l'ordinateur :

| | 300 réunions (une année) | 3 000 réunions |
| --- | --- | --- |
| Prêtées et listées | 1,5 ms, table de 12 Ko | 10,2 ms, table de 129 Ko |
| Une offre qui déplace chaque état (médiane) | 0,10 ms, table de 12 Ko | 1,02 ms, table de 123 Ko |
| Un changement | moins de 0,01 ms en médiane, 401 octets, aucune table | moins de 0,01 ms en médiane, 401 octets, aucune table |

Un changement ne coûte jamais la table, et une offre ne la dit que si elle bouge. La mesure sur le Pixel reste à faire.

## Ce qui reste ouvert

- **Une réunion que le traitement met de côté** jusqu'au prochain lancement (`aside`), ou dont le moteur a dit « indisponible », reste `hearing`, et son temps restant se fige. Pour le dire, il faudrait que le fil du traitement publie son état.
- **`nothingHeard` n'offre pas encore « Transcrire à nouveau »** (`Rehear`).
- **L'app Mac** (`macos/`) garde ses propres règles tant qu'elle ne lit pas le cœur.
