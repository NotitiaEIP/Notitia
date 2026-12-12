# ADR 0020 : le lien entre appareils

| | |
| --- | --- |
| Statut | Proposée le 2 décembre 2026, acceptée à la fusion de sa PR |
| Modifiée | Le 2 décembre 2026 par T-122 (#326) : la fusion est écrite, ses règles précisées (règles 12 et 13) et sa longue course mesurée. Le même jour par T-132 (#336) : la réception (point 9), la trace d'une suppression (règle 14) et leur simulation. Le 3 décembre 2026 par T-133 (#337) : `recordedOn`, qui traite et qui efface l'audio, et les réglages reçus sur un fichier illisible refusés (règle 15). Le même jour par T-123 (#327) : les appareils reliés et la poignée de main, les points 5, 12 et 13 corrigés et les règles 16 à 25. Le 4 décembre 2026 par T-124 (#328) : le protocole du lien dans le cœur et le pont, les points 3, 6, 8 et 10 précisés, les règles 18 et 25 corrigées, les règles 26 à 35 et les options D1 à D14. Le 12 décembre 2026 par T-150 (#384) : l'ordinateur écoute et relie un téléphone, « Ce qui reste ouvert » mis à jour. Le même jour par US-102 (#62) : le téléphone scanne et se relie, la règle 35 précisée pour les apps du téléphone. Le même jour par T-151 (#389) : se relier après un retrait, les règles 16, 22, 23, 24 et 26 précisées, « Se délier » et le fichier « Mes appareils » perdu sortent de « Ce qui reste ouvert » |
| Proposée par | Clément |
| Relue par | Nathan pour E10, Amine pour l'ordinateur |
| Tâche d'origine | T-131 (#335), première pièce de l'epic E10 (#14) |

## Contexte

Le téléphone et l'ordinateur d'une même personne doivent garder les mêmes réunions, sans compte et sans serveur ([le lien entre appareils](../architecture/lien.md)). Cette page laissait le protocole à une fiche à part : la voici. Elle couvre tout le lien, pour que chaque tâche d'E10 l'applique au lieu de le redécider.

Le cœur a été préparé pour l'échange :
- le `.notitia` est « ce que deux appareils reliés s'échangeront » (ADR 0003) ;
- chaque décodeur résiste à des octets étrangers (ADR 0009) ;
- le sceau prévoit de donner la clé d'un fichier à un appareil relié (ADR 0014).

Il manque l'essentiel : une réunion n'a qu'une date pour tout, `modifiedAt` et `device`, réécrite à chaque changement. Si le téléphone coche une action pendant que l'ordinateur renomme la réunion, l'une des deux modifications est perdue.

Le 2 décembre 2026, Clément a choisi la synchro complète tout de suite, sans étape « un seul fichier » à refaire. La démo montre le lien dans les deux sens, chiffré, sur le même Wi-Fi. Ce que l'ordinateur range à part (corbeille, dossiers, étiquettes, épingles) entre dans le cœur.

## Décision

### Le lien, en quatorze points

| # | Sujet | Décision |
| --- | --- | --- |
| 1 | Fusion | Par état, document par document. Chaque valeur que l'utilisateur ou l'appareil qui enregistre change porte sa marque : sa date d'horloge hybride, et ce que son auteur en avait vu. La plus récente gagne. Une valeur écrasée sans avoir été vue est un conflit, signalé |
| 2 | Unité | Le document : une réunion (le `.notitia`), les réglages, puis « Mes appareils », les suppressions et l'organisation de l'ordinateur. Plus tard l'historique des recherches. Un document de plus ne touche pas au protocole |
| 3 | Trouver ce qui diffère | À chaque connexion, chaque côté envoie son inventaire : l'identifiant et l'empreinte de chaque document, environ 75 Ko pour 1 000 réunions, mesuré (règle 29). Seul ce qui diffère passe, puis se fusionne. Aucun état n'est gardé par appareil : un écart se répare à la connexion suivante, et N appareils reliés deux à deux finissent pareils |
| 4 | Confiance | « Mes appareils » est un document synchronisé. Un appareil relié à l'un est connu de tous, et un appareil oublié est refusé partout après la synchro suivante. Retirer l'emporte sur ajouter |
| 5 | Sécurité | Le protocole Noise, sur X25519, ChaCha20-Poly1305 et SHA-256. Chaque appareil a une paire de clés X25519, scellée par la clé de son app, qui ne quitte jamais l'appareil (ADR 0007). Elle est tirée au premier appairage, jamais au lancement. L'appairage passe par un QR : la clé publique de celui qui l'affiche et un secret de 128 bits à usage unique (Noise XKpsk3). Chaque synchro fait ensuite une poignée de main entre clés connues (Noise XK) : les deux côtés s'authentifient, et une clé volée plus tard n'ouvre pas les échanges passés |
| 6 | Où vit le réseau | Hors du cœur. Le cœur est une machine sans entrées-sorties : il prend des octets et en rend (poignée de main, chiffrement, inventaire, transfert, fusion). Chaque app ouvre les sockets et trouve l'autre appareil avec son système : `Connection` (règles 26 à 35) prend les octets du socket et rend ceux à écrire. Le cœur garde ses garde-fous (ADR 0009). Le protocole se teste par simulation déterministe : N appareils, coupures, désordre, doublons, arrêt brutal, en millisecondes et sans réseau |
| 7 | Transport | TCP sur le réseau local, en trames Noise de 64 Kio au plus. Découverte DNS-SD `_notitia._tcp` : `NsdManager` sur Android, Bonjour sur iPhone, une crate mDNS dans l'hôte de l'ordinateur. L'ordinateur écoute. Le téléphone se connecte à l'ouverture de l'app et à la fin d'un enregistrement. L'annonce ne dit ni le nom de l'utilisateur ni celui de l'appareil (règle produit 1) |
| 8 | Gros contenus | L'audio part par morceaux, lu par le lecteur scellé, jamais chargé en entier. À l'arrivée, l'écriture audio le rescelle (ADR 0005). Un transfert coupé reprend où il en était, car l'audio ne change plus après l'arrêt. Une réunion en cours d'enregistrement ne part qu'après l'arrêt (règles 29 à 32) |
| 9 | Qui écrit | Le lien n'écrit rien lui-même. Il remet chaque document reçu, une réunion, la trace d'une suppression ou les réglages, à `Session::receive`, qui le passe à `Library::receive`. La réception suit le chemin d'un changement fait ici, un à la fois : la mémoire, l'événement (`changed`, `removed` ou `settings`, qui existent déjà), puis le fichier. Les conflits sont rendus au lien, qui les dira à l'utilisateur (US-103). Ce qu'il envoie est lu sur le disque, jamais en mémoire (règle 10) |
| 10 | Qui calcule | Une réunion reçue avant d'être finie n'est transcrite et résumée que par l'appareil qui l'a enregistrée (champ facultatif `recordedOn`) : jamais deux transcriptions rivales. Une réunion en cours d'enregistrement n'est ni offerte ni servie, donc jamais reçue avant d'être finie par ce lien. La marche 3, où l'ordinateur calcule pour le téléphone, passera ce rôle explicitement |
| 11 | Audio effacé | La durée de l'audio est un réglage partagé, et un audio effacé l'est partout. Sinon, la synchro rendrait au téléphone l'audio qu'il vient d'effacer (règle produit 5) |
| 12 | Versions | La version du protocole est dans un en-tête de 9 octets, en clair, avant le premier message de la poignée de main. Les deux côtés le prennent pour prologue de Noise : un en-tête changé en chemin fait échouer la poignée de main. Celui qui répond et ne parle pas la version, plus récente ou plus ancienne, dit la sienne, puis s'arrête : le plus ancien des deux sait qu'il doit se mettre à jour, avant tout chiffrement. Les champs inconnus et leurs marques sont gardés et retransmis : un appareil plus ancien relaie sans rien perdre |
| 13 | Crypto | La crate `snow` 0.10.3, réduite à quatre fonctions (`use-chacha20poly1305`, `use-sha2`, `use-curve25519`, `use-getrandom`), derrière un seul fichier, `secret/noise.rs`. Ses crates demandent nos versions (`chacha20poly1305` 0.11, `sha2` 0.11, `getrandom` 0.4, `curve25519-dalek` 5.1 avec `cpufeatures` 0.3) : `cargo deny` passe sans doublon et il n'y a aucun résolveur à écrire. Ses fonctions par défaut ajouteraient `aes-gcm` et `blake2`, dont nous n'avons pas besoin. La première rédaction de ce point prévoyait un résolveur à nous, faute d'avoir lu le manifeste de `snow` |
| 14 | Fichier | L'envoi par fichier enregistre une synchro à sens unique : les mêmes trames, scellées sous une clé tirée d'un code par Argon2id. L'import passe par le même chemin que la réception |

### La marque d'une valeur

1. **Une date** (`Stamp`) réunit l'heure à la milliseconde, un compteur de 0 à 65 535 et l'identifiant de l'appareil. Les dates s'ordonnent dans cet ordre, qui est total : l'appareil départage deux dates de la même milliseconde au même compteur. Une date s'écrit en texte : `2026-11-10T10:15:00.000Z/0/<appareil>`.
   - L'heure est en UTC, toujours avec ses trois chiffres de millisecondes : un texte relu se réécrit à l'identique.
   - Elle se lit comme tout instant du format (ADR 0003, règle 5), des années 0 à 9999. Une date d'avant 1970 est refusée : aucune horloge du cœur n'en donne.
   - L'appareil vient en dernier et peut contenir n'importe quel caractère.
   - Une date ne porte aucun contenu de réunion (règle produit 1).
2. **Une marque** (`Mark`) s'écrit `{"at": <date>, "seen": [<date>, …]}`.
   - `at` est la date de la valeur.
   - `seen` donne, appareil par appareil, la plus haute date de cette valeur que son auteur connaissait. Une seule par appareil, jamais celle de son propre appareil, que `at` couvre. Il n'est pas écrit quand il est vide.
   - Les champs qu'une app plus récente ajouterait à une marque sont gardés jusqu'à la prochaine écriture de la valeur, qu'ils ne décrivent plus.

   Pourquoi une liste et pas une seule date : l'ordinateur renomme à 10 h 00. Le téléphone, qui ne l'a pas vu, renomme à 10 h 05, puis à 10 h 06. Une seule date « vu jusqu'à » dirait 10 h 05, et le titre de l'ordinateur serait perdu sans conflit. La liste dit que le téléphone n'a rien vu de l'ordinateur : le conflit est signalé. Deux listes se fusionnent appareil par appareil en gardant la plus haute date, ce qui est commutatif, associatif et idempotent.
3. **Les marques** (`marks`) sont rangées sous le nom de chaque valeur, dans la réunion, dans chaque action et dans les réglages. Un changement qui ne change rien ne marque rien. Une clé inconnue est gardée telle quelle.

   | Clé | Où | Posée par |
   | --- | --- | --- |
   | `title` | Réunion | `rename` |
   | `speakers` | Réunion | Rien encore : la clé est réservée au nom des voix, que l'utilisateur donnera |
   | `minutes` | Réunion | Un vrai changement d'état du compte rendu : la fin de la transcription, le compte rendu écrit ou raté, `rewrite`, la clôture quand l'audio est effacé |
   | `recording` | Réunion | Tout ce qu'écrit l'appareil qui enregistre : le début, la durée, les lignes entendues et jusqu'où, la réécoute, la clôture quand l'audio est effacé. La clé couvre `startedAt`, `offsetMinutes`, `durationMs`, `transcribedMs` et `transcript` |
   | `done`, `owner` | Action | `setDone`, `setOwner` |
   | `due` | Action | `setDue` et `setReminder`. L'échéance et son rappel sont une seule valeur, car un rappel part avec sa date : aucune fusion ne donne un rappel sans date |
   | `keepAudio` | Réglages | Le choix de la durée de l'audio |
4. **Une écriture bat toujours la valeur qu'elle remplace.** Sa date est la plus grande de celle que donne l'horloge et de celle qui suit la date remplacée. Son `seen` reprend celui de la marque remplacée, plus la date de celle-ci. Un appareil réglé en 2099 ne bloque donc pas les modifications des autres. Il ne tire pas non plus leur horloge en 2099 : cette date n'est pas reportée dans l'horloge.
5. **Une valeur sans marque compte comme la plus ancienne.** C'est le cas de toute valeur écrite avant T-131. On ne se rabat pas sur `modifiedAt` : la modification récente d'une autre valeur ferait gagner une valeur périmée. Deux copies d'une réunion n'existent que par le lien, qui arrive avec les marques.
6. **`modifiedAt` et `device` gardent leur sens** : quand et où la réunion a changé pour la dernière fois, à l'heure de l'appareil, à la nanoseconde. Les apps s'en servent pour savoir qu'une réunion a changé. La date d'une marque, à la milliseconde, ne le dirait pas pour deux changements dans la même milliseconde.
7. **Le format ne monte pas.** `marks` est un champ facultatif de la version 2 du format (ADR 0003, règle 3) et de la version 1 des réglages (ADR 0016).
   - Il n'est pas écrit quand il est vide : `meeting-v2.notitia` et `settings-v1.json` se relisent et se réécrivent à l'octet près.
   - Il vient après `device` dans la réunion, après `keepAudio` dans les réglages, et en dernier dans une action.
   - Les apps ne changent pas. Kotlin et l'interface de l'ordinateur ignorent les champs qu'ils ne connaissent pas. Swift et l'hôte de l'ordinateur font passer le texte tel quel. L'index garde la réunion entière, marques comprises.
   - Le témoin `core/tests/fixtures/meeting-v2-linked.notitia` est la réunion de `meeting-v2.notitia` avec cinq marques, dont deux avec `seen`. Il est épinglé par son empreinte (ADR 0009), et le test de contrat Kotlin le lit comme `meeting-v2.notitia`.

### L'horloge hybride

8. **L'horloge (`Stamper`) donne l'heure du `Clock` injecté, mais ne recule jamais.** Chaque date est la plus grande de l'heure et de la date précédente plus un. Quand le compteur est plein, l'horloge passe à la milliseconde suivante. Elle tient en un seul entier de 64 bits, l'heure en haut et le compteur en bas, changé sans verrou : les réglages sont datés sous leur propre verrou, jamais pris avec un autre (ADR 0016, point 5).
9. **Elle avance avec les dates qu'elle voit, jamais plus d'un jour au-delà de l'heure de l'appareil.** Sinon, un fichier marqué en l'an 9999 ou un appareil réglé en 2099 la tirerait des années en avance, et chaque écriture d'ici avec elle.
10. **Au lancement, elle repart de la plus grande date que disent les fichiers** : les marques des réunions et des réglages, et les `modifiedAt`, avec la même limite d'un jour. Rien d'autre n'est écrit sur le disque : les fichiers font foi. Une date donnée juste avant un plantage, si elle n'a jamais été écrite, peut donc être redonnée. C'est sans effet tant qu'elle n'est pas sortie de l'appareil : le lien n'envoie que des réunions écrites, et jamais celle qu'on enregistre (règle 29).
11. **Ses bornes.** Elle s'arrête à la dernière milliseconde de l'an 9999, compteur plein : une date est toujours écrivable. Une heure d'avant 1970 compte pour 1970.

### La fusion, que T-122 met en œuvre

12. **Un registre** garde la version de plus grande clé : sa date (zéro sans marque), puis un départage propre à la valeur, puis les octets JSON de la valeur seule. Jamais les octets de la réunion entière : le résultat dépendrait alors de l'ordre des fusions. La marque fusionnée garde la date gagnante. Son `seen` réunit, appareil par appareil, les `seen` et les dates de toutes les versions. Un ordre total rend la fusion commutative, associative et idempotente.

    Une valeur sans marque qui gagne garde ce que les autres versions avaient vu : sa marque a alors la date zéro (`1970-01-01T00:00:00.000Z/0/`), qui ne perd jamais sans conflit. Une échéance d'avant cette règle, avec son rappel et sans date, est lue sans son rappel. `merge(a, a)` rend donc `a` sans ce rappel, et toute réunion qu'une fusion rend se fusionne avec elle-même à l'identique.

    | Valeur | Règle |
    | --- | --- |
    | `startedAt`, `offsetMinutes`, `durationMs`, `transcribedMs`, `transcript` | Le registre `recording`. Entre deux versions sans marque, d'avant T-131, la plus avancée gagne : entendue en entier, puis entendue plus loin, puis plus longue, puis avec plus de lignes |
    | `title`, `speakers` | Le registre du même nom |
    | `minutes` | Un registre dont le premier critère est « écrit » : un compte rendu écrit l'emporte sur tout autre état, quelles que soient les dates. Sa valeur est ce que le rédacteur a écrit : chaque action sans `done`, `owner`, `due`, `reminder`, ses marques ni ses champs inconnus. Sinon, une case cochée d'un côté et un responsable changé de l'autre feraient deux comptes rendus, et l'une des corrections serait perdue sans conflit. Les actions fusionnent leurs registres `done`, `owner` et `due` entre les versions de la même écriture que la gagnante (même date, même valeur). Une version d'une autre écriture ne prête pas ses cases : sinon, l'ordre des fusions changerait le résultat |
    | `audioErasedAt` | Une version effacée l'emporte, avec la date la plus ancienne |
    | `modifiedAt`, `device` | Le plus grand couple |
    | Les champs inconnus de la réunion, d'une action et des réglages | Chaque clé est un registre. Entre deux versions sans marque, un champ présent l'emporte sur un champ absent : absent, il n'a pas été retiré, l'appareil ne le connaissait pas. Un appareil plus ancien relaie donc ce qu'il ignore, même s'il a changé la réunion après (décision 12). Pour qu'un retrait passe, une app plus récente marque le champ. Les champs inconnus d'une valeur suivent la valeur |
13. **Un conflit** : une version perd sur une clé avec une valeur différente, sa date n'est pas zéro, et la gagnante ne l'avait pas vue (`perdante.at > gagnante.seen[appareil de la perdante]`).
    - Toute valeur écrasée sans avoir été vue est signalée au moins une fois, quel que soit l'ordre des fusions. Une valeur vue avant d'être remplacée ne l'est jamais.
    - Deux valeurs différentes à la même date, une anomalie, donnent aussi un conflit.
    - Un compte rendu pas encore écrit qui perd contre un compte rendu écrit n'est pas un conflit : ce qu'on attendait de lui est arrivé.
    - Un conflit nomme la clé et les deux appareils, aucun contenu. Où et quand le dire à l'utilisateur : US-103 (#63).
14. **Une suppression laisse une trace, et l'emporte sur toute copie de sa réunion** (T-132).
    - La trace, `<id>.deleted`, est scellée comme une réunion (ADR 0014). Elle garde la date de la suppression et la marque de chaque valeur que l'appareil tenait, sous le nom qu'un conflit lui donne : `title`, `actions/<id>/done`. Des dates et des noms, aucun contenu.
    - Valeur par valeur, et non une date par appareil. Une écriture prend la date qui suit la valeur qu'elle remplace, sans avancer l'horloge (règle 4) : les dates d'un appareil ne montent donc pas d'une valeur à l'autre. Une seule date par appareil dirait vue une écriture que la suppression n'a jamais vue, et la perdrait sans le dire.
    - Une action est nommée par son rang, et la première action d'un autre compte rendu est une autre valeur. La trace ne garde que les actions du compte rendu qu'une fusion garderait, et note pour cela s'il était écrit. La trace de la fusion de deux copies est ainsi la jointure de leurs traces, ce que les histoires de T-122 vérifient à chaque fusion.
    - Une copie reçue après la suppression est refusée. Chaque valeur que la trace n'avait pas vue est un conflit : l'appareil qui a supprimé garde, celui qui a écrit perd. La trace absorbe la copie et se réécrit : renvoyée, la même copie ne dit plus rien.
    - Une trace reçue enlève la réunion d'ici (`removed`) et dit les valeurs d'ici qu'elle n'avait pas vues. Deux traces se joignent : la date la plus récente, et tout ce que l'une ou l'autre avait vu. Une trace reçue avant sa réunion est gardée, et la refusera.
    - La trace est écrite et posée sur le disque avant que le fichier de la réunion parte. Si elle ne s'écrit pas, le fichier reste, et l'événement `unsaved` le dit. Une app tuée entre les deux finit la suppression au lancement suivant. Celui-ci reconnaît les traces à leur nom, sans en ouvrir aucune.
    - Sans clé, une suppression se fait sans trace (ADR 0014, point 6). Une réunion en clair n'est jamais sortie de l'appareil, puisque le lien n'envoie que des réunions scellées.
    - Une trace que l'app ne sait pas lire n'est jamais réécrite, et sa réunion reste supprimée. Une copie ou une trace reçue pour elle est refusée, comme pour un `.notitia` illisible : on n'écrase jamais un fichier qu'on ne sait pas lire.
    - Une réunion d'exemple supprimée ne laisse pas de trace. Elle ne quitte jamais l'appareil, et revient au lancement suivant.
    - `Library` reçoit aussi une réunion, fusionnée avec la sienne lignes comprises, et des réglages. Son horloge avance avec chaque date reçue, d'un jour au plus (règle 9).
15. **Seul l'appareil qui a enregistré une réunion l'entend, écrit son compte rendu et marque son audio effacé** (T-133).
    - `recordedOn` est un champ facultatif de la réunion, de la version 2, écrit après `device` et omis quand il est vide : les témoins d'avant gardent leurs octets, et `meeting-v2-recorded.notitia` est celui du champ. Le cœur le pose au début de l'enregistrement, avec l'appareil qui enregistre. Il n'a pas de marque, car rien ne le change. À la fusion, celui qui est là l'emporte, et de deux le plus petit identifiant : le même résultat dans tous les ordres.
    - Une réunion d'avant T-133 est à l'appareil qui la tient : aucune autre copie n'a pu exister, puisqu'une réunion n'arrive ailleurs que par le lien, qui lui apporte `recordedOn`. Le cœur la lui attribue en mémoire au lancement, sans réécrire le fichier, qui reçoit le nom avec sa prochaine écriture, et à l'envoi. Une réunion reçue sans `recordedOn` est refusée.
    - Une seule règle, « enregistrée ici » (`Meeting::recorded_by`), à deux étages. Le traitement ne tire ses tâches que de ces réunions (`Library::ours`). Et `Meetings::apply` refuse `Heard`, `Lasted`, `Drafted`, `Rehear` et `Erased` pour une autre : une écriture égarée ne pose jamais une marque `recording`, la plus récente, qui gagnerait sur l'appareil qui entend encore. La réparation de la durée au lancement ne touche que ces réunions, car l'audio d'une copie n'est pas entier.
    - `Rewrite` reste permis partout, car c'est l'utilisateur qui redemande. L'appareil qui a enregistré écrit le compte rendu, réveillé par ce qu'il reçoit (`Received.ours`).
    - Un fichier audio part (`Library::erase_where`) quand il existe et que :
      - la réunion est marquée effacée, ici ou reçue ainsi ;
      - ou elle est enregistrée ici et due selon le choix de l'utilisateur : elle est d'abord marquée, seul cas où une marque se pose ;
      - ou c'est la copie d'une réunion enregistrée ailleurs, commencée depuis 30 jours : elle part sans marquer la réunion. Une horloge réglée en 2099 n'efface ainsi que ses propres copies, et un téléphone perdu ne laisse pas sur l'ordinateur des copies pour toujours (règle produit 5).
    - Jamais avant que la réunion soit écrite, marque ou non (ADR 0015, point 4), et jamais celle qu'on enregistre. Le choix de la durée ne vaut que sur l'appareil qui a enregistré.
    - Recevoir « effacé » (`Received.erased`) fait passer le `tidy` à la session, comme un choix plus court. Si la réunion est enregistrée ici et encore entendue, la réception la clôt comme un effacement fait ici (`Meeting::closed`) : lignes gardées, `transcribedMs` à `None`, compte rendu dû, marque `recording` de cet appareil. Tant que seul l'appareil qui enregistre marque, ce cas n'arrive pas. Il protège la marche 3 (T-130), où un autre appareil marquera.
    - Les réglages reçus sur un fichier de réglages illisible, écrit par une app plus récente, sont refusés comme une réunion : seul un choix de l'utilisateur réécrit le fichier.
    - Les deux conditions que T-124 a tenues : rien d'une réunion n'est offert ni servi pendant son enregistrement (règle 29), et l'audio d'une réunion que le destinataire laisse partir à 30 jours n'est ni demandé ni reçu, selon l'horloge de celui qui juge (règles 29 à 31).

### Relier deux appareils, que T-123 met en œuvre

16. **La clé de l'appareil** est un fichier `link`, `{"version":1,"x25519":"<64 chiffres>"}`, scellé comme les autres petits fichiers du cœur (`NTTLINK1`, but `notitia link 1`). Le texte de la clé privée vit dans un tampon effacé, et n'est lu qu'en place.
    - **Quand elle est tirée** : au premier appairage (`invite` ou `join`), jamais au lancement, ni parce qu'un inconnu ouvre une connexion ou qu'on demande une clé qu'on ne connaît pas. Un lancement n'écrit rien de plus. Elle est écrite avant d'être montrée, car une clé affichée dans un QR et perdue à une écriture ratée ne serait joignable par aucun appareil.
    - **Sans clé d'app**, il n'y a pas de clé d'appareil, rien n'est écrit et rien n'est relié.
    - **Un fichier qui ne s'ouvre plus** est remplacé par une nouvelle clé : la clé d'app a été perdue et tirée de nouveau (T-58, règle K1), ou le fichier est abîmé, ou n'est pas un sceau du tout. Un fichier de trois octets ne verrouille pas le lien pour toujours. Les autres appareils refusent alors cette clé, ce qu'un nouvel appairage répare (règle 23).
    - **Un fichier plus récent reste à l'octet près** : le sceau `NTTLINK` d'un chiffre au-dessus de 1, ou un JSON de version supérieure à 1. Aucun lien d'ici à la mise à jour de l'app. « Plus récent » ne se dit que par la marque ou la version : tout le reste se remplace.
    - **Un appareil qui sait sa clé oubliée** en tire une nouvelle à son prochain appairage, jamais pour une connexion entre appareils reliés. Celui qui l'apprend pendant un appairage la renouvelle dans ce même appairage (règle 23) : celui qui répond tire la sienne et l'écrit avant de la dire, celui qui scanne adopte la clé de rechange qu'il avait offerte.
17. **La poignée de main** a trois messages dans les deux cas : `Noise_XK_25519_ChaChaPoly_SHA256` entre appareils reliés, `Noise_XKpsk3_25519_ChaChaPoly_SHA256` pour l'appairage.
    - Celui qui ouvre connaît la clé de l'autre : par le QR, puis par « Mes appareils ». Une clé que celui qui répond ne possède pas échoue dès le message 1. La clé de celui qui ouvre ne part qu'au message 3, chiffrée pour le seul détenteur de la clé visée, et celle de celui qui répond ne passe jamais sur le fil.
    - La clé du pré-secret est HKDF-SHA256 du secret du QR, pour l'usage `notitia pairing 1` : le secret n'ouvre rien d'autre.
    - Les messages 1 et 2 ne portent rien, car personne n'a encore rien prouvé. Le message 3 porte la carte de celui qui ouvre, pour un appairage seulement.
    - Toute réception ratée donne `SecretError::Forged`, et le seul autre cas est `NoRandom` : jamais de panique, ni sur un message coupé à toute longueur, ni sur des octets au hasard.
18. **Le canal** garde un compteur, car TCP rend les trames dans l'ordre. Une trame fait 65 535 octets au plus, étiquette comprise, soit 65 519 octets de clair. Une trame rejouée, déplacée ou changée donne `Forged`, et le canal est fermé à partir de là : ce qui suit une trame falsifiée n'est pas cru, dans un sens comme dans l'autre. La couche qui découpe le flux, `connection/stream.rs`, coupe ce qui est plus long (règle 26).
19. **« Mes appareils »** est un document comme les réglages, mais scellé (`NTTDEVS1`, but `notitia devices 1`), car il porte des noms et des clés : `{"version":1,"linked":{<clé>:{"device","name","marks"}},"forgotten":{<clé>:{"device","name","at"}}}`.
    - **La clé fait l'identité.** `device` relie la clé à l'identifiant des dates et de `recordedOn`, pour que l'interface dise « Enregistrée sur Pixel 7 ». Il ne change jamais : de deux valeurs, la plus petite.
    - **La fusion** réunit les oubliés, avec la plus ancienne date, puis les reliés, moins tous les oubliés. Le nom est un registre marqué (`name`), et ses conflits sont rendus comme ceux des réglages. Les champs inconnus sont gardés. Le résultat vaut (∪ reliés) ∖ (∪ oubliés), dans n'importe quel ordre : une jointure.
    - **L'oubli est absorbant.** Un appareil volé, oublié sur l'ordinateur, est refusé partout après la synchro suivante. Il ne peut pas se réinscrire en forgeant une date plus récente, ce qu'un registre aurait permis. Une clé n'est jamais reliée et oubliée à la fois, et un document qui le dit n'est pas lu.
    - **Il voyage comme les autres documents** (`Name::Devices`, `Document::Devices`). `receive` fusionne, fait avancer l'horloge, écrit le fichier, puis rend les conflits.
    - **Un fichier qui ne s'ouvre plus** est remplacé par un document vide, comme la clé. Un appareil qui ne connaît plus personne ne se répare pas par la synchro : `dial` refuse tout le monde, celui qui répond dit `unknown`, aucun canal ne s'ouvre. Seul un nouvel appairage avec l'un des autres répare : il est accepté comme celui de toute clé déjà reliée (règle 23), puis le document de cet appareil ramène le reste.
    - **Un fichier plus récent reste, et personne n'est cru.** Un fichier qui ne peut pas être lu *maintenant* (une erreur d'entrée-sortie, un refus du système) ne dit rien de ce qu'il contient : personne n'est cru non plus, rien n'est écrit dessus, et il est relu à l'appel suivant. Il en va de même sans clé d'app, qui ne lit rien. Ces trois états (`Open`, `Newer`, `Unread`) sont la seule règle du lien : tout ce qui n'est pas `Open` se dit `Standing::Locked`, et `receive`, `link_device`, `forget` et la clé de l'appareil la suivent. Une écriture ratée garde le document en mémoire et le réécrit au `tidy` suivant.
    - Chaque appareil qui relie un autre écrit le nom de celui-ci avec sa propre marque : le même nom dit par deux appareils n'est pas un conflit, car les valeurs sont égales. L'interface filtre sa propre clé, que les autres lui renvoient comme reliée.
20. **L'en-tête** est `NTTLINK1P` (appairage) ou `NTTLINK1L` (relié) : la marque, la version majeure et le mode, en 9 octets ASCII. Il part en clair avant le message 1 et sert de prologue.
    - **Tout en-tête de toute version commence par `NTTLINK` et le chiffre de sa version.** C'est tout ce qu'une version lit d'une autre (`version_of`) : la longueur et le mode ne sont vérifiés que pour la version qu'on parle. Une v2 peut donc ajouter un mode (le code court de T-126) ou allonger l'en-tête sans que la v1 réponde `Broken` : elle ne sait plus ce que veut dire un octet de plus, mais elle sait que l'autre est plus récente.
    - Celui qui répond lit la marque et la version avant de chiffrer quoi que ce soit, même sans clé d'app. Une autre version que la sienne : il répond `NTTLINK1` suivi du mode demandé s'il le connaît, sinon `L`, puis s'arrête (`Refused::Newer` ou `Older`). Celui qui ouvre applique la même lecture à la place du message 2 : un vrai message 2 commence par une clé tirée au hasard, donc par la marque une fois sur 2⁵⁶, et il est alors refusé. Chacun sait qui doit se mettre à jour, quel que soit celui qui ouvre.
    - Un en-tête changé en chemin, le mode échangé par exemple, fait échouer le message 1 ou le message 3.
21. **L'invitation** est ce que montre le QR : `NOTITIA1:<CLÉ>:<SECRET>:<adresse>`, les chiffres hexadécimaux en capitales, dans le mode alphanumérique du QR, plus dense. L'adresse vient de l'app, qui la relit avec `Scanned::read`.
    - Elle porte le secret, le nom de l'appareil et sa fin, 5 minutes après l'heure du `Clock`. Elle reste en mémoire, jamais sur le disque, et ne survit pas à un lancement. Une nouvelle remplace l'ancienne.
    - **Elle se consomme d'un seul geste.** Au message 3, sous son verrou, celui qui répond la prend si elle porte le même secret et vit encore. Sinon, le verdict est `expired`. Deux téléphones qui scannent le même QR ne sont donc jamais reliés tous les deux, et celui qui perd la course est le seul à entendre `expired`. Un message 3 qui ne passe pas (un autre secret, des octets faux, un QR remplacé par un plus récent) ne la consomme pas, et donne `Broken` : un inconnu ne brûle pas le QR de l'utilisateur. Un lien verrouillé non plus, car le verrou est vérifié avant la prise du QR.
    - Une connexion qui arrive quand aucune invitation ne vit (utilisée, ou de plus de 5 minutes) se ferme à l'en-tête sans rien dire : sans secret, aucun message chiffré ne peut dire pourquoi.
22. **Les cinq messages.** L'en-tête (0), le message 1 (`e, es`), le message 2 (`e, ee`), le message 3 (`s, se`, plus le secret pour un appairage, et la carte `{device, name}` de celui qui ouvre), puis la première trame du canal, le verdict de celui qui répond : `linked`, `forgotten`, `unknown` ou `expired`, avec sa carte pour un appairage accepté. Celui qui répond relie l'autre avant d'envoyer le verdict, celui qui ouvre en le lisant. Après un retrait, la carte du message 3 et le verdict portent aussi ce qu'il faut pour se relier par de nouvelles clés (règle 23).
    - **Ce que chaque fin donne** : `Opened` avec le canal des deux côtés, ou `Refused` : `Newer`, `Older`, `Forgotten`, `Unknown`, `Expired`, `Broken` (octets forgés, abîmés, hors d'ordre, ou une clé visée qui n'est pas la sienne : le téléphone qui essaie ses clés passe à la suivante) ou `Locked` (pas de clé d'app, un fichier du lien plus récent ou illisible maintenant, ou un système qui ne donne pas de hasard). `Older` et `Locked` ne figuraient pas dans la première rédaction : sans eux, un appareil plus récent et un appareil sans clé se diraient `Broken`. Entre appareils reliés, un lien verrouillé au message 3 finit `Locked` sans verdict, plutôt qu'un faux `unknown`.
    - **Un appareil n'en croit un autre sur sa propre clé (`Library::heeds`) que si cet autre est relié ici, ou l'a été (oublié ici), ou s'il n'est lui-même relié à aucun autre.** Avec `join`, celui qui répond peut être n'importe qui qui montre un QR : un QR hostile qui dirait `forgotten` ferait oublier au téléphone sa propre clé, et la synchro répandrait cet oubli, qui est absorbant, à tous ses appareils. Seul un appareil qui est ou a été des siens parle pour « Mes appareils ». Un appareil relié à aucun autre n'a aucun lien à perdre : une clé neuve ne lui coûte rien, et c'est sa seule issue s'il a perdu « Mes appareils » après avoir été oublié. Cette règle décide de trois choses : suivre un verdict `forgotten` (sa clé est alors oubliée chez lui, et son prochain appairage en tire une neuve), offrir une clé de rechange dans un appairage, et l'adopter (règle 23). Le QR d'un inconnu ne change donc rien chez un appareil relié à d'autres, et ne casse aucun lien.
    - **Un verdict que l'app ne connaît pas** (une valeur qu'une 1.x plus récente a ajoutée) finit `Newer`, non `Broken` : ce n'est pas un octet abîmé, c'est un appareil à mettre à jour. Un verdict qui n'en est pas un reste `Broken`.
    - `dial` refuse une clé qu'on ne connaît pas, avant d'avoir rien tiré. `join` accepte un QR dont la clé est oubliée ici, et demande à l'autre de la renouveler (règle 23) : avant T-151, il le refusait, et deux appareils retirés l'un de l'autre ne pouvaient plus jamais se relier.
23. **Se relier de nouveau marche toujours.** Un appairage avec une clé déjà reliée est accepté, et les cartes sont mises à jour.
    - C'est la réparation d'un verdict perdu en route : celui qui répond a relié l'autre et consommé l'invitation, mais celui qui ouvre n'a rien reçu. Un nouveau QR remet les deux d'accord.
    - C'est aussi celle d'un verdict `unknown` entre appareils qui se croyaient reliés, et celle d'une clé d'appareil perdue (règle 16).
    - **Après un retrait, d'un côté ou des deux, un seul scan relie les deux appareils, et seule une clé que l'autre a oubliée change** (T-151). Changer une clé que personne n'a oubliée couperait pour rien ses liens avec les autres appareils. Tout se fait dans la même connexion, avec ses cinq messages :
      - Au message 3, la carte de celui qui scanne porte `"renew": true` si la clé du QR est oubliée chez lui, et `"spare": "<clé>"`, une clé de rechange tirée en mémoire, s'il croit l'autre (règle 22). Sans les deux, ce sont les octets d'une carte seule.
      - Celui qui répond, si la clé de l'autre est oubliée chez lui, le relie par sa clé de rechange, à condition qu'elle ne soit pas oubliée elle aussi. Sans clé de rechange, le verdict reste `forgotten`, et le QR n'est pas consommé. Il prend ensuite le QR : seul celui qui le prend renouvelle quoi que ce soit, et de deux téléphones qui scannent le même, l'autre ne change rien. Si `renew` est demandé, il oublie sa propre clé chez lui, comme elle le sera partout après la synchro suivante, en tire une neuve et l'écrit (`renewed_identity`). Puis il relie l'autre. Son verdict `linked` porte en plus `"key": "<sa clé neuve>"` quand il l'a renouvelée, et `"spare": true` quand il a relié la clé de rechange.
      - Celui qui scanne adopte sa clé de rechange quand le verdict le dit (`adopt`) : il oublie d'abord l'ancienne, puis écrit la nouvelle. Si l'écriture rate, l'ancienne reste oubliée, et le prochain appairage en tire une neuve. Il relie ensuite la clé neuve de l'autre, ou celle du QR.
      - Un `key` ou un `spare` qu'il n'a pas demandé est `Broken` : on ne relie pas une clé que personne n'a montrée. Un verdict `linked` sans `key`, alors que `renew` était demandé, vient d'une app qui ne connaît pas le renouvellement, et finit `Older`.
      - La fin de l'ouverture donne la clé sous laquelle l'autre est relié (`End::Opened { channel, peer }`), et non celle de la poignée de main, qui était peut-être l'ancienne : la synchro qui suit tourne avec la nouvelle (règle 33).

      | Cas | Celui qui scanne (P) | Celui qui répond (C) |
      | --- | --- | --- |
      | Retirés l'un de l'autre | `renew` et une clé de rechange, qu'il adopte | prend la clé de rechange, renouvelle la sienne |
      | P a retiré C | `renew`, garde sa clé | renouvelle sa clé, relie P par la sienne |
      | C a retiré P | une clé de rechange, qu'il adopte | prend la clé de rechange, garde sa clé |
      | P a perdu « Mes appareils », C l'a oublié | relié à aucun autre : une clé de rechange, qu'il adopte | prend la clé de rechange |
      | QR d'un inconnu, P relié à d'autres | ni `renew` ni clé de rechange, et un `forgotten` n'est pas cru | — |
24. **Trois verrous, jamais deux à la fois** : la clé, l'invitation et « Mes appareils », chacun pour lui seul, et aucun avec ceux de la bibliothèque. Ce qui en demande deux lit l'un, le relâche, puis prend l'autre : renouveler la clé lit « Mes appareils » avant de prendre celui de la clé, et le message 3 relâche l'invitation avant d'écrire dans « Mes appareils ». Un message 3 qui arrive entre les deux peut donc relier un appareil oublié au même instant, ce que `link` refuse : le verdict est alors `forgotten`, et le QR est consommé. Renouveler sa clé après un retrait suit le même ordre : `renewed_identity` et `adopt` oublient l'ancienne clé dans « Mes appareils », relâchent ce verrou, puis prennent celui de la clé.
25. **Le cœur n'ouvre aucun port.** `Opening` prend des messages entiers et en rend, `Opening::receive(&[u8]) -> Step`. Il reste interne : `Connection` (règle 26 et suivantes) l'enveloppe, lui donne les octets du socket et rend ceux à écrire. Elle vit seule (`Send`, `'static`) et garde un `Arc<Session>` : ce qui arrive passe par `Session::receive`, qui seule sait ce que l'enregistreur tient et réveille le pipeline. Le pont la confie aux apps (règle 35).

### Le protocole, que T-124 met en œuvre

26. **Le flux.** Chaque message de la poignée de main, puis chaque trame du canal, est précédé de sa longueur sur 2 octets, gros-boutiste, de 1 à 65 535 : une longueur de 0 est `Broken`, et le tampon d'entrée garde au plus une trame incomplète (65 537 octets). C'est le cœur qui découpe, pas l'app : trois codes de découpage divergeraient. Avec `NTTLINK` et le chiffre, c'est tout ce qu'une version lit d'une autre, donc permanent (règle 20). Les octets clairs des trames forment un flux, coupé en morceaux de 65 519 octets au plus (`CLEAR_BYTES`). La clé du pair vient de la fin de l'ouverture (`End::Opened`) : c'est celle sous laquelle il est relié, qui n'est plus celle de la poignée de main après un retrait (règle 23).
27. **Les messages.** Au-dessus du canal, chaque message s'écrit en clair : `u32` gros-boutiste (la longueur du type et du corps, 16 Mio au plus, refusé au-delà avant toute allocation), `u8` (le type), puis le corps.

    | Type | Nom | Corps |
    | --- | --- | --- |
    | 1 | `Inventory` | JSON : `{"documents":[{"name":"meeting/recorded-1","digest":"<32 chiffres hexadécimaux>"}],"audio":[{"meeting":"recorded-1","tracks":1,"frames":9000}]}` |
    | 2 | `Want` | JSON : `{"documents":["meeting/recorded-1","settings"],"audio":[{"meeting":"recorded-1","from":12}]}`, `from` en secondes |
    | 3 | `Document` | `u16` (la longueur du nom), le nom en UTF-8, puis les octets de `Document::bytes()` |
    | 4 | `Audio` | JSON : `{"meeting":"recorded-1","tracks":1,"from":12,"frames":9000}`. Il ouvre un audio, et ses secondes suivent |
    | 5 | `Second` | Les paquets d'une seconde : trames × pistes × 60 octets, de 1 à 50 trames. Sa place est implicite : `from`, puis +1 à chaque `Second` |
    | 6 | `AudioEnd` | Vide. Il ferme l'audio ouvert |
    | 7 | `Over` | Vide. Il ferme le tour de celui qui envoie |

    - Les noms sont `meeting/<id>`, `deleted/<id>`, `settings` et `devices`. L'identifiant est lu par `MeetingId::new`.
    - **Les champs JSON inconnus sont ignorés, et un nom de document inconnu est sauté** dans un inventaire ou une demande : l'organisation de l'ordinateur (T-125) et l'historique (T-129) ajouteront des noms sans toucher au protocole. Un nom faux dans un `Document`, un type inconnu, un corps qui ne se lit pas ou un ordre inattendu donnent `Broken` : un nouveau type de message demande la version 2 de l'en-tête, car une app plus ancienne ne saurait pas ce qu'elle saute.
    - Le témoin `core/tests/fixtures/exchange-v1.wire` contient un message de chaque type, en clair (des trames chiffrées sous des clés éphémères ne se reproduisent pas). Il se relit et se réécrit à l'octet près, et il est épinglé par son empreinte (`WITNESSES`).
28. **Quatre tours à l'alternat, une synchro par connexion.** Un seul côté envoie en masse à la fois : aucun blocage n'est possible, même si l'app pompe son socket sur un seul fil.

    ```
    celui qui ouvre (O)                              celui qui répond (R)
       ── en-tête, messages 0 à 3, verdict (règles 16 à 25) ──   la même connexion, appairage compris
    Inventory(O)                  ───────────►
                                  ◄───────────      Inventory(R), Want(R)
    Want(O), ce que R a demandé, Over ───────────►
                                  ◄───────────      ce que O a demandé, Over
    ```

    - **Un tour rend tout ce qui attend d'être envoyé, et `more` est vrai exactement quand il en reste.** Le tour où `Opening` finit `Opened` chez O porte déjà `Inventory(O)`, et recevoir `Want(R)` chez O ou `Over` chez R crée tout de suite le début du service : sinon, les deux apps attendraient dans `read()` jusqu'au délai.
    - **Un message hors de son état, ou reçu pendant son propre tour d'envoi, donne `Broken`** : à l'alternat, l'autre se tait.
    - **L'ordre d'envoi d'un tour** : `devices`, `settings`, les `deleted/*`, les `meeting/*`, puis l'audio. La confiance passe d'abord, les suppressions avant les copies, et les réunions avant leur audio.
    - **La sortie est tirée à la demande, donc la mémoire est bornée.** Chaque appel rend au plus 4 trames (`MOST_SENT`, 262 148 octets : 4 × (2 + 65 535)) et `more`. L'app rappelle `receive(&[])` avant de relire son socket. Une liste de toutes les trames d'un audio de deux heures pèserait 22 à 43 Mo.
    - **Chaque côté sert ce qu'il lit sur le disque au moment de servir.** R sert donc après avoir fusionné ce que O lui a envoyé. Pour une valeur, `merge` étant idempotente et associative (règle 12), O finit avec `merge(O, merge(R, O))` = `merge(O, R)`.
    - **Une connexion rend égal tout ce que les deux tenaient quand elle a commencé**, une copie rencontrée par une suppression comprise : celui qui a la trace demande la copie (règle 30) et apprend ce qu'elle disait (`Trace::took`), l'autre prend la trace. Une réunion supprimée en cours de route, après l'inventaire, est servie comme sa trace. Ce qu'une réception fait écrire à neuf, le `tidy` après des réglages plus courts, les lignes fermées d'un audio effacé, le compte rendu dû, part à la connexion suivante : l'app se reconnecte après un changement (US-103). La simulation vérifie les deux : une connexion après des renommages et des suppressions des deux côtés rend les documents égaux, et une histoire quelconque rend les mêmes noms après une connexion, les mêmes documents après deux.
29. **L'inventaire et l'empreinte.** Chaque document est listé avec son nom et son empreinte : les 16 premiers octets du SHA-256 de `Document::bytes()`, en clair. Jamais le fichier scellé, dont le sel change d'un appareil à l'autre : les mêmes octets sont empreints et envoyés, par une seule fonction. Des documents égaux ont la même empreinte, et ce qui est égal ne part pas.
    - Il exclut la réunion en cours d'enregistrement, son document comme son audio (règle 15), et un document de plus de 16 Mio.
    - Jamais un audio sans sa réunion : un receveur qui n'a pas la réunion demande l'audio avec elle, et lirait, scellerait puis jetterait toutes ses secondes à chaque connexion si le document ne venait pas. L'audio est offert si le `.audio` existe (et pas seulement une partie), si la réunion n'est pas marquée effacée, si elle n'a pas 30 jours selon l'horloge d'ici (la règle `retention::aged`) et si le lecteur scellé s'ouvre et donne ses pistes et ses trames.
    - Le relire tout coûte 21 ms pour 1 000 réunions sur l'ordinateur de Clément (voir « Résultat ») : pas de cache d'empreintes tant que le Pixel ne le demande pas.
30. **Le receveur tire** : il envoie sa `Want`, calculée par une seule fonction de `Library` (`wants`), avec ses propres règles. Elle compare l'inventaire offert à celui que cette connexion a déjà calculé pour elle-même, sans relire les fichiers.
    - `meeting/<id>` est demandé si l'empreinte diffère ou si la réunion est absente d'ici, et si aucun fichier illisible ne l'attend (une app plus récente l'a écrit) et si elle n'est pas en cours d'enregistrement ici. `deleted/<id>`, `settings` et `devices` sont demandés si l'empreinte diffère ou s'ils manquent.
    - **Une réunion sous une trace ici est demandée aussi** : la copie de l'autre dit ce qu'elle avait vu, et la trace le retient. Elle ne reçoit jamais d'audio, car la trace le refuse.
    - L'audio est demandé si la réunion n'a pas été enregistrée ici, s'il n'y a pas de `.audio` ici, si aucune trace ne le refuse, si la réunion gardée ici n'est ni effacée ni vieille de 30 jours, et si la réservation (règle 31) est obtenue. Un `Want` qui demande ce qu'on n'a pas offert n'est pas une faute : on ne sert que ce qu'on peut.
