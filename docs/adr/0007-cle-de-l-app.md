# ADR 0007 : la clé de l'app, gardée par le téléphone

| | |
| --- | --- |
| Statut | Proposée le 19 novembre 2026, acceptée à la fusion de sa PR. Point 6 remplacé en partie par l'[ADR 0014](0014-reunions-scellees.md) le 26 novembre 2026 : les réunions sont scellées depuis, et une clé perdue les rend illisibles avec les audios |
| Complétée | Le 30 novembre 2026 par T-86 (#251) : la clé de l'ordinateur, sous Windows et Linux |
| Complétée | Le 22 décembre 2026 par US-12 (#28) : la clé de l'iPhone, dans le Trousseau (point 8) |
| Proposée par | Clément |
| Relue par | Alexandre pour le cœur, Nathan pour Android |
| Tâche d'origine | T-58 (#189), avec la moitié Android de US-81 (#37) |

## Contexte

Le cœur scelle chaque audio sous une clé tirée de la clé de l'app (ADR 0005), et scellera bientôt les réunions elles-mêmes. Cette clé ne peut vivre ni dans le code (règle produit 2) ni en clair sur le disque. Seul le système du téléphone sait la protéger : le Keystore sur Android, le Trousseau sur iPhone.

Perdue, elle rend tous les audios illisibles pour toujours. Écrasée par erreur aussi.

## Décision

1. **32 octets tirés au hasard, une fois par installation** (`SecureRandom`), jamais dérivés de l'appareil ni d'un compte.
2. **Gardés dans `files/meetings.key`, scellés par une clé AES-256-GCM du Keystore** (`notitia-meetings`), qui ne sort jamais du téléphone. Le fichier est exclu de toute sauvegarde et de tout transfert, comme les réunions (règle produit 3).
3. **La clé du Keystore vit dans l'environnement de confiance du téléphone, pas dans StrongBox**, qui ralentirait chaque lancement. Elle ne demande ni authentification ni écran déverrouillé : une réunion continue de s'enregistrer écran verrouillé (US-11).
4. **Durable avant d'être utilisée.** Fichier temporaire synchronisé, renommé, puis dossier synchronisé : une clé dont une coupure de courant perdrait l'enveloppe scellerait des audios que personne ne pourrait rouvrir.
5. **Jamais écrasée.** Une enveloppe qui ne s'ouvre pas maintenant rend `null` : une panne passagère du Keystore, ou une version et une taille que seule une app plus récente saurait lire. L'app n'enregistre rien et réessaie au lancement suivant.
6. **Sauf si elle ne s'ouvrira plus jamais** : le Keystore n'a plus l'alias, le déclare invalide pour toujours, ou refuse le sceau de l'enveloppe (elle est abîmée, ou scellée sous une autre clé). L'ancienne clé ne reviendra pas. L'enveloppe est mise de côté (`meetings.key.lost-<ms>`) et une nouvelle clé est tirée : les anciens audios restent illisibles, les nouveaux s'enregistrent, et les transcriptions restent.
7. **La clé traverse le pont une seule fois, en octets, à `open`** (ADR 0004), puis l'app l'efface de sa mémoire. Le cœur la garde dans une mémoire effacée quand il la lâche (`secret.rs`).
8. **Sur iPhone, le Trousseau garde la clé elle-même**, sans enveloppe (`MeetingsKey.ios.kt`), sous le service `notitia-meetings` et le compte `meetings-key`. Elle est lisible écran verrouillé dès que l'iPhone a été déverrouillé une fois depuis son démarrage, et elle ne quitte jamais l'appareil : ni iCloud, ni sauvegarde (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`). Les règles sont celles de l'ordinateur, plus bas : relue avant de servir, jamais écrasée sur une panne, mise de côté si elle ne fait pas 32 octets (`KeptKey.kt`). Le Trousseau survit à une désinstallation : une app réinstallée retrouve sa clé.

## La forme du fichier, version 1

| Octets | Contenu |
| --- | --- |
| 1 | La version, `1` |
| 12 | L'IV, tiré par le Keystore |
| 48 | La clé de l'app scellée en AES-256-GCM, tag compris, avec la version comme donnée authentifiée |

Un témoin de la version 1, scellé par une autre bibliothèque, est relu par `MeetingsKeyTest` : le format ne peut plus changer sans qu'on le voie.

## Sur Windows et Linux

L'ordinateur n'a pas de Keystore, mais chaque système a un coffre qui garde un secret pour un utilisateur : le Gestionnaire d'identifiants sous Windows, le Secret Service sous Linux (GNOME Keyring, KWallet, KeePassXC). L'app y range **la clé elle-même**, sans enveloppe, comme l'iPhone (point 8). C'est `desktop/host/src/keystore.rs`.

1. **Les 32 octets, sous le service `com.notitia.desktop` et le compte `meetings-key`.** Ils sont tirés par `getrandom`, la source du cœur.
2. **Sous Windows, sur cette machine seulement.** L'identifiant est écrit avec la persistance `Local`. Celle que la bibliothèque choisit d'office, `Enterprise`, suit un profil itinérant sur tous les PC d'un domaine : la clé quitterait l'ordinateur (règle produit 3).
3. **Sous Linux, un Secret Service ou rien.** Sans service lancé et déverrouillé, l'app le dit dans un bandeau et dans les réglages, n'enregistre rien, et ne garde aucune modification (ADR 0014, point 6). Elle n'écrit jamais la clé dans un fichier à la place. La session avec le service est chiffrée en Rust, sans OpenSSL.
4. **Durable avant d'être utilisée**, comme au point 4 : la clé écrite est relue, et n'est donnée au cœur que si le coffre rend les mêmes octets.
5. **Jamais écrasée sur une panne.** Un coffre qui ne répond pas, ou qui refuse, ne coûte pas la clé : l'app ouvre le cœur sans elle et réessaie au lancement suivant (point 5).
6. **Mise de côté si elle ne sera jamais une clé.** Un secret qui ne fait pas 32 octets ne s'ouvrira jamais. Il est recopié sous `meetings-key.lost-<ms>`, relu, puis une nouvelle clé est tirée (point 6). Si la copie échoue, rien n'est remplacé. Une clé de l'app sous une autre forme, un jour, prendra un autre nom de compte : une app plus ancienne ne la prendra jamais pour une clé abîmée.
7. **Sans `Debug`, effacée de la mémoire.** La clé lue vit dans un `Zeroizing`, effacé à la fin de l'ouverture, puis dans la `Key` du cœur (point 7). Le cœur est appelé sans pont : aucun tampon d'UniFFI ne la copie en chemin.

| Option | Pourquoi pas |
| --- | --- |
| Le crate `keyring`, qui choisit le coffre pour l'app | Il range la clé avec la persistance `Enterprise` sous Windows, sans moyen de la changer. Ses auteurs conseillent d'ailleurs aux apps de nommer `keyring-core` et leurs coffres eux-mêmes |
| Une enveloppe scellée par le coffre, comme sur Android | Le coffre garde déjà le secret lui-même : une enveloppe n'ajouterait qu'un fichier à perdre |
| Un fichier de clé en clair, protégé par les droits du dossier, quand le Secret Service manque | La clé serait à côté des réunions qu'elle scelle : une copie du dossier les ouvrirait |

## Options écartées

| Option | Pourquoi pas |
| --- | --- |
| Sceller l'audio avec une clé du Keystore, sans clé de l'app | Le cœur ne peut pas appeler le Keystore, et l'ordinateur n'en a pas |
| `EncryptedSharedPreferences` (Jetpack Security) | Une bibliothèque que Google a dépréciée, pour ce que quelques lignes font |
| StrongBox | Des dizaines de millisecondes par appel, et absent de beaucoup de téléphones |
| Demander l'authentification de l'utilisateur | L'enregistrement s'arrêterait écran verrouillé |
| Tirer une nouvelle clé dès que l'enveloppe ne s'ouvre pas | Une panne passagère du Keystore rendrait illisibles d'un coup tous les audios |
| Ne jamais tirer de nouvelle clé | Un Keystore qui perd sa clé, ou une enveloppe abîmée, bloquerait l'enregistrement jusqu'à une réinstallation, qui efface toutes les réunions |

## Conséquences

**Ce qu'on gagne.** Un audio copié hors du téléphone est illisible, et la clé qui l'ouvrirait ne quitte jamais le téléphone. Toute la logique se teste sur la machine de build, sauf l'appel au Keystore lui-même.

**Ce qu'on paie.** Le premier écran attend le Keystore une fois, avant de lister les réunions : 12 à 17 ms à chaque lancement, mesurés le 20 novembre 2026 sur un Pixel 10, hors du fil principal. La première image ne l'attend pas et arrive en 0,7 s, en build de debug. Le tirage de la clé au premier lancement n'a pas été mesuré : il aurait fallu effacer une clé qui scelle de vrais audios. Le tampon qu'UniFFI alloue pour faire traverser la clé n'est pas effacé : il est hors de notre code.

**Ce qui reste ouvert.** Sur l'ordinateur, une clé mise de côté ne se voit pas encore à l'écran : les réunions qu'elle scellait sont seulement cachées (ADR 0014). Une clé perdue ne se voit que par l'échec de l'enregistrement : les réglages (T-44) pourront le dire.
