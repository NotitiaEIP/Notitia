# AGENTS.md

Instructions pour toute IA qui code dans ce repo : Claude Code, GitHub Copilot, Antigravity ou une autre. Le développeur reste l'auteur de chaque commit et de chaque pull request.

## Le projet

Notitia est une app mobile (Android et iOS) qui enregistre une réunion, la transcrit et en tire un compte rendu : décisions, actions et responsables. Tout se passe sur l'appareil. C'est l'EIP d'une équipe d'Epitech Nice (promo 2028). Le cœur Rust, la logique commune à toutes les apps, vit dans `core/`, l'app Android et iOS dans `mobile/`, l'app Mac dans `macos/`, la documentation dans `docs/`. À chaque fusion, `main` et les tags sont copiés vers le repo de l'école, `EpitechPGE3-2025/G-EIP-601-ALL-6-1-eip-51`, sans les fichiers des assistants IA (`AGENTS.md`, `CLAUDE.md`, `.claude/`) : c'est une copie, personne n'y pousse à la main.

Le cadre de l'année, ce qu'on fait et ce qu'on ne fait pas, est dans [docs/projet/cadre.md](docs/projet/cadre.md). Si une demande le contredit, signale-le avant de coder.

## Règles produit non négociables

1. **Rien ne sort du téléphone.** Aucun appel réseau ne transporte d'audio, de transcription, de compte rendu ou de métadonnées de réunion. Pas de SDK d'analytics ou de crash reporting qui verrait ce contenu. Seule exception prévue : une gateway de secours, désactivée par défaut, activée explicitement par l'utilisateur, et jamais pour une organisation de santé. Toute exception passe par une PR dédiée. Aucun texte de réunion dans les journaux de l'app (`Log`, `println`), ni dans une issue, une PR ou un log de CI : le repo est public.
2. **Aucun secret dans le code** : pas de clé d'API, de token ni de mot de passe en dur, pas de `local.properties` ou de `.env` commité.
3. **Pas de sauvegarde cloud des réunions** : données exclues de la sauvegarde Android (`dataExtractionRules`) et d'iCloud (`isExcludedFromBackup`). Stockage local chiffré.
4. **Ni empreinte vocale persistante, ni analyse d'émotion** (RGPD article 9, AI Act article 5). Les locuteurs sont séparés réunion par réunion et l'utilisateur les renomme.
5. **Audio compressé (jamais de WAV stocké), gardé 30 jours par défaut**, puis supprimé. La transcription et le compte rendu restent.

En cas de doute sur une de ces règles, arrête-toi et demande plutôt que deviner.

## Stack

- Rust pour le cœur, appelé depuis Kotlin et Swift par les ponts d'UniFFI (`docs/adr/0002-coeur-rust.md`). La version de Rust et ses cibles sont fixées dans `core/rust-toolchain.toml`, les dépendances Rust dans `core/Cargo.toml`.
- Kotlin Multiplatform et Compose Multiplatform : l'interface est partagée entre Android et iOS.
- Gradle via le wrapper (`mobile/gradlew`), dont la version est fixée dans `mobile/gradle/wrapper/gradle-wrapper.properties`. Les versions des dépendances vivent uniquement dans `mobile/gradle/libs.versions.toml`, celles du NDK, de `cargo-ndk` et de `cargo-deny` comprises.
- Android Studio avec le plugin Kotlin Multiplatform, ouvert sur le dossier `mobile/`. Xcode sur Mac pour iOS.

## Organisation du code

- `core/` : le cœur Rust, sans écran. La logique y vit ou y part : format `.notitia`, stockage, enregistrement, transcription, compte rendu, recherche.
- `core/ffi/` : le pont des téléphones, seule crate qui connaît UniFFI. L'app ordinateur appelle le cœur sans lui.
- `mobile/coreAndroid/` : le cœur pour Android. Gradle y compile `core/` et y génère le Kotlin du pont : rien n'y est écrit à la main, et rien de généré n'est commité.
- `mobile/shared/` : le code partagé entre Android et iOS. Dans `mobile/shared/src/` :
  - `commonMain` : les écrans, leur état, la mise en forme, et la logique qui n'est pas encore dans le cœur ;
  - `androidMain` et `iosMain` : seulement ce qui dépend de la plateforme (micro, enregistrement en arrière-plan, widget, exécution des modèles).