31. **L'audio arrive dans une partie.** Il est écrit dans `<id>.audio.part`, rescellé par `sealed::Writer::append` sous la clé d'ici, et renommé en `<id>.audio` quand le nombre de trames annoncé est atteint, le dossier posé sur le disque ensuite. Un audio écrit directement ressemblerait à un enregistrement arrêté là (ADR 0005), et un troisième appareil le prendrait pour entier.
    - **Un seul écrivain par audio** : le registre `receiving` de `Library` est réservé par la `Want` et relâché par la fin de l'échange (`Claim`, au `Drop`). Un audio déjà réservé par une autre connexion n'est pas demandé cette fois, et le sera à la suivante.
    - **Aucun fichier audio ne reste ouvert d'un appel à l'autre** : le lecteur et l'écrivain sont rouverts à chaque fenêtre d'une trame environ, car `erase_where` ne relâche que le pipeline, et Windows ne renomme pas un fichier tenu. Un `.part` effacé entre deux appels se voit à la réouverture (des secondes inattendues) : on abandonne cet audio, sans erreur.
    - À l'arrivée, `Library::intake` n'ouvre l'entrée que si la réservation est tenue et si la réunion est gardée, écrite (pas dans `behind`), non effacée, non tracée, non enregistrée ici et non vieille de 30 jours. Sinon les `Second` sont ignorées jusqu'à `AudioEnd`. `settle_part` revérifie ces conditions sous `behind` avant de renommer, et supprime la partie si elles ne tiennent plus.
    - `load` supprime un `.part` sans `.notitia`, comme un `.audio` orphelin. `remove` et `erase_audio` suppriment aussi le `.part`, et `erase_where` le couvre : la règle des copies à 30 jours vaut pour les parties (règle produit 5). `Library::audio`, la lecture pour l'app, n'ouvre jamais un `.part`.
