# ADR 0026 : llama.cpp, le moteur de texte du cœur

| | |
| --- | --- |
| Statut | Proposée le 9 décembre 2026, acceptée à la fusion de sa PR |
| Modifiée | Le 29 décembre 2026 par T-180 (#455) : une tranche réussie n'efface aucune faute, un enregistrement arrête l'écriture, une question ne va pas encore à un modèle du cœur. Par T-181 (#456) : l'app de bureau écrit aussi le compte rendu |
| Proposée par | Alexandre |
| Relue par | Clément pour le cœur, Nathan pour Android |
| Tâche d'origine | T-105 (#285). Le contrat des modèles du cœur est dans l'[ADR 0018](0018-modeles-du-coeur.md), qu'elle étend au texte. Le module vient de l'atelier (`training/`, T-102 et T-142). Ses mesures sont versées à T-06 (#23) |

## Contexte

Le cœur entend une réunion avec whisper.cpp (ADR 0019), mais son compte rendu attendait un moteur de texte prêté par l'app : la gateway en debug, rien en release. Hors réseau, une réunion restait transcrite sans compte rendu.

L'atelier de l'équipe (`training/`) a entraîné un premier module, `notitia-proto` : Qwen3-1.7B (Apache 2.0) et un LoRA appris sur les réunions inventées de T-95. `run package --gguf` le fusionne dans sa base et l'écrit en un seul fichier GGUF de 1,83 Go, au format de llama.cpp (T-142). Il faut maintenant que le cœur le fasse tourner, sans rien changer au découpage du compte rendu (ADR 0013), avec les mêmes garde-fous que Whisper :
- une faute de la bibliothèque ne tient jamais l'app fermée ;
- un seul modèle du cœur en mémoire ;
- rien ne sort du téléphone.

## Décision

1. **llama.cpp au commit `a956a852` (14 novembre 2026), sur le ggml de whisper.cpp.** C'est le commit que whisper.cpp 1.9.6 compile lui-même avec son ggml (`examples/talk-llama`) : un seul ggml dans l'app, et une paire déjà vérifiée par ses auteurs. llama.cpp n'a pas de version entre deux releases : la constante `LLAMA` de `notitia-ggml` tient le commit, un test refuse un autre sous-module, et `training/notitia_train/gguf.py` convertit avec le même (un autre test de l'atelier le vérifie).
2. **Dans `notitia-ggml`, derrière la feature `llama`** (l'option CMake `NOTITIA_LLAMA`), que la feature `llama` du cœur active avec `whisper`. Le CMake de llama.cpp ne compile pas son propre ggml quand la cible `ggml` existe déjà : celle de whisper.cpp sert aux deux. Seuls sa bibliothèque et ses en-têtes sont compilés : ni outils, ni serveur, ni `common` (`LLAMA_BUILD_*` à `OFF`), donc aucune bibliothèque réseau.
3. **Le sous-module `core/ggml/llama.cpp`, récupéré par `core/ggml/fetch.sh` comme whisper.cpp** : les sources, les en-têtes, le CMake, la licence, `vendor/` sans `cpp-httplib`, et le seul fichier de son `ggml/` que son CMake inclut par chemin (`ggml/cmake/common.cmake`, le même que celui de whisper.cpp). 12 Mo, sans historique. Son CMake ajoute les bibliothèques d'en-têtes de `vendor/` quoi qu'il compile, mais `libllama` n'en inclut aucune.
4. **La même cale étroite que Whisper** (`core/ggml/shim/llama.cpp`), en fonctions `extern "C"` à types simples, chacune dans `try { … } catch (...)` :
   - **ouvrir** un modèle et un contexte, gardés d'un appel à l'autre pour ne pas réallouer le cache ;
   - **compter** les jetons d'un texte avec le tokenizer du modèle ;
   - **écrire** une réponse ;
   - **fermer**.

   Les journaux de llama.cpp passent par le même rappel muet que ceux de whisper.cpp, partagé dans `shim/shared.cpp` avec l'ouverture des chemins accentués sous Windows (règle produit 1). L'arrêt est lu entre deux tenseurs au chargement (`progress_callback`), et entre deux pas de calcul pendant l'écriture (`abort_callback`).
5. **Le fichier est vérifié avant toute lecture** (`check`) : au moins 64 Mio, la signature `GGUF`, une version que ggml lit (2 ou 3), et des nombres de tenseurs et de clés plausibles. Un GGUF coupé plus loin, ou d'une architecture que llama.cpp ne connaît pas, est refusé par le chargement lui-même, qui rend un modèle nul sans arrêter l'app : un test le vérifie sur un fichier coupé après son en-tête.
6. **L'appel est celui de l'atelier, jeton pour jeton.** Le cœur écrit la conversation au format de Qwen3, réflexion coupée (`<think>\n\n</think>\n\n` après le tour de l'assistant), exactement le `check.prompt` de la fiche du module : vérifié sur les deux tâches, et figé par un test. Puis un décodage glouton, avec la pénalité de répétition de l'atelier (1,05) sur tout le contexte, la consigne comprise, comme transformers. L'écriture s'arrête à la fin du tour ou à 512 jetons (l'atelier en demande 500 au plus). Chaque appel repart d'un cache vide. Un marqueur du format (`<|`) dit dans une réunion est coupé en deux, pour qu'il ne ferme jamais un tour.
7. **Une fenêtre de 4 096 jetons, dont 512 pour la réponse.** Le cache de Qwen3-1.7B pèse 112 Kio par jeton (28 couches, 8 têtes de clés et valeurs de 128, en f16) : 448 Mo à côté des 1,83 Go du modèle, ce qu'un téléphone de 8 Go tient. Une heure est découpée en tranches qui y tiennent (ADR 0013). Le compte des jetons est exact dès que le modèle est chargé ; avant, un jeton par octet, jamais moins que le modèle.
8. **Le contrat de l'ADR 0018, étendu au texte.** `TextRuntime` et `TextModel` suivent `SpeechRuntime` et `SpeechModel` : le runtime `llama` vérifie et charge, la clé et les refus sont les mêmes, et `Resident` tient un modèle de l'une ou l'autre sorte, jamais deux. Une offre nomme le modèle de texte comme celui de la voix : `{"kind":"text","name":"notitia-proto-20261209-1830-q8_0","runtime":"llama","model":"/data/…/notitia-proto-20261209-1830-q8_0.gguf","build":"…"}`.
9. **Le traitement** (ADR 0012) :
   - **les modèles choisis pour entendre et pour écrire restent en mémoire** d'un pas à l'autre, à la place du seul modèle qui entend (ADR 0018, point 8) : sinon un compte rendu en plusieurs tranches relirait 1,8 Go à chaque appel. Le chargement de l'un rend toujours l'autre d'abord. Pendant un enregistrement, celui qui écrit n'est plus gardé ;
   - **le compte rendu écrit par un modèle du cœur attend la fin de l'enregistrement** : ses gigaoctets prendraient la mémoire et les cœurs dont l'enregistreur a besoin, et chasseraient Whisper à chaque fenêtre. Un enregistrement qui commence pendant l'écriture l'arrête entre deux pas de calcul et reprend sa mémoire. Les tranches déjà écrites sont gardées, et l'écriture reprend à la fin de l'enregistrement. Un moteur prêté, lui, écrit pendant l'enregistrement, comme avant ;
   - **la garde couvre l'appel `write`** (une réunion, quelle que soit sa tranche), comme `hear` : jugé de la même façon selon la cause de l'arrêt. Deux plantages sur le même compte rendu le marquent `failed`, et l'utilisateur peut le redemander. Trois plantages de suite refusent le modèle (`crashed`). Le brouillon n'est pas gardé d'un lancement à l'autre : après un plantage, le compte rendu reprend à sa première tranche. C'est pourquoi une tranche réussie n'efface aucune faute, contrairement à une fenêtre entendue (ADR 0018, point 13) : seul un compte rendu écrit jusqu'au bout les efface. Sinon, une app qui meurt à la deuxième tranche y mourrait à chaque lancement ;
   - **une question ne va pas encore à un modèle du cœur** : un moteur prêté choisit les passages et y répond, même quand un modèle du cœur écrit les comptes rendus. C'est provisoire : le cœur ne sait pas encore calculer les vecteurs d'une question (T-173, #441), donc aucune ne trouve de réponse hors réseau, et cet appel n'est pas sous la garde. Une question se pose aussi pendant un enregistrement, où ce modèle prendrait la mémoire de l'enregistreur. Sans moteur prêté, la réponse est `unavailable`.
10. **Le même nombre de fils que Whisper** : cœurs − 2, 4 au plus.

### La livraison du module

11. **Jamais dans le dépôt, jamais dans l'APK.**
    - **En développement**, sur Android : le paquet de l'atelier (`run package --gguf`) dit les trois commandes dans son `LISEZMOI.md`. La commande du milieu tient entre doubles guillemets, sinon le téléphone perd les guillemets simples :

      ```
      adb push notitia-proto-20261209-1830-q8_0.gguf /data/local/tmp/
      adb shell "run-as com.example.notitia sh -c 'mkdir -p files/models && cp /data/local/tmp/notitia-proto-20261209-1830-q8_0.gguf files/models/'"
      adb shell rm /data/local/tmp/notitia-proto-20261209-1830-q8_0.gguf
      ```

      L'app offre chaque `notitia-*.gguf` qu'elle trouve dans `files/models`, le plus récent d'abord : leur nom porte l'heure de leur entraînement (`CoreModels.android.kt`).
    - **En production** : Play for On-device AI sur Android, Background Assets sur l'iPhone (AGENTS.md).
    - **Sur l'ordinateur** (Windows et Linux) : l'app de bureau compile llama.cpp comme le téléphone, et offre les modules qu'elle trouve dans les deux dossiers de Whisper, celui de l'installateur puis celui où on les pose à la main (ADR 0019, point 12). Le même nom n'est offert qu'une fois : une offre qui nomme deux moteurs pareil est refusée entière, et la transcription partirait avec. La règle du nom est dans `core/src/engine/known.rs` (`Module`). Aucun installateur n'embarque encore de module (voir « Ce qui reste ouvert »). Réglages › Moteurs dit, pour la rédaction comme pour la transcription, quel modèle sert ou pourquoi aucun.
12. **Les licences** : llama.cpp sous MIT, les poids de Qwen3-1.7B sous Apache 2.0, le LoRA de l'équipe. L'avis de llama.cpp est livré avec l'app de bureau, à côté de celui de whisper.cpp ; celui de Qwen3 viendra avec le premier module livré. Sur le téléphone, ils rejoindront l'écran des licences.

## Options écartées

| Option | Pourquoi pas |
| --- | --- |
| llama-cpp-2 ou une autre crate | Chacune compile son propre ggml, qui se heurte à celui de whisper.cpp (ADR 0019, point 2) |
| Le dernier llama.cpp | Son ggml doit être celui de whisper.cpp. Le commit que whisper.cpp compile lui-même est le seul dont la paire est vérifiée |
| Le format de conversation lu dans le GGUF (`llama_chat_apply_template`) | Il ne sait pas écrire la réflexion coupée de Qwen3, sur laquelle le module a été entraîné |
| Un GGUF en 4 bits (Q4_K_M) | Il faut `llama-quantize`, un programme de llama.cpp que l'atelier ne compile pas encore (T-142). 8 bits garde les notes du module |
| Un échantillonnage aléatoire | Le module a été vérifié en glouton : deux appels sur la même réunion doivent écrire le même compte rendu |

## Résultat

Mesuré avec `core/examples/writing.rs`, qui rejoue par le cœur les deux tâches de la fiche du module et ne montre jamais leur texte. Module `notitia-proto-20261209-1830`, GGUF en 8 bits, 4 fils :

| Machine | Chargement | Compte rendu (503 jetons lus, 133 écrits) | Réponse (188 lus, 57 écrits) |
| --- | --- | --- | --- |
| PC Windows, build release | 0,4 s | 12,7 s | 4,7 s |
| Pixel 10 (Tensor G5, 12 Go, Android 17), à 35 °C de peau, avec `notitia-proto-20261202-2028` | 3,7 s | 26,4 s (132 écrits) | 6,2 s (49 écrits) |

Les deux réponses suivent celles de l'atelier (bf16, transformers) sur leurs 84 et 91 premiers caractères, puis s'en écartent : le calcul en 8 bits et un autre ordre des sommes changent le jeton le plus probable quand deux sont presque à égalité. Les deux gardent la forme que le cœur lit (`SUMMARY:`, `DECISION:`, `ACTION:`).

**Une heure de réunion**, le 22 décembre 2026, 4 fils, sur un portable sous Linux (Core i5-12450H) et sur le Pixel 10, branché, écran allumé, hors de l'app : treize réunions inventées de l'atelier mises bout à bout, 8 482 mots, écrites par la vraie `Session`. Le module est `notitia-proto-20261202-2028`, en 8 bits : un autre module de la même base prend la même mémoire.

| Machine | Durée | Mémoire du processus au plus | Compte rendu |
| --- | --- | --- | --- |
| Portable | 7 min 55 | 2,36 Go | 7 parties et leur fusion : 18 décisions, 21 actions |
| Pixel 10 | 23 min 28 | 4,10 Go au chargement, puis 2,40 Go | 17 décisions, 19 actions |

La peau du Pixel passe de 37 à 43 °C. La chaleur compte : le petit compte rendu du premier tableau y prend 53 à 60 s quand le téléphone part à 38 °C ou plus.

**La mémoire sur ARM.** ggml y recopie les poids en 8 bits dans un ordre plus rapide à calculer, à côté du fichier projeté en mémoire : d'où les 4,1 Go du chargement. Le système reprend les pages du fichier dès qu'il en a besoin, et ce que le modèle retire à la mémoire disponible du téléphone est bien moindre. Mesuré sur le Pixel, deux passes chacune, départ vers 38 °C :

| Réglage de llama.cpp | Mémoire du processus au plus | Pris à la mémoire disponible | Petit compte rendu |
| --- | --- | --- | --- |
| Celui du cœur : fichier projeté, poids recopiés | 4,09 Go | 2,2 à 2,4 Go | 53 et 60 s |
| Fichier lu, non projeté (`LLAMA_LOAD_MODE_NONE`) | 2,67 Go | 2,5 à 2,6 Go | 53 et 61 s |
| Poids non recopiés (`use_extra_bufts = false`) | 2,35 Go | 0,6 Go | 82 et 87 s |

Le réglage du cœur reste : le deuxième paraît plus léger et prend davantage. Le troisième est une piste pour un téléphone de 8 Go, au prix d'une écriture une fois et demie plus longue, tant que ses 1,75 Go de fichier tiennent dans le cache du système.

Ces chiffres disent le temps et la mémoire, pas la justesse des décisions.

Sous Windows, ggml était compilé sans optimisation, quel que soit le profil : la crate `cmake` donne à Visual Studio ses propres options de release, sans `/O2`. Le même compte rendu prenait alors plus de 3 minutes. `core/ggml/build.rs` rend à CMake ses options de release.

## Conséquences

**Ce qu'on gagne.**
- Une réunion enregistrée en mode avion sort avec son compte rendu, écrit sur le téléphone ou sur l'ordinateur.
- Le module de l'équipe passe de l'atelier à l'app sans autre conversion que `run package --gguf`, et le cœur lui parle comme l'atelier.
- Un seul ggml pour la voix et pour le texte.

**Ce qu'on paie.**
- 1,83 Go à livrer, et 2,3 Go de mémoire pendant le compte rendu.
- Le C++ de llama.cpp à compiler, deux fois pour Android (arm64 et x86_64) : plusieurs minutes de plus au premier build, dans l'app de bureau, et dans les jobs `core` de Windows et de macOS, qui passent à 45 min.
- Le compte rendu attend la fin de l'enregistrement quand un modèle du cœur l'écrit.

**Ce qui reste ouvert.**
- **La qualité en 8 bits** : l'atelier a noté le module en bf16 (91 % au compte rendu, 88 % aux réponses). Le même jeu de test, rejoué par le cœur sur le GGUF, reste à faire.
- **4 bits**, et le choix du module selon la mémoire du téléphone : T-06. Un téléphone de 8 Go n'a pas été mesuré.
- **Rédiger en arrière-plan** : l'app Android n'a pas de service de premier plan. Dès l'écran verrouillé, elle n'a plus que trois cœurs sur huit (vu sur le Pixel 10) ; ensuite le système peut la figer ou la fermer, et un compte rendu interrompu par une fermeture repart de sa première tranche. Une heure de réunion demande donc de garder l'app à l'écran.
- **Les longues réunions dans l'atelier** (T-178, #453) : le module n'a appris que des réunions entières. À la fusion des résumés d'une heure de réunion, `notitia-proto-20261202-2028` répond en prose, sans la ligne `SUMMARY:`, et les résumés restent bout à bout (ADR 0013, point 4).
- **Le module dans les installateurs de l'ordinateur** : une fois un module choisi, son fichier dans la release des modèles et son empreinte dans `known.rs`, comme Whisper. À 1,83 Go, il reste à vérifier que chaque format d'installateur le porte.
- **Les réponses aux questions** par un modèle du cœur, que l'atelier y entraîne déjà (T-174, #442) : à ouvrir après T-173 (#441), avec son chargement sous la garde, ce qu'une question devient pendant un enregistrement, et une app qui ne propose d'en poser une que si un moteur peut y répondre.
- **L'iPhone et le Mac**, comme pour Whisper.