- `mobile/androidApp/` : le point d'entrée Android (activité, manifeste, icônes).
- `mobile/iosApp/` : le projet Xcode qui embarque le code partagé.
- `macos/` : l'app Mac en Swift, avec son projet Xcode et le package `NotitiaKit` dans `macos/apple/`. Ses règles propres sont dans `macos/CLAUDE.md`.
- `desktop/` : l'app de bureau pour Windows et Linux, une interface web dans Tauri posée directement sur le cœur (`host/` pour tout ce qui n'est pas une fenêtre, `src-tauri/` pour la fenêtre, `src/` pour l'interface). Sa doc est `desktop/README.md`.
- `training/` : l'atelier qui entraîne les modèles de l'app, en Python, hors du build Gradle. Son `README.md` dit comment le lancer ; ses tests se lancent depuis `training/` : `.venv\Scripts\python -X utf8 -m unittest discover -s tests -t .` (sous Linux : `.venv/bin/python`).
- `website/` : le site public, des pages statiques en Astro avec leur propre charte (couleurs, police, composition) dans `website/DESIGN.md` : le `DESIGN.md` de la racine est celui de l'app. Sans traceur ni rien chargé d'un autre site. Sa doc est `website/README.md`.

Le code propre à une plateforme se cache derrière une interface déclarée dans `commonMain` :

```kotlin
// commonMain
interface Microphone {
    suspend fun listen(isPaused: () -> Boolean, onAudio: (ByteArray) -> Unit)
}
// androidMain : AndroidMicrophone (AudioRecord, coupé par un appel)
// iosMain : IosMicrophone, à venir avec US-12 (AVAudioSession, mode audio en arrière-plan)
```

Préférer une interface injectée à `expect`/`actual` dès que l'implémentation garde un état.

Le cœur se branche de la même façon : `NotitiaCore`, dans `commonMain` (`bridge/`), est tenue par `RustCore.kt` sur Android et par `RustCore.swift` sur l'iPhone. L'app Mac a la sienne, `MeetingCore`, dans `NotitiaKit` (`macos/docs/ARCHITECTURE.md`). Swift ne sait ni suspendre ni lever nos exceptions : une interface tenue par le cœur n'a que des fonctions bloquantes et des valeurs simples (texte, nombres, octets du son et de la clé, pas d'`Instant`), et rend un échec comme une valeur, `CoreFailure`. Kotlin l'enveloppe ensuite dans ses coroutines (`CoreSession`). Une réunion, une demande et un événement traversent en texte JSON (`docs/adr/0004-pont-json.md`) : en ajouter un ne touche ni `RustCore.kt` ni `RustCore.swift`, mais demande un exemple dans `core/tests/fixtures/bridge/`, que les tests Rust et Kotlin relisent. Le cœur rend des données, jamais une phrase d'interface.

## Commandes

- Lancer l'app : `./notitia`, depuis la racine ou depuis `mobile/`, ouvre un menu. Sans menu : `./notitia phone` (téléphone branché), `./notitia emulator`, `./notitia apk`.
- Compiler et tester avant une PR : `./notitia check`, que la CI lance aussi. Dans `core/` : `cargo fmt --check`, `cargo deny --workspace check bans licenses sources`, `cargo clippy` et `cargo test`. Puis `./gradlew build` dans `mobile/`, et l'alignement des bibliothèques de l'APK sur des pages de 16 Ko.
- Les avis de sécurité des crates du cœur : `cd core && cargo deny --workspace check advisories`. La CI les vérifie quand `core/Cargo.lock` change, et chaque lundi.
- Tests du cœur seuls : `cd core && cargo test`. Formater le Rust avant de le proposer : `cargo fmt`.
- Savoir ce qu'il manque à une machine (Java, SDK Android, rustup, `cargo-ndk`, `cargo-deny`, NDK) : `./notitia doctor`.
- Tests du code partagé seuls : `cd mobile && ./gradlew :shared:testAndroidHostTest`.
- iOS : `./notitia ios` ouvre `mobile/iosApp/iosApp.xcodeproj` dans Xcode, sur un Mac. Sous Linux et Windows, le Kotlin d'iOS se compile (`cd mobile && ./gradlew :shared:compileKotlinIosSimulatorArm64`) mais l'app ne se construit pas : la CI la construit pour le simulateur sur un Mac de GitHub (job `ios`) dès qu'une PR touche `mobile/`.
- Mac : ouvrir `macos/apple/Notitia.xcodeproj` dans Xcode, qui compile lui-même le cœur (rustup et CMake requis, et `macos/apple/fetch-model.sh` une fois pour le modèle de transcription), et tester `NotitiaKit` avec `cd macos/apple/NotitiaKit && swift test`, sur un Mac seulement. Le build Gradle ignore `macos/`, et la CI lance ces tests sur un Mac de GitHub (job `macos`) dès qu'une PR touche `macos/` ou `core/`.
- Windows et Linux : `cd desktop && npm install && npm run tauri dev` lance l'app, `npm test` et `cargo test -p notitia-desktop-host` la testent (aucune fenêtre requise), `npm run tauri build` fabrique les installateurs du système où on le lance. La CI le fait sur Linux et Windows (workflow `desktop`) dès qu'une PR touche `desktop/` ou `core/`. Prérequis et pièges dans `desktop/README.md`.
- Le site : `cd website && npm install && npm run dev` le lance sur http://127.0.0.1:4321, `npm run build` le construit. La CI le construit dès qu'une PR touche `website/`, et le publie sur GitHub Pages à chaque fusion sur `main` (workflow `website`).