32. **La reprise.** `from` vaut les secondes du `.part` s'il a le même nombre de pistes ; sinon la partie est supprimée et `from` vaut 0. Le nombre de trames annoncé doit être atteint : s'il manque des trames à `AudioEnd`, la partie reste pour la connexion suivante. Elle repose sur l'hypothèse du point 8 : une copie entière ne change plus après l'arrêt de l'enregistrement. Le test de reprise coupe le socket en plein transfert, reconnecte, et compare l'audio paquet par paquet.
33. **Le statut du pair se relit avant chaque document appliqué et chaque pièce servie.** Si l'appareil d'en face n'est plus `Linked` (l'utilisateur l'a oublié, ou le « Mes appareils » reçu en cours de synchro), la connexion finit `Refused` (`forgotten`, `unknown` ou `locked`), sans un octet de plus. **Un document illisible** (écrit par une app plus récente, ou abîmé) **ou refusé ici** (fichier illisible) **est sauté, et la synchro continue** : seule une violation du protocole finit `Broken`. Une réunion d'une app plus récente ne doit pas bloquer la synchro pour toujours. **La demande `forgetDevice` d'une app n'oublie qu'un appareil relié ici, jamais celui-ci ni une clé que personne n'a liée** : une app fautive ferait sinon oublier cet appareil par tous les autres à la synchro suivante. L'oubli d'une clé inconnue reste le verdict d'un autre appareil, appris à l'ouverture.
34. **La fin est une valeur**, du JSON pour les apps (`core/tests/fixtures/bridge/connection.json`) :
    - `{"type":"synced","peer":"<clé>","documents":3,"audios":1,"conflicts":[{"meeting":"recorded-1","what":"title","kept":"<appareil>","lost":"<appareil>"}]}` : `meeting` vaut `null` pour les réglages et « Mes appareils ». Des clés, des identifiants et des noms de valeurs, jamais de contenu (règle produit 1). Celui qui répond la rend quand son `Over` est rendu : il ne sait pas si le socket l'a porté.
    - `{"type":"refused","why":"newer|older|forgotten|unknown|expired|broken|locked"}` : le `Refused` de la règle 22, rendu public. Un téléphone qui a oublié l'appareil qu'il compose le reçoit dès le premier tour, avec `forgotten`.
    - `{"type":"cut","opened":true|false}` : le socket fermé avant la fin. Ce qui a été reçu reste, et la partie d'un audio reste pour la reprise. `opened: false` (coupé pendant la poignée de main) dit à US-103 « mauvaise clé visée, essaie la suivante » : avec XK, celui qui répond se tait quand on vise une clé qui n'est pas la sienne. `opened: true` dit « le réseau a lâché, réessaie plus tard ».
