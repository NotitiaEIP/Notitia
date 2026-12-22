# ADR 0004 : le pont entre le cœur et les apps parle JSON

| | |
| --- | --- |
| Statut | Proposée le 17 novembre 2026, acceptée à la fusion de sa PR |
| Modifiée | Le 19 novembre 2026 par T-58 (#189) : l'enregistreur, le son et la clé passent par le pont |
| Modifiée | Le 25 novembre 2026 par T-59 (#190) : les moteurs de l'app traversent en JSON, `transcribed` part |
| Modifiée | Le 27 novembre 2026 par T-103 (#276) : une troisième sorte de demande, les réglages (ADR 0016) |
| Modifiée | Le 27 novembre 2026 par T-84 (#249) : une quatrième sorte de demande, le tableau des actions (ADR 0017) |
| Modifiée | Le 4 décembre 2026 par T-124 (#328) : les trames du lien passent en octets, un second objet `BridgeConnection`, la règle 5 change, deux fixtures de plus (ADR 0020) |
| Modifiée | Le 14 décembre 2026 par T-125 (#329) : le rangement, les textes retapés et l'événement `organisation` (ADR 0020, règle 39) |
| Modifiée | Le 14 décembre 2026 par US-101 (#54) : l'envoi par fichier, trois fonctions qui rendent une connexion, et `file.json` (ADR 0020, règle 40) |
| Modifiée | Le 15 décembre 2026 par US-104 (#403) : la demande `syncByHand` et son champ sur chaque appareil de `devices` (ADR 0020, règle 41) |
| Modifiée | Le 15 décembre 2026 par T-158 (#406) : les demandes `search` et `stopSearch`, les événements `found` et `answer`, et `search.json` (ADR 0023, décision 22) |
| Modifiée | Le 17 décembre 2026 par T-162 (#416) : l'événement `people` et `people.json` (ADR 0024, décisions 8 et 10) |
| Modifiée | Le 21 décembre 2026 par T-165 (#419) : l'événement `conflicts` dit des lignes nommées par le cœur, et `people` ce qui change (ADR 0020, règle 38 ; ADR 0024, décisions 8 et 13) |
| Modifiée | Le 18 décembre 2026 par T-163 (#417) : `setDue` porte le jour de l'app, et `board` ce qui sonne et les jours permis (ADR 0017, point 8) |
| Modifiée | Le 18 décembre 2026 par T-170 (#427) : `arrived` sur `changed`, l'événement `unopened`, la demande `opened` et `unopened.json` (ADR 0020, règle 42) |
| Modifiée | Le 18 décembre 2026 par T-164 (#418) : `stages` sur `listed`, `stage` sur `changed`, l'événement `stages` et `stages.json` (ADR 0025) |
| Modifiée | Le 22 décembre 2026 par T-87 (#252) : la demande `eraseAudio` et `audio.json` ([ADR 0015](0015-audio-30-jours.md), point 14) |
| Proposée par | Clément |
| Relue par | Alexandre pour le cœur, Lucas pour l'iPhone |
| Tâche d'origine | T-57 (#188) |

## Contexte

Le cœur Rust tient les réunions (ADR 0002) et leur enregistrement (ADR 0006). Chaque app doit lui demander une modification ou une commande, et suivre ce qu'il change.

Avec UniFFI, un type qui traverse le pont s'écrit en Rust, se génère en Kotlin et en Swift, puis se recopie à la main dans `RustCore.kt` et `RustCore.swift`. Ce Swift ne se compile que dans la CI, faute de Mac dans l'équipe du cœur. Plus le pont est large, plus on écrit de Swift à l'aveugle.

## Décision

Le pont se réduit à cinq fonctions, un écouteur et, pour le lien entre appareils, cinq fonctions de plus et un second objet. Ce qui traverse est du texte JSON, sauf le son, la clé de l'app et les trames du lien, en octets.

```kotlin
interface NotitiaCore {
    fun open(directory: String, key: ByteArray?, listener: CoreListener): CoreFailure?   // null : ouvert
    fun meeting(id: String): CoreReply                                                  // la réunion entière, lignes comprises
    fun apply(request: String): CoreFailure?                                            // une modification ou une commande
    fun hear(track: Int, pcm: ByteArray)                                                // le son du micro
    fun sound(id: String, fromMs: Long, lengthMs: Long): CoreSound                      // le son d'une réunion
}
fun interface CoreListener { fun onEvent(event: String) }                               // un événement

// Le lien entre appareils (ADR 0020, règle 35) : des fonctions bloquantes et des valeurs simples, un échec rendu comme une valeur
fun invite(name: String, address: String): String?     // ce que le QR montre
fun scanned(text: String): String?                      // l'adresse où se connecter
fun dial(key: String): CoreConnection?                  // null : pas une clé, ou le cœur n'est pas ouvert
fun join(text: String, name: String): CoreConnection?   // null : pas un QR, ou le cœur n'est pas ouvert
fun answer(): CoreConnection?                           // null : le cœur n'est pas ouvert
// L'envoi par fichier (ADR 0020, règle 40) : la même connexion, un fichier à la place du socket
fun drawCode(): String?                                 // le code d'un fichier, K7Q2M-XR9PD ; null : pas de hasard
fun exportFile(meeting: String, code: String): CoreConnection?   // null : pas un identifiant ni un code, ou le cœur n'est pas ouvert
fun importFile(code: String): CoreConnection?           // null : pas un code, ou le cœur n'est pas ouvert
interface CoreConnection { fun receive(bytes: ByteArray): CoreTurn; fun closed(): CoreTurn }
class CoreTurn(val send: ByteArray, val more: Boolean, val end: String?)
```

1. **Une demande entre, un événement ressort.** `apply` ne rend rien d'autre qu'un refus de lire : ce qui a changé, et un fichier qui n'a pas pu être écrit, arrivent par l'écouteur. L'app ne garde aucune copie qu'elle modifierait elle-même.
2. **Le JSON est celui des types du cœur**, `Request` (`Change`, `Command`, `Choice` et `Ask`) et `Event` dans `core/src/`, sans type intermédiaire. Une réunion y a la forme du fichier `.notitia` version 2 (ADR 0003). L'app Tauri prendra ces mêmes types sans passer par UniFFI.
3. **Les exemples font foi.** `core/tests/fixtures/bridge/changes.json`, `events.json`, `recorder.json`, `engines.json`, `settings.json`, `board.json`, `devices.json` (l'oubli d'un appareil, l'adresse où il a été joint et l'événement `devices`), `conflicts.json` (les lignes nommées par le cœur et leur fermeture précise, relu par Rust, Kotlin et l'ordinateur), `unopened.json` (les réunions arrivées que l'utilisateur n'a pas ouvertes, et la demande qui en ouvre une), `organisation.json` (chaque rangement, chaque texte retapé et l'événement `organisation`, relu par Rust et par l'ordinateur), `people.json` (l'événement `people`, entier avec et sans personne puis ce qui change, relu par Rust, Kotlin et l'ordinateur), `stages.json` (chaque état d'une réunion et la table vide, relu par Rust, Kotlin et l'ordinateur), `connection.json` (les trois fins d'une connexion, et celles d'un appairage, qui le disent) et `file.json` (les fins d'un fichier écrit ou lu, relu aussi par l'ordinateur) portent un exemple de chaque sorte. Les tests Rust et les tests Kotlin (`BridgeContractTest`) lisent les mêmes fichiers : un champ renommé d'un seul côté casse un test. `RustCoreTest` et `RustRecordingTest` font passer une réunion inventée par le vrai cœur, compilé pour la machine qui lance les tests, de son premier son à sa suppression : le pont d'Android est prouvé à chaque PR, sans téléphone.
4. **L'événement arrive avant l'écriture**, sur le fil qui a demandé la modification, ou sur le fil de l'enregistreur pour ses états et pour la réunion qu'il crée puis prolonge. Le cœur dit les événements des réunions un à un. L'écouteur peut relire une réunion. Il ne demande jamais rien au cœur, qui s'attendrait lui-même, et il ne lève jamais d'erreur.
5. **Un appel à la fois, sauf `hear` et chaque connexion sur son fil.** L'app envoie ses appels dans l'ordre, sur un seul fil d'exécution hors de l'écran (`CoreSession`). Deux exceptions : `hear`, que le micro appelle depuis son propre fil sans jamais attendre une écriture, et chaque `BridgeConnection`, qui vit sur le fil de son socket, un appel à la fois. Une connexion vivante tient la session du cœur, donc le verrou du dossier : rouvrir le cœur pendant ce temps donne `Busy`, et l'app ferme ses connexions avant de rouvrir.
6. **Une erreur ne porte aucun texte de réunion** : `NotFound` (pas de réunion, ou pas d'audio), `Unreadable`, `Invalid` (le texte n'est pas une demande, ou la clé ne fait pas 32 octets), et `Broken` côté app pour une panne du pont lui-même.
7. **Le son, la clé et les trames du lien traversent en octets.** Le son du micro arrive par `hear`, en 16 bits petit-boutiste à 16 kHz. Celui d'une réunion repart par `sound`, dans la même forme, une minute au plus par appel. La clé de l'app traverse une seule fois, à `open`, puis l'app l'efface (ADR 0007). Un tour de connexion est un enregistrement `ConnectionTurn { send, more, end }` : `send` en octets, `end` en JSON (la fin de la synchro, ADR 0020, règle 34). Une panique du cœur finit la connexion dans le même appel, avec `end` égal à `{"type":"refused","why":"broken"}`, et lâche la session.

| Modification (`type`) | Champs |
| --- | --- |
| `edit` | `meeting`, `edit` : `rename` (`title`), `setDone` (`action`, `done`), `setOwner` (`action`, `owner`), `setDue` (`action`, `due`, `today` : le jour de l'app, d'où le cœur compte le dernier jour permis), `setReminder` (`action`, `on`), `retypeSummary` (`text`), `retypeDecisions` (`decisions`), `retypeLine` (`atMs`, `text`) : sans son texte, une valeur retapée revient à celle du cœur (ADR 0020, règle 39) |
| `delete` | `meetings` : des identifiants |
| `rewrite` | `meeting` : un compte rendu en échec, ou jamais écrit par une ancienne app, de nouveau dû (ADR 0013) |
| `lend` | `meetings` : des réunions d'exemple, jamais écrites |
| `tidy` | aucun : l'audio qui dépasse ce que l'utilisateur garde est effacé (ADR 0015 et 0016) |
| `eraseAudio` | `meeting` : l'utilisateur efface maintenant l'audio de cette réunion, sans attendre les jours gardés. Son texte reste. Sans effet sur la réunion en cours d'enregistrement (ADR 0015, point 14) |
| `forgetDevice` | `key` : l'appareil relié qu'on oublie, refusé ensuite partout (ADR 0020) |
| `dismissConflicts` | `meeting`, et `conflicts` facultatif (`what`, `kept`, `lost` de chacun) : l'utilisateur a lu les conflits affichés de cette réunion, retirés à l'identique sur cet appareil seulement. Un conflit noté depuis reste ; sans `conflicts`, tous partent (ADR 0020, règle 34) |
| `reached` | `key`, `address` : où l'app a joint cet appareil relié par une synchro, `ip:port`, retenu sur cet appareil seulement et redit par `devices` (ADR 0020, règles 34 et 37) |
| `opened` | `meeting` : l'utilisateur a ouvert cette réunion, qui n'est plus dite non ouverte sur cet appareil. Une réunion qui n'est pas arrivée, ou déjà ouverte, ne change rien (ADR 0020, règle 42) |
| `syncByHand` | `key`, `on` : l'utilisateur coupe la synchro automatique avec cet appareil relié, ou la réactive. Retenu sur cet appareil-ci seulement et redit avec lui par `devices`. Une clé qui n'est pas reliée ne change rien (ADR 0020, règle 41) |

| Réglage (`type`) | Champs |
| --- | --- |
| `settings` | `keepAudio` : `untilHeard`, `day`, `week` ou `month`. Un champ absent ne change rien (ADR 0016) |

| Rangement (`type`) | Champs |
| --- | --- |
| `organise` | `change` : `pin` (`meeting`, `on`), `moveToFolder` (`meeting`, `folder` facultatif), `tags` (`meeting`, `tags`), `trash` et `restore` (`meetings`), `purge` (`meetings` facultatif : supprime pour de bon ce qui est à la corbeille, toute la corbeille sans liste), `createFolder` (`name`), `renameFolder` (`folder`, `name`), `deleteFolder` (`folder`). Un refus (`invalid`, `locked`, `failed`) est rendu par `Session::organise`, que l'ordinateur appelle ; par le pont, il ne change rien (ADR 0020, règle 39) |

| Question (`type`) | Champs |
| --- | --- |
| `board` | `today` : le jour de l'app, obligatoire. `lingering` : les actions qu'on vient de cocher, qui gardent leur place. Elle ne change rien, et l'événement `board` y répond (ADR 0017) |

| Commande (`type`) | Champs |
| --- | --- |
| `start` | `tracks` (1 sur un téléphone, 2 sur un ordinateur, jamais plus), `offsetMinutes` : l'avance du fuseau de l'appareil sur UTC |
| `pause`, `resume`, `stop`, `dismiss` | aucun |
| `cut` | `problem` : `denied`, `busy` ou `unavailable` |

| Événement (`type`) | Champs |
| --- | --- |
| `listed` | `meetings` : toutes les réunions, la plus récente d'abord, sans leurs lignes. `stages` : l'état de chaque réunion qui n'est pas prête (ADR 0025) |
| `changed` | `meeting` : une réunion modifiée ou nouvelle, sans ses lignes. `at` : son rang dans la liste, que l'app n'a donc pas à trier. `arrived`, une seule fois, quand elle arrive nouvelle d'ailleurs : `{"type":"link","key":"<clé>"}` d'un appareil relié, `{"type":"file"}` d'un fichier lu, absent sinon (ADR 0020, règle 42). `stage` : son état, absent quand elle est prête (ADR 0025) |
| `removed` | `meetings` : des identifiants |
| `unsaved` | `meetings` : les réunions dont le fichier est en retard, vide quand tout est écrit |
| `recorder` | `state` et ses champs (ADR 0006). Il nomme la réunion avant que `changed` ne la montre |
| `engines` | `speech`, `text`, `embedding` : les moteurs que le cœur connaît, le choisi d'abord (ADR 0010) |
| `settings` | `keepAudio` : tous les réglages, dits juste après `listed`, puis à chaque changement (ADR 0016) |
| `board` | `today`, `toComplete`, `groups`, `done`, `open`, `late`, `people`, `lateByMeeting`, `reminders`, `dueFrom`, `dueUntil` : le tableau des actions de ce jour, par référence. Dit à celui qui a demandé, jamais de lui-même (ADR 0017) |
| `devices` | `devices` : les appareils reliés (`key`, `device`, `name`, `syncedAt` dès leur première synchro avec celui-ci, et `address` dès que l'app l'a dit par `reached`), sans celui-ci, avec `syncByHand: true` pour ceux que l'utilisateur synchronise à la main. Dit après `settings` au lancement puis à chaque changement, liste vide quand « Mes appareils » est absent ou verrouillé (ADR 0020) |
| `conflicts` | `meetings` : pour chaque réunion dont un autre appareil a écrit aussi des valeurs, jusqu'à ce que l'utilisateur les lise, ses `lines`. Chacune dit son `subject` (`of`, et `text` pour une action), `kept` et `lost` (`is` : `here`, `linked` avec `name`, ou `another`), absents quand les deux versions portent le même identifiant, et `shown`, les conflits qu'elle couvre (`what`, `kept`, `lost`), à renvoyer pour la fermer. Dit après `devices` au lancement, puis chaque fois que les lignes changent (ADR 0020, règles 34 et 38) |
| `unopened` | `meetings` : les réunions arrivées d'un autre appareil ou d'un fichier que l'utilisateur n'a pas encore ouvertes ici. Dit après `conflicts` au lancement, après le `changed` qui en apporte une et après chaque `opened` (ADR 0020, règle 42) |
| `organisation` | `folders` (`id`, `name`, par nom), `meetings` (par identifiant : `pinned`, `folder` s'il existe encore, `tags`, `trashedAt`, les réunions sans rangement omises), `writable` : faux sans clé ou sur un fichier illisible. Dit au lancement puis à chaque changement ; le téléphone l'ignore (ADR 0020, règle 39) |
| `stages` | `meetings` : l'état de chaque réunion qui n'est pas prête, la table entière. Dit seulement quand les moteurs de l'appareil changent et que la table diffère de la dernière dite, avant `engines` (ADR 0025) |
| `people` | `whole` quand la table est entière, `colours` (chaque orthographe et le rang de sa personne, de 0 à 8, seulement s'il change), `meetings` (par identifiant, les personnes de chaque réunion dont la liste a changé : `name`, `colour`, et `otherSpellings` s'il en existe), `gone` (les réunions qui sortent de la table). Entier avant `listed` au lancement, puis ce qui change, avant un `listed` ou un `changed` qui le change, après un `removed`, et une fois à la fin d'une synchronisation (ADR 0024) |

Ajouter une demande : une variante dans `Change` ou `Command`, ou un champ de `Choice` pour un réglage, une classe ou un champ `@Serializable` dans `CoreWire.kt`, une ligne dans `changes.json`, `recorder.json`, `settings.json` ou `board.json`. `RustCore.kt` et `RustCore.swift` ne changent pas.

## Options écartées

| Option | Pourquoi pas |
| --- | --- |
| Un type UniFFI par modification et par événement | Chaque ajout se recopie dans les deux `RustCore`, dont un écrit sans compilateur |
| Une fonction par commande de l'enregistreur | Même chose, pour six commandes |
| Laisser l'état des réunions en Kotlin, le cœur ne faisant que lire et écrire | L'enregistreur du cœur devrait repasser par Kotlin pour garder une réunion, et l'app Tauri n'a pas de Kotlin |
| Renvoyer toute la liste à chaque modification | 300 réunions à réécrire en texte pour une case cochée |
| Un format binaire sur le pont | Plus rapide, mais illisible en cas de panne, et l'interface web de Tauri lit du JSON |
| Le son ou la clé en texte (base64) | Un tiers de plus à chaque lecture du micro, et une clé dans une chaîne qu'aucune app ne sait effacer |

## Conséquences

**Ce qu'on gagne.** Le Swift écrit à la main tient en une centaine de lignes et ne bouge plus. Les cinq systèmes parlent au cœur avec les mêmes messages.

**Ce qu'on paie.** Le compilateur ne vérifie plus les noms des champs entre Rust et Kotlin : ce sont les tests de contrat qui le font. Chaque message est encodé d'un côté et décodé de l'autre : c'est pour cela qu'une réunion voyage sans ses lignes, lues seulement quand on ouvre sa transcription.

**Ce qui reste ouvert.** Sur iPhone, la seule preuve est l'auto-vérification du pont sur le simulateur de la CI (`CoreSelfCheck`), qui entend et relit une seconde inventée : un vrai iPhone reste à faire.