## Conventions

- Code, noms, commentaires et messages de commit en anglais. Textes de l'interface en français, toujours dans les ressources Compose (`composeResources`), jamais en dur : l'anglais viendra après le Greenlight.
- Tu parles au développeur en français, tout le temps : tes réponses, les messages entre deux actions, tes questions et tes plans. Seuls le code et ce qui part dans Git restent en anglais.
- L'interface de l'app Android et iPhone suit `DESIGN.md` : couleurs, police, tailles et espacements viennent du thème `NotitiaTheme`, jamais en dur. S'en écarter se dit en une phrase dans la description de la PR.
- Un commentaire seulement pour dire pourquoi, quand le code ne peut pas le dire : une raison, une contrainte, un piège. Une ou deux lignes au-dessus du passage. Jamais ce que fait le code : si un commentaire le raconte, renomme plutôt. Pas de documentation paramètre par paramètre, pas de code mis en commentaire, pas d'historique des changements (Git le garde).

  ```kotlin
  // 1 s of overlap, so no word is lost at a cut.
  val chunks = splitIntoChunks(audio, length = 30.seconds, overlap = 1.seconds)
  ```

- Commits au format Conventional Commits (voir « Le message de commit et la description de PR »). Une PR traite un seul sujet et se fusionne en squash.
- La logique métier nouvelle s'écrit dans `core/` et se teste en Rust. Celle qui reste en Kotlin dans `commonMain` y part tâche par tâche (T-58 à T-61) et se teste d'ici là dans `commonTest`.
- Le Rust est formaté par `cargo fmt` et passe `cargo clippy` sans avertissement.
- Une nouvelle dépendance passe par `mobile/gradle/libs.versions.toml`, ou par `core/Cargo.toml` pour le cœur, avec une licence vérifiée (Apache 2.0, MIT ou BSD de préférence). Pour le cœur, `core/deny.toml` dit les licences permises et les crates interdites, et `./notitia check` le vérifie (`docs/adr/0009-garde-fous.md`).
- Un fichier témoin d'un format, à la racine de `core/tests/fixtures/`, ne change jamais : une nouvelle version a son propre témoin, épinglé par son empreinte dans `core/src/testing.rs`.
- Jamais de fichier de modèle IA dans le repo (`.gguf`, `.onnx`, `.tflite`, `.bin`...). Les modèles sont livrés par les stores (Play for On-device AI sur Android, Background Assets sur iOS).
- Monter Gradle, AGP, Kotlin, Compose, Rust ou UniFFI se fait dans une PR à part.

## Ce que tu fais, ce que tu proposes

| Action | Qui |
| --- | --- |
| Lire le code, les issues, les PR et le GitHub Project | Toi |
| Modifier des fichiers, lancer le build et les tests | Toi |
| Créer une branche locale | Toi |
| Créer une issue depuis un modèle, après l'accord du développeur | Toi |
| Changer le statut et les champs d'une tâche dans le GitHub Project | Toi |
| `git commit`, `git push`, `git tag`, `gh pr create`, `gh pr merge` | Tu écris la commande, le développeur la lance |
| Approuver une PR, fermer une issue | Un humain, jamais toi |
| Travailler directement sur `main` | Personne |

## Aucune trace d'IA

Ni `Co-Authored-By`, ni « Generated with », ni mention d'une IA dans un message de commit, un titre ou une description de PR, le code ou un commentaire. Aucun autre fichier d'instructions pour IA que celui-ci, `CLAUDE.md` et le `CLAUDE.md` d'un dossier comme `macos/`, qui ne garde que les règles propres à ce dossier.