35. **La boucle d'une app, et son fil.** Une connexion vit sur son fil, un appel à la fois (`BridgeConnection`, voir ADR 0004). La boucle écrite une fois pour US-103 :

    ```
    c = core.dial(key) | core.join(qr, name) | core.answer()
    t = c.receive([])                       // les premiers octets de celui qui ouvre, rien pour l'autre
    loop { write(t.send); if t.end: shutdownOutput; close; break
           t = t.more ? c.receive([]) : (read() ?: return c.closed()) }
    ```

    - **Une écriture qui échoue est un socket fermé** : l'app appelle `closed()`, et la connexion finit `cut`. Le dernier tour porte déjà sa fin : `synced` dit que cet appareil tient ce que l'autre lui a envoyé, pas que l'autre a reçu le sien. L'autre le dit par sa propre fin.
    - L'app ferme après 30 s sans octet quand `more` est faux, puis appelle `closed()`.
    - Une connexion vivante tient la session, donc le verrou du dossier : rouvrir le cœur pendant ce temps donne `Busy`. Une connexion finie (`end`, `closed()` ou une panique du cœur) ne tient plus rien, même si l'app ne la lâche qu'au passage du ramasse-miettes : l'app ferme ses connexions vivantes avant de rouvrir.
    - Le cœur ne rend jamais d'erreur à une connexion. Une panique du cœur finit la connexion dans le même appel, dite `{"type":"refused","why":"broken"}`, et elle lâche la session : l'app la lâche à son tour et ne fait plus d'appel. Une exception de l'enveloppe (UniFFI) est lue de la même façon.
    - Sur le téléphone, la boucle est écrite une fois dans le code commun (`carry`, `mobile/shared/.../bridge/LinkSocket.kt`), jumelle de celle de l'ordinateur, et tourne sur un fil d'entrée-sortie, jamais celui des appels au cœur : une synchro avec de l'audio y retarderait un enregistrement. Les 30 s sont celles du socket, en lecture comme en écriture : Java n'a pas de délai d'écriture, et un ordinateur parti du Wi-Fi ferait attendre l'écriture un quart d'heure. Le téléphone n'ouvre une connexion (`join`) qu'une fois le socket ouvert : aucune connexion du cœur sans socket pour la finir.

