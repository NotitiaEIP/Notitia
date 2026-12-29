# ADR 0018 : les modèles que le cœur fait tourner

| | |
| --- | --- |
| Statut | Proposée le 28 novembre 2026, acceptée à la fusion de sa PR |
| Modifiée | Le 1er décembre 2026 par T-116 (#305) : la clé d'un modèle garde le nom de son fichier, plus son dossier. Le 9 décembre 2026 par T-105 (#285) : le contrat s'étend au texte, et les modèles choisis pour entendre et pour écrire restent tous deux en mémoire d'un pas à l'autre ([ADR 0026](0026-llama.md)) |
| Proposée par | Clément |
| Relue par | Alexandre pour le cœur |
| Tâche d'origine | T-83 (#248). Le moteur retenu est dans l'[ADR 0019](0019-whisper.md) |

## Contexte

Jusqu'ici, le cœur ne connaissait que des moteurs **prêtés par l'app** (ADR 0010, point 6) : la gateway, en debug. Une release Android n'avait donc aucun moteur, l'ordinateur de Nathan (T-48) non plus, et rien ne transcrivait en mode avion.

Un modèle que le cœur fait tourner lui-même ne ressemble pas à un moteur prêté :
- **il tourne dans la mémoire de l'app.** Une `abort()` de sa bibliothèque, une instruction que le processeur ne connaît pas ou un manque de mémoire tuent l'app, sans erreur à attraper. Le traitement reprendrait alors au même appel à chaque lancement (ADR 0012, point 1), et l'app ne resterait jamais ouverte ;
- **il pèse des centaines de mégaoctets**, et met des secondes à se charger ;
- **son fichier vient d'ailleurs** (un store, un téléchargement, un `adb push`) : il peut manquer, être tronqué, ou ne pas être un modèle.

## Décision

### Le contrat (`core/src/engine/compiled.rs`)

1. **Un runtime, puis un modèle.** `SpeechRuntime` dit son nom (`whisper`), la version de sa bibliothèque et le son le plus long qu'il prend. Il sait vérifier un fichier vite (`check`), puis le charger (`load`) en un `SpeechModel` qui transcrit. Le texte (llama.cpp) suivra la même forme dans T-105.
2. **Les runtimes de ce build et de ce processeur** (`Runtimes::built_in`). Whisper n'y est que si le cœur est compilé avec la feature `whisper` et que le processeur a les instructions avec lesquelles ggml l'a été (ADR 0019). Les tests injectent un faux runtime.
3. **L'offre nomme le modèle par son runtime, son fichier et le build de l'app** : `{"kind":"speech","name":"whisper-small-q5_1","runtime":"whisper","model":"/data/…/ggml-small-q5_1.bin","build":"42-1764460800000"}`. Sur Android, `build` vaut le versionCode et l'heure de la dernière installation : il change à chaque mise à jour, même d'un APK de debug qui garde son versionCode. Sur l'ordinateur, la version de l'app et la date de son exécutable, que chaque installation récrit. La fonction `offer` du pont ne change pas, et Kotlin n'a rien à trier : il ajoute ses modèles à ses moteurs.
   - **Refusée en entier**, comme toute faute de l'app (ADR 0010, point 7) : `runtime`, `model` ou `build` sans les deux autres, mêlés à `remote`, `longestMs`, `context` ou `reply`, un `runtime` ou un `build` vide ou de plus de 64 caractères, un `model` vide, de plus de 4 096 octets ou qui tient un octet nul. Chaque entrée est lue champ par champ puis vérifiée : un enum sans étiquette lirait en douce une entrée ambiguë comme un moteur prêté.
   - **Refusée seule, et dite** : une entrée que cet appareil ne fait pas tourner. Ce n'est pas une faute : l'iPhone n'a pas whisper, un vieux téléphone n'a pas dotprod, et le texte attend T-105. Le reste de l'offre tient.
   - **Un chemin relatif ou introuvable** est `missing` à la vérification, jamais refusé à la lecture : « absolu » ne veut pas dire la même chose sous Windows, et le même témoin passe sur les trois systèmes.
4. **Les refus sont dits avec les moteurs.** L'événement `engines` gagne `refused: [{"kind","name","why"}]`, toujours écrit, où `kind` est la sorte du modèle, comme dans l'offre (ajouté par T-181, #456), et `why` vaut `unsupported`, `missing`, `unreadable`, `failed` ou `crashed`. Les trois premiers sont trouvés à l'offre, avant l'annonce : l'app connaît le refus dès son offre, pas à la première réunion. Un fichier qui passe `check` mais ne se charge pas est refusé au chargement, et l'annonce suit : `unreadable` si la bibliothèque ne le lit pas, `failed` si elle le lit sans pouvoir l'ouvrir, faute de mémoire le plus souvent. Les deux tiennent jusqu'à l'offre suivante, jamais une fenêtre : réessayer à chaque fenêtre relirait des centaines de mégaoctets pour rien. Un moteur refusé n'est plus choisi : le suivant de sa sorte prend le relais (la gateway en debug), ou il ne reste rien, et la carte dit « En attente d'un modèle ».
5. **La clé d'un modèle** : le runtime, sa version, le build de l'app, le nom du fichier, sa taille et sa date. Un fichier livré à nouveau, une bibliothèque ou une app mise à jour en donnent une autre, et effacent ce que la garde savait du précédent : un modèle refusé `crashed` est retenté après chaque mise à jour de l'app, la seule façon pour l'utilisateur de le récupérer sans réglage. Le dossier n'en fait pas partie : une AppImage monte le modèle de son installateur dans un autre dossier à chaque lancement, et la garde y perdrait ce qu'elle sait, jusqu'à laisser un modèle fermer l'app à chaque ouverture. Une clé lue dans un fichier `call` d'avant le build ou le nom du fichier ne ressemble à aucune nouvelle.

### La mémoire

6. **Un seul modèle du cœur en mémoire** (`Resident`), partagé par tous les catalogues. Charger un autre modèle rend d'abord l'ancien : le pic vaut le plus gros des deux, jamais leur somme. Une nouvelle offre du même fichier réutilise celui qui est chargé.
7. **Seul le fil du traitement le touche.** Une offre, faite sur le fil principal de l'app, ne charge rien et n'attend jamais une transcription. Le chargement est un pas explicite du traitement, gardé (point 10). Un moteur compilé sans modèle chargé rend `Failed`, et un test prouve que le traitement n'y arrive jamais.
8. **Le modèle est rendu dès qu'il ne sert plus** :
   - à chaque pas, si le moteur choisi n'est plus le sien (une offre qui retire whisper en pleine réunion) ;
   - au repos sans enregistrement, **avant** que le fil se dise inactif : quand `settled()` rend la main, la mémoire est rendue ;
   - après une panique pendant un appel, son état n'étant plus sûr.

   Pendant un enregistrement, il reste d'une fenêtre à l'autre : une seule lecture du fichier pour toute la réunion.
9. **Un arrêt coupe le chargement et le calcul.** Le `Stop` de l'appel est posé avant le chargement et sert aux deux. Un chargement arrêté rend `Load::Stopped`, jamais pris pour un fichier illisible.

### La garde (`core/src/pipeline/guard.rs`)

10. **Avant chaque appel d'un modèle du cœur, le fil écrit ce qu'il va faire** dans le fichier `call` du dossier des réunions, puis l'efface au retour : `Load {modèle}` ou `Hear {modèle, réunion, bord}`. Un lancement qui le trouve sait que l'app est morte pendant cet appel. Le bord suffit comme clé, puisque depuis un bord les fenêtres sont les mêmes (ADR 0011, point 4) ; le son de la fenêtre ne conviendrait pas, car un enregistrement coupé par la mort de l'app a perdu ses dernières secondes.
    - **Le fichier** est écrit à côté puis renommé, sans `fsync` : une app tuée garde le cache du noyau, et un renommage n'est jamais à moitié fait. Il tient la version, l'appel en cours, et deux listes bornées à 16 (les fautes par appel et par modèle, les plus anciennes partant d'abord). Une sorte d'appel inconnue, celle d'une app plus récente, est gardée telle quelle. Un fichier abîmé compte comme vide.
    - **Si l'écriture échoue, l'appel n'est pas fait** : la réunion est mise de côté jusqu'au prochain lancement, comme une réunion qu'on ne peut pas écrire. Le cœur ne prend jamais ce risque sans filet.
    - **Si l'écriture échoue au retour de l'appel**, ou après un jugement (un disque plein), le fichier est supprimé : un fichier qui dit encore un appel en cours serait jugé comme un plantage au lancement suivant, ou un même appel jugé deux fois. Ce que la garde a compté reste en mémoire, et s'écrit en entier avec l'appel suivant.
    - Seuls les appels compilés sont gardés : un moteur prêté tourne hors de la mémoire du cœur.
11. **La cause de l'arrêt compte.** L'app dit comment son processus précédent s'est terminé, par la demande `{"type":"exited","cause":"crash"|"memory"|"other"}`, juste après `open` et avant son offre. Android le sait (`ApplicationExitInfo`, API 30 et plus) : une app glissée hors de l'écran ou tuée en arrière-plan ne doit pas passer pour une faute du modèle. Sans demande (iPhone, ordinateur, Android avant 11, ou cause inconnue), l'arrêt compte comme un plantage : c'est le côté sûr, et un ordinateur tue rarement ses apps. L'app de bureau se ferme d'ailleurs proprement quand le système l'arrête, appel stoppé et fichier `call` effacé : `WM_ENDSESSION` sous Windows (Tauri), `SIGTERM`, `SIGHUP` ou `SIGINT` sous Linux. Il n'y reste qu'une coupure de courant ou un `kill -9`. Une app tuée par Android pour le processeur ou la mémoire qu'elle prenait (`REASON_EXCESSIVE_RESOURCE_USAGE`) compte aussi comme un plantage : c'est le modèle qui les prenait. Un ANR vient du fil principal, jamais du modèle : `other`. La demande ne change aucune réunion ; elle est jugée au premier appel compilé, qui relit la cause encore en attente : le fil a pu lire son réveil avant la demande, puis le catalogue après l'offre qui la suit.

    | Cause | Appel `Hear` | Appel `Load` |
    | --- | --- | --- |
    | `crash`, ou inconnue | une faute à l'appel, une au modèle | une faute au modèle |
    | `memory` | rien : le système a tué l'app en arrière-plan | une faute au modèle : un modèle trop gros pour l'appareil tuerait l'app à chaque ouverture |
    | `other` | rien | rien |

12. **Une panique pendant un appel compilé** compte comme un plantage : le jeton de la garde la note en se détruisant. Le `catch_unwind` du traitement met la réunion de côté jusqu'au prochain lancement (ADR 0012, point 6) et rend le modèle. Il n'y a pas de second `catch_unwind` dans l'adaptateur.
13. **Les seuils** :
    - **un appel qui a tué l'app deux fois n'est pas fait une troisième** : la fenêtre est écrite non entendue, une ligne sans texte, et la réunion avance ;
    - **trois fautes de suite d'un modèle, sans un appel réussi entre deux, le refusent `crashed`** jusqu'à une autre clé. Un défaut qui ne tient pas au son (un fichier qui abat la bibliothèque, une instruction absente) coûterait sinon deux plantages à chaque fenêtre ;
    - **un appel ou un modèle suspect, une faute au moins, n'est jamais repris pendant un enregistrement** : sa réunion attend que l'enregistrement s'arrête, pour qu'un second plantage ne coupe pas la nouvelle réunion ;
    - **un appel réussi efface les fautes** de cet appel et de son modèle.
14. **Une seule session vivante par dossier**, ce que le cœur supposait déjà : deux sessions se partageraient le fichier `call`.

### L'ordre des verrous

15. **Annonce, puis catalogue, puis réveil du fil.** `Engines` tient seul l'état des moteurs : le catalogue en vigueur, le verrou d'annonce, le modèle en mémoire, les runtimes et les modèles refusés `crashed`. Le dernier `engines` annoncé est toujours celui en vigueur, quel que soit le fil qui l'annonce (une offre de l'app, un refus trouvé par le traitement). `Resident` n'est jamais tenu avec un autre verrou, ni pendant une annonce. Une annonce n'est jamais faite sous le verrou d'une réunion, du fichier `call` ou du réveil. L'écouteur ne demande rien au cœur (ADR 0004), pas même depuis un fil qu'il attend.

## Options écartées

| Option | Pourquoi pas |
| --- | --- |
| Faire tourner le modèle dans un processus à part | Le son passerait par un canal entre processus, il faudrait deux cœurs sur Android et un service de plus, et l'iPhone ne permet pas à une app de lancer un processus |
| Vérifier l'empreinte du fichier à chaque lancement | Lire un fichier de 190 Mo à 550 Mo à chaque ouverture. La livraison vérifie déjà ce qu'elle pose (ADR 0019) |
| Refuser toute l'offre quand un runtime manque | Le même code Kotlin offrirait whisper à un téléphone qui ne le fait pas tourner, et perdrait la gateway |
| Un `catch_unwind` dans l'adaptateur | Une panique y laisserait un modèle à moitié dans un état inconnu, et cacherait la faute à la garde |
| Compter chaque arrêt pendant un appel comme un plantage | Deux arrêts ordinaires, une app glissée deux fois pendant une transcription en retard, feraient perdre une fenêtre |
| Garder l'état de la garde en mémoire | Il doit survivre à la mort de l'app, qui est justement ce qu'il observe |
| Charger le modèle à l'offre | L'offre se fait sur le fil principal de l'app : des secondes de chargement y feraient un ANR |

## Résultat

Mesuré le 28 novembre 2026 sur le portable de l'ADR 0005 (Intel i5-12450H), en release, avec le vrai modèle de l'ADR 0019, par la vraie `Session` (`cargo run --release --features whisper --example hearing -- <modèle> <phrases> --hour`) :
- **une heure de parole s'entend en 15,2 min** : 292 fenêtres, 3,13 s chacune en moyenne et 3,81 s au plus. Le modèle est chargé une fois ;
- **le processus tient 435 Mo au plus** ;
- **fermée à la 146ᵉ fenêtre, puis relancée**, la session entend la fenêtre suivante 3,51 s après le lancement, rechargement du modèle compris. La fermeture a pris 0,02 s, entre deux fenêtres ; en plein calcul, elle attend la fin d'une passe de l'encodeur (ADR 0019).

Les tests le prouvent aussi, chacun cassé à la main pour le voir échouer :
- **un vrai plantage est compté** : le binaire de test se relance lui-même, un faux modèle y appelle `abort()` en pleine écoute. Au lancement suivant, la fenêtre est retentée, puis écrite non entendue après le deuxième plantage, et la réunion se termine ;
- trois plantages de suite refusent le modèle `crashed`, la gateway prend le relais, et le refus survit au lancement jusqu'à un autre fichier ou une mise à jour de l'app ;
- avec `other`, un arrêt en pleine écoute ne coûte rien ; avec `memory`, seul un chargement compte ;
- un appel fautif n'est pas repris pendant un enregistrement, et l'est après ;
- un dossier nommé `call` empêche l'appel, sans planter ; un disque plein au retour d'un appel ne laisse pas de fichier qui le dirait en cours ;
- une cause dite après le début d'un tour, mais avant l'offre qu'il lit, est celle qui juge l'appel ;
- une app mise à jour retente un modèle refusé `crashed` ;
- un faux runtime compte les modèles vivants et n'en voit jamais deux, même quand l'offre change de modèle en pleine réunion ; une offre faite pendant qu'un faux modèle tient son appel rend la main tout de suite ;
- le dernier `engines` annoncé est celui en vigueur, avec des offres et des refus mêlés sur plusieurs fils.

## Conséquences

**Ce qu'on gagne.**
- Une release transcrit hors réseau, sur Android et sur l'ordinateur, sans rien changer au découpage, au traitement, au pont ni aux écrans.
- Un modèle qui abat l'app ne la tient jamais fermée : au pire deux plantages par fenêtre fautive, trois par modèle.
- L'app sait pourquoi un modèle ne sert pas, dès son offre.

**Ce qu'on paie.**
- Deux écritures d'un petit fichier par fenêtre, sans `fsync` : quelques dixièmes de milliseconde face aux secondes du modèle.
- Une fenêtre peut être perdue (écrite non entendue) si un même passage abat l'app deux fois.
- Sans `exited`, un arrêt ordinaire en plein calcul compte comme une faute : sur l'iPhone, une app tuée deux fois au même passage perd sa fenêtre. Sur l'ordinateur, seuls une coupure de courant ou un `kill -9` le font.

**Ce qui reste ouvert.**
- **T-105** : llama.cpp, la garde de l'appel `Write`, et la règle qui empêche d'échanger les deux modèles à chaque fenêtre pendant un enregistrement. Fait par l'[ADR 0026](0026-llama.md).
- **Le choix du modèle selon la mémoire du téléphone**, et une demande `release` sur `onTrimMemory`.
- **La cause de l'arrêt sur l'iPhone** (MetricKit la donne le lendemain seulement) et sur l'ordinateur.