## Le cycle d'une tâche

Une tâche = une issue = une branche = une PR. Pas de PR sans issue. Si la tâche dépasse deux ou trois jours de travail ou environ 400 lignes modifiées, propose de la découper en plusieurs issues avant de commencer.

### 1. Démarrer

1. Si le développeur ne dit pas sur quoi il travaille, liste ses tâches au statut « Todo » du sprint en cours dans le GitHub Project et laisse-le choisir.
2. S'il décrit un travail qui n'a pas encore d'issue, crée-la avant de coder. Pars du modèle du repo : `.github/ISSUE_TEMPLATE/feature.md` pour une user story, `task.md` pour une tâche technique ou business, `bug.md` pour un bug. Remplis ses sections telles quelles, sans en ajouter ni en retirer, et reprends les labels indiqués en tête du modèle.
   - Le titre commence par le prochain identifiant libre : `US-` suivi du numéro de l'epic et d'un rang (US-13 est la troisième story de l'epic E1, US-102 la deuxième de E10), `T-` pour une tâche technique, `B-` pour le business. Un bug n'a pas d'identifiant. Pour trouver le prochain : `gh issue list --state all --search "US-1 in:title" --json title`.
   - Montre le texte au développeur, puis crée l'issue après son accord (`gh issue create --title "..." --body "..." --label "..." --milestone "..."`). Range-la sous son epic et remplis ses champs dans le Project (voir « Le GitHub Project »).
3. Lis l'issue (`gh issue view 12`). Résume en trois lignes le besoin et les critères d'acceptation, puis attends son accord.
4. Assigne-la au développeur (`gh issue edit 12 --add-assignee @me`) et passe-la en « In progress » (voir « Le GitHub Project »).
5. Crée la branche depuis `main` à jour, au format `<type>/<numéro>-<description-courte>` :

   ```bash
   git switch main
   git pull
   git switch -c feat/12-record-lock-screen
   ```

### 2. Coder

- Respecte les règles produit. Si la tâche les contredit, arrête-toi et demande.
- Reste dans le périmètre de l'issue. Si autre chose mérite d'être changé, propose une nouvelle issue au lieu de le faire.

### 3. Terminer

Seulement quand le développeur dit que c'est terminé et qu'il a relu le code. Avant, tu ne proposes ni commit ni PR.

1. Mets la branche à jour avec `main` (voir « Mettre la branche à jour avec main »).
2. Lance `./notitia check`. S'il échoue, corrige ou explique pourquoi, et ne propose rien d'autre.
3. Rappelle la checklist : aucune clé ni token, aucun fichier de modèle IA, aucun contenu de réunion envoyé sur le réseau, textes d'interface en français dans les ressources, le test de 2 minutes de `DESIGN.md` si la tâche ajoute ou change un écran, testé sur un vrai téléphone si la tâche touche l'audio, l'arrière-plan ou l'IA.
4. Propose les commandes dans un seul bloc, sans les lancer. Nomme les fichiers un par un dans `git add`. Adapte les guillemets au terminal du développeur (bash, zsh ou PowerShell).

   ```bash
   git add mobile/shared/src/androidMain/kotlin/<package>/audio/AndroidAudioRecorder.kt
   git commit -m "feat(audio): keep recording when the screen is locked" -m "Android stopped the recorder after ten minutes with the screen off. It now runs in a foreground service of type microphone." -m "Test plan: 45-minute recording on a Pixel 7 with the screen locked, the file plays to the end." -m "Closes NotitiaEIP/Notitia#12"
   git push -u origin feat/12-record-lock-screen
   gh pr create --base main --title "feat(audio): keep recording when the screen is locked" --body "Android stopped the recorder after ten minutes with the screen off. It now runs in a foreground service of type microphone.

   Test plan: 45-minute recording on a Pixel 7 with the screen locked, the file plays to the end.

   Closes NotitiaEIP/Notitia#12"
   gh pr merge --auto --squash
   ```

5. Quand le développeur confirme que la PR est ouverte, vérifie qu'elle est liée à l'issue (`gh pr view --json closingIssuesReferences`). Ne change pas le statut de la tâche et ne propose pas de le changer : elle reste « In progress » jusqu'à la fusion. Le champ « Réel (j/h) » est facultatif : ne le calcule et ne le propose que si le développeur le demande (voir « Estimer le temps passé »).

Ensuite, la relecture est facultative : GitHub demande le binôme du domaine, listé dans `.github/CODEOWNERS`, mais la PR n'attend pas son approbation. Dès que la CI est verte, elle se fusionne toute seule, l'issue se ferme et le Project passe la tâche en « Acquise ». Si le développeur veut un avis avant la fusion, propose les mêmes commandes sans `gh pr merge --auto --squash` : il fusionnera lui-même après la relecture.

### Le message de commit et la description de PR

- Première ligne : `<type>(<scope>): <description>`, en anglais, à l'impératif, sans point final, 72 caractères au plus.
- Un paragraphe qui dit pourquoi.
- Un paragraphe `Test plan:` qui dit comment le changement a été vérifié, et sur quel appareil.
- Dernière ligne : `Closes NotitiaEIP/Notitia#<numéro de l'issue>`.

Types : `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert`.

Le scope est facultatif. S'il y en a un, il vient de cette liste :

| Scope | Pour |
| --- | --- |
| `audio` | Enregistrement, micro, fichiers audio |
| `transcription` | Passage de l'audio au texte, séparation des locuteurs |
| `minutes` | Compte rendu : décisions, actions, responsables |
| `search` | Recherche dans les réunions |
| `ui` | Écrans et composants d'interface |
| `storage` | Base de données, fichiers, chiffrement, suppression après 30 jours |
| `ai` | Chargement et exécution des modèles |
| `dependencies` | Versions dans `mobile/gradle/libs.versions.toml` |
| `core` | Cœur Rust et son pont vers les apps, quand le changement ne relève d'aucun autre scope |
| `android` | Code propre à Android qui ne relève d'aucun autre scope |
| `ios` | Code propre à iOS qui ne relève d'aucun autre scope |
| `macos` | Code propre à l'app Mac qui ne relève d'aucun autre scope |

Un `!` après le type ou le scope signale une rupture, par exemple un format de données qui change : `feat(storage)!: store speakers per meeting`.

Le titre de la PR reprend la première ligne, et sa description le reste du message, sans checklist ni autre section : au moment du squash, c'est ce titre et cette description qui deviennent le commit sur `main`. La CI vérifie le titre et la description de chaque PR et signale ce qui manque.

### Mettre la branche à jour avec main

Avant de proposer le push, et chaque fois que GitHub indique que la branche n'est plus à jour :

```bash
git fetch origin
git merge --no-commit origin/main
```

- En cas de conflit, résous-le fichier par fichier. Pour chacun, explique au développeur ce que chaque côté changeait et ce que tu as gardé.
- Si les deux côtés changent la logique du même code, montre les deux versions et demande avant de choisir. Propose au besoin de demander à l'auteur de l'autre changement.
- Relance le build, puis propose `git add <fichiers>` et `git commit --no-edit`. Le message par défaut de Git suffit : ce commit disparaît au squash.

### Estimer le temps passé

Seulement si le développeur le demande : le champ « Réel (j/h) » est facultatif. Le temps passé se lit dans les commits de la branche, à l'heure du développeur :

```bash
git log origin/main..HEAD --reverse --date=format-local:'%a %d/%m %H:%M' --format='%ad  %s'
```

1. Regroupe les commits en séances : deux commits à moins de 2 h d'écart sont dans la même séance. Une séance commence 30 minutes avant son premier commit et finit à son dernier.
2. Additionne les séances et divise par 7 h, qui valent 1 j/h. Arrondis au quart le plus proche, 0,25 au minimum.
3. Propose le chiffre en une ligne, sans le remplir : « J'estime 0,5 j/h : lundi 14 h-16 h, mardi 10 h-11 h 30. Je mets ça ? »
4. Le développeur corrige s'il a travaillé sans commiter (lecture, recherche, essais). Remplis le champ avec son chiffre, écrit avec un point : `--number 0.5` (voir « Le GitHub Project »).

### Si le relecteur demande des changements

Si la PR est encore ouverte, corrige sur la même branche, puis propose un nouveau `git commit` et un `git push`. Pas de nouvelle PR : la PR existante se met à jour. Si elle est déjà fusionnée, la correction devient une nouvelle issue, avec sa branche et sa PR.

## Publier une version

Seulement quand le développeur le demande.

1. Vérifie que la CI est verte sur `main`.
2. Trouve le dernier tag de la plateforme (`git describe --tags --abbrev=0 --match "android-v*" origin/main`) et liste les commits depuis (`git log <tag>..origin/main --oneline`).
3. Propose le numéro : correctif +1 s'il n'y a que des `fix`, mineur +1 s'il y a au moins un `feat`.
4. Propose les commandes, sans les lancer :

   ```bash
   git switch main
   git pull
   git tag -a android-v0.2.0 -m "android 0.2.0"
   git push origin android-v0.2.0
   ```

Préfixes de tag : `android-v` et `ios-v`.

## Le GitHub Project

Tout le travail de l'équipe vit dans le Project [Notitia](https://github.com/orgs/NotitiaEIP/projects/10) (numéro 10) : une issue par tâche, rangée sous son epic, avec ses champs. Une issue créée dans ce repo y entre toute seule, au statut « Todo ».

| Champ | Valeurs |
| --- | --- |
| Status | Todo, In progress, Need review, Acquise. Le Project passe la tâche en « Acquise » à la fusion ; « Need review » ne se met qu'à la main |
| Plateforme | Android, iOS, Commun, Ordinateur, IA, Hors code |
| Priorité | P0 indispensable au jalon, P1 important, P2 si le temps le permet |
| Terrain | Validé terrain, Hypothèse, À décider, Remis en cause |
| Estimation (j/h), Difficulté, Réel (j/h) | Des nombres : jours-homme, difficulté de 1 à 5. « Réel (j/h) » est facultatif |
| Sprint | Deux semaines, du lundi au dimanche |

Les epics et leur responsable :

| Epic | Issue | Responsable |
| --- | --- | --- |
| E1 Enregistrer d'un geste sur le téléphone | #5 | @nathanderenty |
| E2 Transcrire sur l'appareil et savoir qui parle | #6 | @Lucasljn |
| E3 Compte rendu | #7 | @AdamLbrz |
| E4 Envoyer le compte rendu | #8 | @AdamLbrz |
| E5 Suivre les actions | #9 | @clembdn |
| E6 Retrouver une info | #10 | @Alexou52 |
| E7 Capter les visios sur l'ordinateur | #11 | @sadikamine1 |
| E8 Mes données | #12 | @nathanderenty |
| E9 Modèles maison | #13 | @Alexou52 |
| E10 Retrouver mes réunions sur tous mes appareils | #14 | @nathanderenty |
| E11 Notitia pour les organisations | #15 | @sadikamine1 |
| E13 Offres et abonnement | #194 | @clembdn |
| E14 Une interface pro et cohérente sur chaque plateforme | #375 | @clembdn |
| Socle technique 2 | #382 | @clembdn |
| Business et rendus EIP | #17 | @clembdn |

Socle technique (#16) a atteint les 100 sous-issues que GitHub permet : une nouvelle tâche technique va sous Socle technique 2 (#382).

Les identifiants dont `gh` a besoin :

| Quoi | Identifiant |
| --- | --- |
| Project | `PVT_kwDOD4mZuM4BofzF` |
| Champ Status | `PVTSSF_lADOD4mZuM4BofzFzhm_qII` |
| Todo | `162fef56` |
| In progress | `09676934` |
| Acquise | `b659614a` |
| Champ Réel (j/h) | `PVTF_lADOD4mZuM4BofzFzhm_qM4` |

Les autres champs et leurs options : `gh project field-list 10 --owner NotitiaEIP --format json`.

Retrouver l'item d'une issue (ici la 12), puis changer son statut, ou remplir le temps réel si le développeur le demande :

```bash
gh project item-list 10 --owner NotitiaEIP --format json --limit 1000 --jq '.items[] | select(.content.number == 12) | .id'
gh project item-edit --project-id PVT_kwDOD4mZuM4BofzF --id <id de l'item> --field-id PVTSSF_lADOD4mZuM4BofzFzhm_qII --single-select-option-id 09676934
gh project item-edit --project-id PVT_kwDOD4mZuM4BofzF --id <id de l'item> --field-id PVTF_lADOD4mZuM4BofzFzhm_qM4 --number 1.5
```

Ranger une nouvelle issue sous son epic (ici la 12 sous l'epic 5) :

```bash
gh api -X POST repos/NotitiaEIP/notitia/issues/5/sub_issues -F sub_issue_id=$(gh api repos/NotitiaEIP/notitia/issues/12 --jq .id)
```

Il faut `gh` connecté avec le droit `project` (`gh auth refresh -s project`). Si une commande échoue, dis-le au développeur au lieu de contourner.