## Options écartées

| Option | Pourquoi pas |
| --- | --- |
| Un journal d'opérations, l'idée du plan du 17 novembre | Il se garde pour toujours et doit se compacter. Un fichier n'en a pas |
| Automerge ou Loro | Leur format binaire remplacerait le JSON lisible de la version 2, qui est pour toujours, pour environ 1 Mo de plus par app. Ils fusionnent le texte caractère par caractère, ce dont on n'a pas besoin : une réunion n'a qu'un appareil qui enregistre, et l'utilisateur ne change que des valeurs courtes |
| Un appareil maître | Il n'y a pas de serveur, et un ordinateur éteint ne doit rien bloquer |
| Une seule base synchronisée | Dans le cœur, les fichiers font foi |
| Des vecteurs de versions | Des compteurs par appareil à garder et à migrer. Une optimisation possible plus tard, sans changer le format |
| Des arbres de Merkle | Utiles à partir du million de documents, pas du millier |
| Une liste d'appareils propre à chaque appareil | Il faudrait retirer un téléphone volé de chaque appareil, un par un |
| TLS avec des certificats épinglés | `rustls` est refusé, et il faudrait du C, de l'assembleur et des certificats pour rien |
| Une poignée de main maison | Jamais |
| Un code court seul | Six chiffres se devinent hors ligne. Le code court viendra avec SPAKE2, conçu pour lui (T-126) |
| Le réseau dans le cœur | Il ouvrirait le cœur à une crate de socket. Sur iPhone, le multicast brut demande une autorisation qu'Apple accorde sur dossier |
| Un protocole par plateforme | Trois codes qui divergent, exactement ce que le cœur commun empêche |
| Après un retrait, que l'app réessaie avec le même QR une fois sa clé renouvelée (T-151) | Il faudrait changer les apps du téléphone et de l'ordinateur, qui cesse d'écouter dès la première fin. Et la clé de celui qui répond ne se renouvelle pas ainsi : son QR montre l'ancienne |
| Un sixième message pour la clé neuve de celui qui scanne | Il décalerait les tours de `Connection` (règle 28), alors que la clé de rechange tient dans le message 3 |
| Renouveler les deux clés à chaque retrait | Une clé que personne n'a oubliée perdrait pour rien ses liens avec les autres appareils |
| Garder l'ancienne clé pour répondre aux appareils qui la connaissent encore | Deux identités par appareil, chaque message 1 essayé sous les deux, et une date pour oublier l'ancienne. À reprendre si le cas pèse un jour |
| Écrire la clé de rechange avant de l'offrir | Il faudrait un second fichier de clé, à nettoyer quand elle n'est pas prise, pour un échec d'écriture que l'utilisateur répare en retirant une entrée |
| Croire tout appareil qui dit `forgotten` | Un QR hostile ferait oublier sa clé à un appareil relié à d'autres, et la synchro répandrait l'oubli |
| QUIC, Bluetooth, Wi-Fi Direct, WebRTC | Dans l'ordre : interdit et démesuré ; trop lent pour 10 Mo d'audio par heure ; Android seul et instable ; un serveur de signalisation |
| Envoyer le fichier `.audio` tel quel | Il est scellé par la clé de l'app, qui ne sort pas |
| Un chemin d'écriture à part pour le lien | Deux propriétaires pour les mêmes fichiers |
| Laisser chaque appareil transcrire | Deux textes rivaux pour les mêmes secondes |
| Une durée de l'audio propre à chaque appareil | La synchro rendrait un audio effacé |
| Exiger la même version partout | Un téléphone pas encore mis à jour couperait le lien |
| Noise XX pour l'appairage | La clé de celui qui répond passerait sur le fil, et le QR ne serait vérifié que par le secret. XK donne le même nombre de messages, et la clé du QR est vérifiée par le chiffrement lui-même |
| Noise IK | La clé de celui qui ouvre part dès le message 1, avant que celui qui répond ait prouvé la sienne |
| Un résolveur de chiffrement à nous | `snow` 0.10.3 réduit à quatre fonctions tourne déjà sur nos crates. Écrire un résolveur serait du code de chiffrement à nous, pour rien |
| La version lue dans la poignée de main chiffrée | Le plus ancien ne saurait pas qu'il doit se mettre à jour : il verrait un échec de déchiffrement. L'en-tête en clair est le prologue, donc authentifié |
| Oublier un appareil par son identifiant `device` | Le même appareil refait une clé et revient. La clé fait l'identité, `device` ne sert qu'à dire où une réunion a été enregistrée |
| Un registre pour l'oubli | Un appareil volé se réinscrirait en forgeant une date plus récente |
| Tirer la clé au premier lancement | Chaque installation écrirait une clé, même celle qui ne se reliera jamais, et un inconnu qui ouvre une connexion en ferait tirer une |
| Une invitation sur le disque | Un secret qui survit au lancement est un secret qu'on peut lire plus tard |
| Un canal qui reprend après une trame refusée | Ce qui suit une trame falsifiée n'est pas plus cru que celle-ci |
| Assouplir `multiple-versions` | Deux copies du chiffrement dans l'app |
| Un format d'export à part | Deux chemins d'import |
| Une seule date « vu jusqu'à » par valeur | Elle perd un renommage sans conflit (point 2) |
| `seen` comme un objet indexé par appareil | Chaque date porte déjà son appareil, qui serait écrit deux fois et pourrait se contredire |
| Se rabattre sur `modifiedAt` pour une valeur sans marque | La modification récente d'une autre valeur ferait gagner une valeur périmée |
| `modifiedAt` tiré de la date de la marque | Deux changements dans la même milliseconde ne changeraient plus `modifiedAt`, que les apps suivent |
| L'horloge gardée dans un fichier à elle | Une écriture de plus à chaque changement, alors que les fichiers disent déjà où elle en était |
| Une horloge que toute date reçue tire en avant | Un fichier de l'an 9999 la bloquerait, et un appareil en 2099 ferait tout dater en 2099 |
| Un `Arc<Library>` dans `Connection`, comme `Opening` (D1) | La réception doit passer par `Session::receive`, et l'inventaire doit exclure `recorder.holding()`, que seule la session connaît. Un trait d'abstraction serait une couche pour rien, puisque la simulation tourne sur de vraies sessions |
| Laisser chaque app découper le flux, ou un en-tête sans longueur (D2) | Trois codes qui divergent, et une version 2 qui allongerait l'en-tête casserait la lecture de la 1 |
| Un message par trame (D3) | Une réunion de deux heures, ou un inventaire de plus de 1 600 réunions, dépasse 65 519 octets |
| Le duplex intégral, ou une connexion gardée ouverte avec des tours répétés (D4) | Deux côtés qui écrivent de l'audio en même temps se bloquent dès que les tampons TCP sont pleins. La connexion gardée demanderait d'arbitrer qui commence, et une reconnexion coûte quelques millisecondes |
| Rendre la liste de toutes les trames (D5) | 22 à 43 Mo pour deux heures d'audio |
| Des vecteurs de versions, ou un cache d'empreintes tout de suite (D6) | Voir plus haut ; le relire tout coûte 21 ms pour 1 000 réunions sur l'ordinateur. Le cache se décidera sur la mesure du Pixel |
| Pousser selon l'inventaire de l'autre (D7) | Les règles du receveur (sa partie d'audio, son horloge, ses traces) vivraient chez l'envoyeur |
| Écrire l'audio reçu directement dans `.audio` (D8) | Une copie coupée ressemblerait à un enregistrement arrêté là, et un troisième appareil la prendrait pour entière |
| Un verrou de fichier pour un seul écrivain (D9) | Deux connexions s'entrelaceraient quand même d'un appel à l'autre |
| Garder les poignées audio ouvertes d'un appel à l'autre (D10) | `erase_where` ne relâche que le pipeline, et Windows ne renomme pas un fichier tenu |
| Vérifier le statut du pair à la poignée de main seulement (D11) | Un « Mes appareils » reçu en cours de synchro, ou l'utilisateur, peut oublier le pair |
| Tout arrêter sur un document illisible (D12) | Une réunion d'une app plus récente bloquerait la synchro pour toujours |
| Accepter tout type de message inconnu (D13) | Une app plus ancienne ne saurait pas ce qu'elle saute |
| Tout le pont en JSON, une exception au constructeur, ou s'arrêter à l'objet UniFFI (D14) | Les trames sont des octets, comme le son. Deux chemins d'échec dans chaque app. US-102 aurait dû toucher au pont |

## Résultat

Mesuré le 2 décembre 2026 sur le portable de l'ADR 0005, pour T-131 :
- Une marque sans `seen` pèse environ 85 octets avec un identifiant d'appareil UUID, et environ 70 de plus par appareil vu. Le témoin passe de 646 à 1 032 octets avec ses cinq marques.
- Les décodeurs de la date, de la marque et de la réunion marquée encaissent 10⁶ cas de dégâts chacun, sans panique : 0,8 s en release pour les deux tests. Tout ce qu'ils lisent se réécrit et se relit à l'identique.
- 8 fils qui tirent chacun 1 000 dates à la même heure en obtiennent 8 000 différentes.
- Les tests prouvent chaque invariant : l'heure qui recule, le compteur plein, une date reçue très en avance, un fichier de l'an 9999, une heure d'avant 1970, la fin de l'an 9999, une valeur marquée en 2099 par un autre appareil puis renommée ici, l'horloge après un redémarrage.

Mesuré le 2 décembre 2026 sur l'ordinateur de Clément, pour T-132 :
- Une trace sans marque pèse 84 octets avec un identifiant d'appareil UUID, plus la marque de chaque valeur et son nom, et 80 de plus scellée. Le témoin, deux marques et des appareils au nom court, fait 242 octets en clair et 322 scellé.
- La simulation fait vivre trois bibliothèques réelles, chacune avec son dossier, sa clé et son heure : le téléphone à l'heure, l'ordinateur trois jours en avance, la tablette en 1970. Chaque histoire compte 60 pas : modifier, supprimer, choisir, enregistrer, écrire un compte rendu, envoyer tout de suite ou plus tard, en double, et relancer.
- Un oracle tenu à part du code sait ce que chaque appareil et chaque trace connaît. Chaque copie refusée et chaque trace reçue doit dire exactement les valeurs qu'il prévoit. À la fin, chacun envoie tout à tous : les mêmes réunions, les mêmes traces, les mêmes réglages, aucune réunion supprimée dans une liste, et pareil après un relancement.
- 300 histoires passent à chaque test. La longue course, `NOTITIA_CASES=20000 cargo test --release -p notitia link::history`, passe en 84 s.
- Avec une seule date par appareil dans la trace, la longue course échoue au cas 2 560 : une action cochée sur un autre appareil serait perdue sans conflit. Un test unitaire prend ce cas à chaque fois. Les actions de deux comptes rendus mêlées dans une trace sont prises par un autre test unitaire : aujourd'hui, une réunion n'a qu'un compte rendu écrit, et le hasard n'y arrive presque jamais.

Mesuré le 3 décembre 2026 sur l'ordinateur de Clément, pour T-133 :
- `recordedOn` pèse environ 52 octets avec un identifiant d'appareil UUID, dans le fichier et dans chaque événement `changed`, que les apps ignorent. Le témoin `meeting-v2-recorded.notitia` se relit et se réécrit à l'octet près, et les autres témoins gardent leurs octets.
- La simulation de T-132 compte maintenant l'audio : un fichier factice par réunion, qui voyage avec elle vers un appareil qui ne l'a pas encore, une étape de `tidy` sur n'importe quel appareil, et un saut de 31 jours pour tous. Seul le téléphone enregistre, entend et écrit un compte rendu : les mêmes demandes faites à un autre appareil sont tirées au hasard, et doivent laisser la réunion telle quelle.
- À la fin, après un second tour de `tidy` et de tout envoyer à tous, aucun appareil ne garde l'audio d'une réunion marquée effacée, ni une copie de plus de 30 jours selon son horloge, et toute marque `recording` porte l'appareil qui a enregistré. Les copies sont aussi vérifiées avant que le téléphone ne marque quoi que ce soit : elles partent à 30 jours sans lui.
- 20 000 histoires passent en 169 s (`NOTITIA_CASES=20000 cargo test --release -p notitia link::history`).
- Chaque règle a été retirée pour voir échouer la simulation, dès les sept premiers des 300 cas de chaque test : sans la règle des copies à 30 jours, sans celle des réunions marquées, sans le refus des écritures d'un autre appareil. Le réveil du traitement à la réception et le `tidy` après un « effacé » reçu sont pris par des tests de la session, car la simulation appelle `Library`, non `Session`.

Mesuré le 3 décembre 2026 sur l'ordinateur de Clément, pour T-123 :
- La poignée de main et le canal : X25519, ChaCha20-Poly1305 et SHA-256, vérifiés contre la clé d'Alice de la RFC 7748 (section 6.1). `snow` ne vient avec aucune crate de plus à compiler que `curve25519-dalek` et ses aides : `cargo deny` (`multiple-versions = "deny"`) passe sans doublon. Le `Cargo.lock` grandit de 448 lignes, car il liste aussi les crates des fonctions que `snow` n'active pas chez nous (`p256`, `blake2`, `getrandom` 0.2 et d'autres) : aucune ne se compile (`cargo tree -i` ne trouve aucun chemin), et la liste ne grandit que du côté du fichier.
- Quatre fichiers de témoins, épinglés par leur empreinte (ADR 0009) : la clé d'Alice de la RFC pour `link-v1.json`, scellée une fois par `key(1)` dans `link-sealed-v1.key`, et « Mes appareils » (deux reliés, un oublié, une marque) dans `devices-v1.json` et `devices-sealed-v1`. Tous se relisent et se réécrivent à l'octet près.
- Les tests de l'ouverture font vivre deux, puis trois bibliothèques réelles, chacune avec son dossier, sa clé et son heure : un appairage, un lien entre reliés, un inconnu, un oublié, une clé forgée, un QR utilisé deux fois, un autre secret, un QR de 5 minutes et une milliseconde, un verdict perdu, l'oubli qui voyage d'un appareil à l'autre et l'emporte, l'en-tête d'une version plus récente ou plus ancienne, et aucun octet qui nomme un appareil dans ce qui passe en clair. Un bit changé à n'importe quel octet des messages 0 à 3 ne relie rien. Le verdict, dernier message, n'est pas du nombre : celui qui répond a déjà relié l'autre, et un verdict abîmé est un verdict perdu, que la règle 23 répare.
- 300 histoires de trois appareils qui relient, renomment, oublient et se fusionnent dans tous les ordres : la fusion est commutative, associative et idempotente, une clé oubliée n'est jamais reliée, et une clé reliée et jamais oubliée le reste.
- Trois règles ont été retirées, après la relecture, pour compter les tests qui échouent : l'oubli qui ne retire plus des reliés (quatre tests échouent), l'invitation qui ne se consomme pas (quatre) et ce que l'on sait de la clé de celui qui ouvre, non vérifié entre appareils reliés (cinq).
- Les deux défauts bloquants de la relecture ont chacun leur test, écrit avant la correction et vu échouer : un en-tête ou un verdict d'une version plus récente (dix cas) et un QR inconnu qui dit `forgotten`.
- Les décodeurs de la clé et de « Mes appareils » et les deux tests d'octets coupés ou abîmés de la poignée de main encaissent 10⁶ cas de dégâts chacun, sans panique : 17 min en release. Les deux tests d'octets de l'ouverture (un message coupé ou abîmé à chaque étape, et le texte du QR) en encaissent 10⁵ : 3 min 34 s.
- La bibliothèque du cœur pour arm64 en release (`libnotitia_core.so`, après `strip`) passe de 4 277 320 à 4 348 408 octets (+71 Ko, +1,7 %), alors que rien n'appelle encore le lien : le compilateur retire le code mort, et seul ce que la session touche reste (T-124 branchera le reste, à remesurer).
- 20 000 cas de la longue course en release (`NOTITIA_CASES=20000 cargo test --release -p notitia --lib -- opening:: secret::noise library::devices library::identity library::pairing`) passent en 44 s.

Mesuré le 4 décembre 2026 sur l'ordinateur de Clément, pour T-124 :
- Le protocole : un `Connection` par appareil, deux appareils dans le même processus, un fil chacun (`cargo run --release --example linking`). La première synchro de 100 réunions et de deux heures d'audio (21,7 Mo écrits) prend 0,19 s, soit environ 116 Mo/s d'audio, deux côtés compris. La suivante, sans rien à dire, prend 3 ms et écrit 15 735 octets (les deux inventaires, les demandes et les fins). Le pic de mémoire du processus entier, les deux appareils et leur audio compris, est de 42 Mo : un audio ne se charge jamais en entier.
- Mille réunions : la première synchro prend 0,05 s. La suivante, sans rien à dire, prend 21 ms (la meilleure de cinq) et écrit 152 Ko : l'inventaire de chaque côté et la demande vide. Le relire tout ne coûte donc que 10 ms par côté ici. **Le seuil des 2 s sur le Pixel pour créer l'issue « cache d'empreintes » n'est pas mesuré** : aucun téléphone n'était branché. Il se mesure par `cargo ndk` et `adb`, comme `opening`.
- La simulation fait vivre de 2 à 5 vraies sessions, chacune avec son dossier, sa clé et son heure (à l'heure, trois jours en avance, ou en 1970), menées comme la boucle d'une app à un seul fil. Chaque histoire compte 80 pas : renommer, supprimer, choisir la durée, `tidy`, avancer de 31 jours, relancer un appareil, ouvrir une connexion, livrer un morceau de 1 à 4 096 octets ou le reste, couper un socket. Un blocage (les deux bouts attendent, rien n'est en route) est une faute. À la fin, trois tours de connexions entre chaque paire, un `tidy` partout, deux tours de plus : les mêmes documents partout, le même audio paquet par paquet partout où il doit être, aucune partie laissée, aucun audio d'une réunion effacée, aucun tour de plus de `MOST_SENT`, aucune connexion de plus de 5 000 appels, et le même résultat après un relancement.
- 100 histoires passent à chaque test (50 s en debug). La longue course, `NOTITIA_CASES=5000 cargo test --release -p notitia connection::history`, passe en 214 s, la propriété de la règle 28 comprise.
- Les décodeurs neufs encaissent 10⁶ cas de dégâts chacun sans panique : le flux et les messages en moins de 1 s ensemble, un `Exchange` de chaque côté (le témoin et une conversation entière, abîmés) en 60 s en release (`NOTITIA_CASES=1000000 cargo test --release -p notitia damaged`).
- Dix règles ont été retirées une à une pour voir échouer les tests : la longueur lue en petit-boutiste, la demande sans comparer les empreintes, la borne de la fenêtre audio, `from` toujours à 0, le filtre de la réunion en cours d'enregistrement, la règle des 30 jours, la réservation de l'audio, le contrôle du statut du pair, l'inventaire hors du tour qui ouvre le canal et l'arrêt en `Broken` sur un document illisible. Chacune est prise par au moins un test.
- La bibliothèque du cœur pour arm64 en release (`libnotitia_core.so`, après `strip`, telle que Gradle la construit) fait 4 915 064 octets, contre 4 348 408 à la fin de T-123 : +566 Ko (+13 %), le protocole étant désormais appelé par la session et le pont.

Vérifié le 12 décembre 2026 sur l'ordinateur de Clément, pour T-151 :
- Les tests de l'ouverture font vivre deux ou trois vraies bibliothèques et couvrent chaque cas de la règle 23 : retirés l'un de l'autre, retiré d'un seul côté (dans les deux sens), « Mes appareils » perdu puis oublié, un appareil relié à aucun autre. À chaque fois, un seul scan relie les deux, seules les clés oubliées changent, les anciennes sont refusées des deux côtés, `dial` passe dans les deux sens, et tout tient après un échange de « Mes appareils » et un relancement. Un troisième appareil qui ne connaissait que l'ancienne clé n'obtient rien, puis apprend la nouvelle par « Mes appareils ». Deux scans du même QR après un retrait n'en relient qu'un, et lui seul renouvelle quoi que ce soit. Le test « rien en clair » couvre aussi l'appairage après un retrait.
- Deux vrais cœurs, par le pont et le socket d'Android (`RustLinkTest`) : deux appareils retirés l'un de l'autre, puis un téléphone retiré par l'ordinateur seul, se relient chacun par un nouveau QR, puis se synchronisent par leurs nouvelles clés.
- Six règles ont été retirées une à une pour compter les tests qui échouent : le `heeds` des appareils oubliés (quatre), celui de l'appareil relié à aucun autre (trois), la clé de rechange prise par celui qui répond (six), son adoption (cinq), le renouvellement de celui qui répond (cinq) et le refus de ce qui n'a pas été demandé (un).

## Conséquences

**Ce qu'on gagne.**
- Deux appareils qui changent deux valeurs différentes les gardent toutes les deux, et un conflit sur la même valeur se voit au lieu de se perdre.
- Aucune version de format ne monte, et aucune app ne change pour lire une réunion marquée.
- Le lien entier se teste entre deux cœurs, sans réseau, avant la moindre interface.

**Ce qu'on paie.**
- Environ 85 octets par valeur marquée, dans le fichier et dans chaque événement `changed`, que les apps ignorent.
- Un appareil en avance tire l'horloge des autres d'un jour au plus, pendant un jour au plus.
- À la dernière milliseconde de l'an 9999, compteur plein, une écriture ne bat plus la valeur qu'elle remplace.
- `snow` 0.10.3 ne dépend pas de `zeroize` : les copies de clés qu'il tient en interne ne sont pas effacées à leur fin. Celles que nous tenons le sont. Les effacer demanderait notre propre poignée de main, ce qu'on s'interdit (« Une poignée de main maison : jamais »).
- Un appareil relié et compromis, un téléphone volé déverrouillé avant d'être oublié, peut oublier tous les autres, et tous doivent alors se renouveler : c'est le même pouvoir qu'il a déjà de supprimer toutes les réunions par leurs traces (règle 14).
- Avec XK, le téléphone essaie ses clés connues sur chaque appareil trouvé : une seule, en général. Si un jour il en faut plusieurs, l'annonce DNS-SD portera un indice que seuls les appareils reliés reconnaissent (US-103). `cut` avec `opened: false` dit déjà « essaie la suivante ».
- Une connexion tient la session du cœur, donc son verrou de dossier : rouvrir le cœur pendant qu'elle vit est `Busy`. L'app ferme ses connexions avant (règle 35).
- Un appareil qui change de clé après un retrait (règle 23) est un appareil neuf pour les autres tant qu'ils ne l'ont pas appris. Ils l'apprennent par « Mes appareils » de celui avec qui il s'est relié, à leur prochaine synchro avec un appareil qui la tient, et refusent l'ancienne. Celui qui ne le joignait que par l'ancienne clé ne le joint plus : un téléphone relié au seul ordinateur qui vient de renouveler la sienne, ou un ordinateur qui ne connaissait que l'ancienne clé d'un téléphone, puisque deux ordinateurs ne se parlent pas. Il scanne un nouveau QR, ce qui marche toujours (règle 23). Le retrait le voulait déjà : l'ancienne clé est refusée partout.
- Qui a le secret du QR peut faire renouveler la clé de l'appareil qui le montre. C'est moins que de se faire relier, ce que ce secret permet déjà.
- Une clé de rechange reliée par l'autre, puis perdue parce qu'elle n'a pas pu être écrite, reste dans « Mes appareils » sans que personne ne la tienne : l'utilisateur retire cette entrée, et le prochain scan relie le téléphone avec une clé neuve.
- Un téléphone qui a perdu « Mes appareils » mais reste relié à un autre appareil ne croit pas un ordinateur qu'il ne connaît plus : s'il a été oublié, il ne s'y relie qu'après s'être relié de nouveau à un appareil qui le connaît encore, dont le document ramène l'ordinateur.
- Une synchro par connexion : l'app se reconnecte pour la suivante, ce qui coûte quelques millisecondes. Une connexion gardée ouverte demanderait d'arbitrer qui commence.

**Ce qui reste ouvert.**
- La fusion et la réception sont écrites (T-122, T-132) et le lien les appelle par la session (T-124). L'ordinateur ouvre le premier socket (T-150) : il écoute tant que son QR vit, sur l'adresse de sa route par défaut. Les lois de la fusion sont prouvées par 2 000 histoires de trois appareils à chaque test. Sa longue course, `NOTITIA_CASES=200000 cargo test --release -p notitia history`, passe en 5 min 40 s sur l'ordinateur de Clément (le 2 décembre 2026).
- Les traces ne sont jamais ramassées : une par réunion supprimée, quelques centaines d'octets. « Mes appareils » (T-123) dira quand chaque appareil relié a la sienne, et permettra de les retirer.
- Qui a enregistré une réunion tient à l'identifiant de l'appareil, tiré une fois par installation. Si le fichier `device` était tiré de nouveau, ce que seul un fichier laissé vide par l'app Kotlin provoquait, les réunions déjà nommées compteraient comme des copies : jamais entendues, et leur audio effacé à 30 jours sans marque.
- Une réunion qu'une app plus ancienne ne sait pas lire, qui viendra après une montée de format : son document est offert puis sauté à la réception (règle 33), et son audio serait redemandé à chaque synchro. L'alternat ne permet pas de dire « stop » à l'envoyeur en cours de tour, et aucun format plus récent n'existe encore : à régler avec la première montée de format (le receveur se souviendra de ce qu'il a sauté).
- Le cache d'empreintes : à décider sur la mesure de 1 000 réunions sur le Pixel (seuil de 2 s), jamais avant. Une connexion gardée ouverte, pour ne pas se reconnecter : si le temps de connexion pèse un jour.
- L'écran de « Mes appareils » : fait sur l'ordinateur (T-150) et sur Android (US-102), sur l'événement `devices` et la demande `forgetDevice`. Sur iPhone avec T-128.
- Le QR et l'appairage : l'ordinateur affiche le QR, écoute tant qu'il vit et sert la connexion sur son fil, avec le délai de 30 s (T-150, `desktop/host/src/link.rs`). Le téléphone Android scanne (CameraX et ZXing, sans service Google, puisque le QR porte le secret), demande la caméra et, depuis Android 17, le réseau local, puis se connecte à l'adresse du QR, écrite en chiffres et jamais cherchée par son nom (US-102, `AndroidLink.kt`). DNS-SD, l'écoute permanente, les moments de connexion, l'état affiché et les conflits dits à l'utilisateur : US-103 (#63), qui note ici le débit de l'audio et la mémoire du téléphone pendant un transfert réel.
- L'organisation de l'ordinateur dans le cœur : T-125 (#329). L'envoi par fichier : US-101 (#54).
- Plus tard : le code court par SPAKE2 (T-126, #330), la synchro en arrière-plan (T-127, #331), le transport sur iPhone (T-128, #332), l'historique des recherches (T-129, #333), l'ordinateur qui calcule pour le téléphone (T-130, #334).
- La clé `speakers`, posée quand l'utilisateur pourra nommer les voix.
