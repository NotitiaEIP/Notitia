# ADR 0019 : whisper.cpp, le moteur de voix ouvert du cœur

| | |
| --- | --- |
| Statut | Proposée le 28 novembre 2026, acceptée à la fusion de sa PR |
| Modifiée | Le 1er décembre 2026 par T-116 (#305) : les installateurs de l'ordinateur embarquent le modèle et ses licences, et l'app y lie la bibliothèque C de Visual C++. Le 24 décembre 2026 par T-172 : l'app iPhone entend avec whisper |
| Proposée par | Clément |
| Relue par | Alexandre pour le cœur |
| Tâche d'origine | T-83 (#248). Le contrat des modèles du cœur est dans l'[ADR 0018](0018-modeles-du-coeur.md). Ses mesures sont versées à T-06 (#23) |

## Contexte

L'ADR 0018 dit comment le cœur fait tourner un modèle. Reste à choisir lequel, avec quelle bibliothèque, compilé comment, et livré par où. Il faut :
- tenir le temps réel sur un téléphone, pendant l'enregistrement (ADR 0012, point 4) ;
- tourner sur Android, Linux et Windows, puis sur le Mac et l'iPhone, avec le même code ;
- ne jamais faire tomber l'app sur un processeur trop ancien ;
- une licence qu'une grande entreprise accepte de livrer.

## Décision

1. **whisper.cpp v1.9.6, et le modèle Whisper small quantifié en q8_0** (264 Mo). Sur le Pixel 10, il calcule 1,6 fois plus vite que small q5_1 (190 Mo), qui se trompe autant : ggml réorganise les poids q8_0 et q4_0 pour ARM, pas ceux de q5_1 (voir « Résultat »). small q5_1 reste offert en second, pour un téléphone qui ne tient que lui. Le modèle large-v3-turbo q5_0 (574 Mo) se trompe bien moins, mais il est plus lent que le temps réel sur le PC de mesure : il reste offert en second, pour un appareil qui le tiendrait, et T-06 tranchera avec le jeu d'Alexandre.
2. **Une crate à part, `notitia-ggml` (`core/ggml/`), tient tout le C et le C++ et tout le code `unsafe`.** Le cœur garde `#![forbid(unsafe_code)]` et l'atteint par sa feature `whisper`. Une seule crate native, pour que llama.cpp (T-105) y entre sur **le même ggml** : whisper-rs et llama-cpp-2 liés ensemble apportent chacun le leur, et leurs symboles se heurtent.
3. **Pas whisper-rs.** Sa licence (Unlicense) n'est pas dans `deny.toml`, et des services juridiques d'entreprise l'écartent. Il appelle l'API C de whisper.cpp directement : une exception C++ qui la traverse arrête l'app.
4. **Une cale C++ étroite** (`core/ggml/shim/`) : des fonctions `extern "C"` à types simples, chacune dans `try { … } catch (...)`. Elle :
   - **ouvre le fichier elle-même**, `_wfopen` sous Windows, car `std::ifstream` y casse un chemin accentué (« Clément »). Elle distingue un fichier absent, illisible ou arrêté en cours de lecture ;
   - **coupe les journaux** de whisper et de ggml, pour tout le processus, par un rappel muet qui compte ce qu'il avale (règle produit 1) ;
   - **lit l'arrêt** par `abort_callback`, et entre deux tenseurs pendant le chargement ;
   - **rend les segments en centisecondes**, que l'adaptateur passe en millisecondes, bornés à leur fenêtre et triés comme ceux d'un moteur prêté.

   Un rappel du C++ vers Rust est un `extern "C"` qui ne peut pas paniquer : il lit un `AtomicBool`, rien d'autre.
5. **Le fichier est vérifié avant toute lecture** (`check`) : au moins 16 Mio, la signature de ggml, et chaque champ de l'en-tête dans ce qu'un modèle Whisper peut valoir (vocabulaire, couches, têtes, type des poids). whisper.cpp termine l'app (`GGML_ASSERT`) sur un type de poids qu'il ne connaît pas, et un fichier coupé juste après son en-tête se charge comme un modèle vide.
6. **Compilé en Release quel que soit le profil**, par CMake (crate `cmake`), avec un `CMakeLists.txt` à nous qui inclut whisper.cpp : compilé seul, il écrit dans ses propres sources. Sont coupés : `GGML_NATIVE`, OpenMP, les bibliothèques partagées, les exemples et les tests, Metal, BLAS, Accelerate, KleidiAI, et tout autre backend. Le GPU attendra des mesures.
7. **Les instructions demandées au processeur sont écrites une fois, dans `build.rs`**, et vérifiées à l'exécution avant tout chargement (`supported()`), une à une :
   - **ARM 64 bits** : `armv8.2-a+dotprod+fp16`. Les téléphones Android depuis 2019 environ (Cortex-A55 et A75 et après) ;
   - **x86-64** : SSE4.2, AVX, AVX2, FMA, F16C, BMI2, et BMI1 et LZCNT que MSVC émet avec AVX2. AVX-512, AVX-VNNI et AMX sont coupés. Les PC depuis Haswell (2013) ;
   - un test refuse une instruction passée à CMake que `supported()` ne vérifie pas. Un processeur qui en manque refuse le modèle (`unsupported`, ADR 0018) au lieu de mourir sur une instruction inconnue.
8. **Android : le NDK de `libs.versions.toml`, l'API 24 et libc++ en statique**, par le CMake et le Ninja du SDK, à la version que `libs.versions.toml` fixe (`android-cmake`). Sous Windows, CMake prendrait sinon Visual Studio, qui ne compile pas pour Android. Le niveau d'API vient de `minSdk`, par `cargo ndk -P`. ggml ne demande rien au-delà de l'API 24, et les bibliothèques restent alignées sur 16 Ko.
9. **Windows : la bibliothèque C de Rust**, pour qu'un seul tas serve aux deux : `MultiThreadedDLL`, ou `MultiThreaded` quand Rust la lie dans le programme (`crt-static`). L'app de l'ordinateur la lie ainsi (`desktop/.cargo/config.toml`), pour tourner sur un Windows où Visual C++ n'a jamais été installé, et la CI vérifie que son programme ne demande aucune de ses DLL. Windows sur ARM est hors périmètre.
    **iPhone : `mobile/iosApp/build-core.sh` compile whisper.cpp avec le SDK de l'iPhone ou du simulateur**, pour l'iOS le plus ancien que l'app accepte. Il faut CMake sur le Mac (`brew install cmake`). Un iPhone sans `dotprod` (avant l'iPhone 11) refuse le modèle (`unsupported`), et l'app garde celui d'Apple.
10. **Le sous-module est épinglé sur le commit de la version**, `core/ggml/whisper.cpp`, et n'est jamais récupéré en entier : `core/ggml/fetch.sh` n'en prend que ce que notre CMake compile (sources, en-têtes, CMake, licence), sans historique : 6,6 Mo en 7 s la première fois, rien ensuite. whisper.cpp porte un `AGENTS.md` et des fichiers de modèle de test, qui n'entrent jamais dans notre arbre (AGENTS.md). `./notitia` le récupère à chaque build, et ne fait rien s'il est là ; la CI aussi. Un test refuse une autre version que celle écrite dans `notitia-ggml`.
11. **L'appel** : décodage glouton, sans contexte d'une fenêtre à l'autre, la langue donnée (`fr`), et la fin du texte précédent en invite (200 caractères, ADR 0012). Au plus « cœurs − 2 » fils, pour laisser l'enregistreur et l'écran respirer, et 4 au plus : sur le Pixel 10, 6 fils calculent 24 % plus lentement que 4.

### La livraison des modèles

12. **Jamais dans le dépôt, jamais dans l'APK.**
    - **En développement**, sur Android : `adb push ggml-small-q8_0.bin /data/local/tmp/`, puis `adb shell run-as com.example.notitia sh -c 'mkdir -p files/models && cp /data/local/tmp/ggml-small-q8_0.bin files/models/'`. Le dossier `files/` est privé à l'app et hors de toute sauvegarde. L'app offre chaque modèle qu'elle connaît et qu'elle y trouve, le préféré d'abord (`CoreModels.android.kt`).
    - **En production**, sur Android : Play for On-device AI, qui pose le fichier et vérifie ce qu'il pose. Sur l'iPhone, Background Assets (AGENTS.md).
    - **En développement**, sur l'iPhone : `mobile/iosApp/fetch-model.sh`, lancé par `./notitia ios`, prend le modèle dans la release `models-v1` et vérifie son empreinte. Xcode le met ensuite dans l'app, avec ses licences. Sans lui, l'app se construit quand même et transcrit avec le modèle d'Apple.
    - **Sur l'ordinateur** (T-109, T-116) : les installateurs de Windows et de Linux (NSIS, MSI, deb, rpm, AppImage) embarquent le modèle préféré à côté du programme. La CI le prend dans la release `models-v1` de ce dépôt, et refuse de l'empaqueter si sa taille ou son empreinte diffère de `known.rs` (`cargo run --example known -- check <fichier>`, dans `.github/workflows/desktop.yml`). L'app offre chaque modèle connu qu'elle trouve, le préféré d'abord : dans le dossier de l'installateur, sinon dans le dossier `models/` à côté des réunions et hors de tout profil itinérant (`%LOCALAPPDATA%\com.notitia.desktop\models`, `~/.local/share/com.notitia.desktop/models`), où on le pose à la main en développement. Si elle n'en trouve aucun, elle offre le préféré quand même, pour que le cœur dise `missing` (ou `unsupported`) et que les réglages disent quoi faire (`desktop/host/src/models.rs`). **Pas de téléchargement** : il ferait entrer dans l'app son premier code réseau, et un parc sans réseau s'installe avec le seul installateur. Un dossier posé par l'administrateur reste à faire (T-121, #323).
    - Les modèles mesurés viennent de `huggingface.co/ggerganov/whisper.cpp`. Leur liste, le préféré d'abord, avec leur taille et leur empreinte, vit dans le cœur (`core/src/engine/known.rs`), qui écrit leur entrée d'offre et vérifie un fichier en flux. Un test lancé à la main (`NOTITIA_MODELS=<dossier> cargo test known -- --ignored`) les relit sur les vrais fichiers :
      - `ggml-small-q8_0.bin`, 264 464 607 octets, SHA-256 `49c8fb02b65e6049d5fa6c04f81f53b867b5ec9540406812c643f177317f779f` ;
      - `ggml-small-q5_1.bin`, 190 085 487 octets, SHA-256 `ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb` ;
      - `ggml-large-v3-turbo-q5_0.bin`, 574 041 195 octets, SHA-256 `394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2`.
13. **Les licences** : whisper.cpp et ggml sont sous MIT (« The ggml authors »), les poids de Whisper sous MIT (OpenAI). Leurs avis sont livrés avec l'app de l'ordinateur, dans son dossier `notices/` (T-116) ; un écran des licences est proposé dans l'issue des réglages déjà prévue.

## Options écartées

| Option | Pourquoi pas |
| --- | --- |
| candle (`candle-transformers` 0.11.1), en Rust | 2,9 fois plus lent que whisper.cpp pour small sur le PC, et 4,6 fois la mémoire (voir « Résultat »). La règle écrite avant de mesurer voulait qu'il reste à 25 % |
| whisper-rs | Voir le point 3 |
| Parakeet TDT v3 (`parakeet.h` dans whisper.cpp) | Ses poids sont sous CC-BY 4.0, hors de la liste du cadre. Noté pour T-06 |
| La compilation pour le processeur qui compile (`GGML_NATIVE`) | Le binaire mourrait sur le téléphone d'un client plus ancien que la machine de build |
| Un binaire par famille de processeurs, choisi à l'exécution (`GGML_CPU_ALL_VARIANTS`) | Des bibliothèques chargées dynamiquement, que l'API 24 et l'édition statique compliquent. À reprendre si i8mm ou AVX-512 font gagner gros |
| Le sous-module récupéré en entier | Tout l'historique, un `AGENTS.md` étranger et des modèles de test dans l'arbre |

## Résultat

Mesuré le 28 novembre 2026 sur le portable de l'ADR 0005 (Intel i5-12450H, 4 fils), en release, sur 100 phrases publiques de FLEURS en français (CC-BY 4.0, 17,8 min), jamais dans le dépôt. Les phrases sont ramenées au niveau d'une voix près du téléphone, car le seuil de parole de l'ADR 0011 en écarte d'autres (voir « Ce qui reste ouvert »). Le taux d'erreur de mots compte les mots en minuscules, sans ponctuation.

| Bibliothèque, modèle | Erreur de mots | Secondes de calcul par seconde de parole | Pic de mémoire | Chargement |
| --- | --- | --- | --- | --- |
| whisper.cpp, small q5_1 | 15,3 % | 0,28 | 394 Mo | 0,17 s |
| whisper.cpp, large-v3-turbo q5_0 (30 phrases) | 4,5 %, contre 13,0 % pour small sur les mêmes | 1,33 | 760 Mo | 0,47 s |
| candle, small f32 (30 phrases) | 13,5 %, contre 13,0 % pour whisper.cpp sur les mêmes | 0,74, contre 0,25 pour whisper.cpp | 1,83 Go | 0,89 s |
| whisper.cpp, tiny q8_0 (30 phrases) | 36,8 % | 0,03 | 125 Mo | 0,08 s |
| candle, tiny (30 phrases) | 37,5 % | 0,16 | 313 Mo | 0,14 s |

Par le cœur entier (l'adaptateur, une session, le traitement de l'ADR 0012), small se trompe de 14,9 % à 0,28 s par seconde de parole, et tient 429 Mo. Une heure de ces phrases s'entend en 15,2 min, à 15,7 % d'erreur sur 7 991 mots, 435 Mo au plus (ADR 0018).

**L'arrêt.** whisper.cpp 1.9.6 ne lit `abort_callback` qu'entre deux graphes de calcul : l'encodeur passe en un seul. Une suppression rend la main tout de suite (le traitement lâche la réunion, ADR 0012), mais fermer la session attend la fin de la passe en cours : 2,2 s au plus pour small sur le PC.

**Sur le Pixel 10** (Tensor G5), mesuré les 28 et 30 novembre 2026, téléphone branché et écran allumé (`adb shell svc power stayon usb`, remis à `false` après), l'exemple compilé par `cargo ndk -t arm64-v8a -P 24 build --release --features whisper --example hearing`, 4 fils, chaque mesure lancée sous 37 °C de peau :

| small, compilation | Erreur de mots (30 phrases) | Secondes de calcul par seconde de parole | Pic de mémoire |
| --- | --- | --- | --- |
| q8_0, `dotprod` (retenu) | 12,5 % | 0,66 | 445 Mo |
| q8_0, `i8mm` | 12,5 % | 0,56 | 446 Mo |
| q4_0, `dotprod` | 14,6 % | 0,59 | 329 Mo |
| q4_0, `i8mm` | 14,6 % | 0,50 | 329 Mo |
| q5_1, `dotprod` | 12,9 % | 1,04 | 426 Mo (100 phrases) |
| q5_1, `i8mm` | 12,9 % | 0,97 | — |

Sur les 100 phrases, small q8_0 se trompe de 14,7 % à 0,67 s par seconde de parole, 497 Mo au plus, chargé en 0,72 s ; small q5_1 de 14,8 % à 1,07 s. Le téléphone tient donc le temps réel avec de la marge.

Une heure de ces phrases, par la vraie `Session`, s'entend en 34,2 min sur le Pixel 10 : 292 fenêtres, 7,0 s chacune en moyenne et 22,4 s pour la plus lente, 15,2 % d'erreur sur 7 991 mots, 502 Mo au plus. La peau du téléphone passe de 31 à 39 °C. Fermée à la 146ᵉ fenêtre, la session rend la main en 0,24 s ; relancée, elle relit le modèle et entend la fenêtre suivante 5,8 s après. i8mm ne fait gagner que 15 % : pas assez pour un binaire par famille de processeurs (voir « Options écartées »).

**Sur l'ordinateur, sous Linux** (T-109), mesuré le 1er décembre 2026 sur le même portable (Ubuntu 26.04, 4 fils) : l'app de bureau en release, réseau coupé, small q8_0. Une heure de phrases de FLEURS, chacune ramenée au niveau d'une voix proche et suivie de 0,8 s de pause, est jouée dans un micro virtuel de PipeWire, puis 23 min de silence : 1 h 23 enregistrées. Le texte arrive pendant l'enregistrement, et la transcription est complète à l'arrêt, quand le fichier de la réunion est écrit une dernière fois. Le processus de l'app (fenêtre GTK, cœur et modèle) tient 820 Mo au plus, et redescend à 227 Mo une fois le modèle lâché. Fermée pendant un appel, par sa fenêtre ou par `SIGTERM`, l'app ne laisse aucun fichier `call` ; tuée par `kill -9`, elle en laisse un, et reprend le passage au lancement suivant.

**La bibliothèque Android** (arm64, sans ses symboles) passe de 2,36 Mo à 4,18 Mo. Elle ne demande rien au-delà de l'API 24 (seul `getrandom`, déjà là, est lié faiblement) et reste alignée sur 16 Ko.

## Conséquences

**Ce qu'on gagne.**
- Une transcription hors réseau, sur Android et sur l'ordinateur, avec un modèle sous MIT.
- Un seul ggml pour la voix et pour le texte (T-105).
- Un processeur trop ancien est dit, jamais un plantage.

**Ce qu'on paie.**
- 1,8 Mo de plus dans chaque bibliothèque Android, et du C++ à compiler : une minute de plus au premier build, CMake et un compilateur C++ sur la machine (`./notitia doctor` le dit).
- Les jobs `core` de Windows et de macOS passent à 30 min, sans cache.
- Android Studio seul ne récupère pas whisper.cpp : il le compile tel que la dernière commande `./notitia` l'a laissé. Après un déplacement de l'épingle, `./notitia` le remet à jour, et un test du cœur refuse une autre version.
- Le modèle se livre à part sur le téléphone, et dans chaque installateur de l'ordinateur : 264 Mo pour small q8_0, avant compression.
- Small se trompe d'un mot sur sept en français lu, plus en réunion.

**Ce qui reste ouvert.**
- **Le seuil de parole de l'ADR 0011** (RMS 300) écarte des voix basses : 32 des 100 phrases de FLEURS, telles qu'enregistrées, n'atteignent pas le modèle. À corriger dans une issue à part.
- **La batterie sur une heure**, téléphone débranché : la mesure doit le garder éveillé sans le brancher.
- **small ou turbo sur le téléphone**, et le choix selon la mémoire de l'appareil : T-06.
- **L'iPhone** : vitesse, chaleur et mémoire à mesurer sur un vrai téléphone, sans Metal. En arrière-plan, iOS arrête une app dont le processeur travaille longtemps, enregistrement compris : whisper n'y est donc offert qu'à l'écran, l'offre retirée arrête l'appel en cours, et une réunion enregistrée écran verrouillé s'entend au retour dans l'app. Une tâche de fond (`BGProcessingTask`) l'entendrait plus tôt.
- **Le Mac** : Metal, et un Mac pour le tester.
- **Le GPU** (Vulkan, Metal), et i8mm (15 % de plus sur le Pixel 10) ou AVX-512 choisis à l'exécution.
- **La livraison par les stores** sur le téléphone.
- **Un dossier de modèles posé par l'administrateur** sur l'ordinateur (T-121, #323), et **les PC sans AVX2** (T-119, #319).
- **L'heure mesurée sous Windows** (T-118, #316), en release et en mode avion, l'installateur essayé sur un vrai PC Windows, et la durée de la transcription d'une heure sur l'ordinateur, que la mesure sous Linux n'a pas relevée.
- **L'écran des licences**, dans l'issue des réglages.
