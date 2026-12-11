# Notitia pour Windows et Linux

L'app de bureau de Notitia : elle enregistre une réunion avec le micro de l'ordinateur, et sous Linux une visio avec
la voix des autres participants, la garde chiffrée, et montre le compte rendu (résumé, décisions, actions et responsables) avec la transcription. Une seule interface web, affichée
par [Tauri](https://tauri.app), pour les deux systèmes, posée **directement sur le cœur Rust** de `core/` : pas de
pont UniFFI, pas de serveur, pas de compte. Rien ne sort de l'ordinateur (règle produit 1).

Le choix de Tauri est expliqué dans [Windows et Linux](../docs/architecture/windows-linux.md), celui du cœur dans
[Le cœur commun en Rust](../docs/architecture/coeur-rust.md), le langage entre les deux dans l'[ADR 0004](../docs/adr/0004-pont-json.md).

## Ce que l'app fait aujourd'hui

| Fonction | État |
| --- | --- |
| Enregistrer (micro par défaut ou choisi), pause, reprise, arrêt | Fait. Le micro n'est ouvert que pendant l'enregistrement, jamais en pause |
| Rappel RGPD avant chaque enregistrement (désactivable, comme sur le Mac) | Fait |
| Audio compressé (Opus) et chiffré par le cœur | Fait |
| Réécouter l'audio, depuis le début ou depuis une phrase de la transcription | Fait |
| Reprise d'un enregistrement que l'app n'a pas fini (arrêt brutal) | Fait par le cœur, au lancement |
| Liste des réunions groupée par jour, recherche, titre modifiable, ouverture rapide (`Ctrl+K`) | Fait |
| **Organisation** comme sur le Mac : dossiers, tags, épinglage, corbeille de 30 jours | Fait, voir « L'organisation » plus bas. Dossiers à un seul niveau (pas de sous-dossiers) |
| **Retouche à la main** du résumé, des décisions et des phrases de la transcription, avec « Rétablir l'original » | Fait, par-dessus le texte du cœur, jamais à sa place. Pas d'ajout d'une action à la main |
| Résumé, décisions, actions (terminée, responsable, échéance), phrase source de chaque action | Fait, dès que le cœur a écrit le compte rendu |
| Vue « Actions » de toutes les réunions | Fait |
| **Réglages** à onglets : langue, apparence (système, clair, sombre), couleur d'accent, tri, micro, rappel RGPD, moteurs, confidentialité, effacement de toutes les données | Fait |
| **Langue** français et anglais | Fait. Le français reste la langue par défaut : voir « La langue » |
| **QR code** pour lier un ordinateur à un téléphone | Écran et code d'**aperçu** seulement : le protocole n'est pas écrit, voir « Lier un appareil » |
| **Transcription** | Fait, **dans le cœur, sur l'ordinateur** : Whisper (whisper.cpp, [ADR 0019](../docs/adr/0019-whisper.md)), hors réseau, pendant l'enregistrement puis jusqu'au bout de la réunion. L'installateur embarque le modèle ; en développement, il se pose à la main dans le dossier `models/` (voir « Le modèle de transcription »). Réglages › Moteurs dit s'il est prêt, et sinon pourquoi, avec la raison que donne le cœur |
| **Compte rendu** | **En attente d'un moteur de rédaction** (llama.cpp dans le cœur, T-105). L'interface le dit, elle ne l'invente pas |
| Clé des réunions gardée par le système (Gestionnaire d'identifiants sous Windows, Secret Service sous Linux) | Fait. Sans elle, le cœur lit les réunions mais n'enregistre rien et ne garde aucune modification, et l'app le dit |
| Capter le son de la visio (haut-parleurs + micro, deux pistes) | **Fait sous Linux** (US-73) : le micro sur une piste, ce que joue l'ordinateur sur l'autre, sans bot ni réglage, voir « Enregistrer une visio ». Sous Windows, pas encore (US-72) : le micro seul |
| Suppression de l'audio au bout de 30 jours (règle 5) | Fait par le cœur ([ADR 0015](../docs/adr/0015-audio-30-jours.md)) : l'app lui demande `tidy` au lancement puis toutes les heures. Une réunion dont l'audio est parti le dit à la place du lecteur |
| Signature du code, mise à jour automatique | Pas fait, et la mise à jour automatique demanderait le réseau : une PR dédiée (règle 1) |

## Comment c'est fait

```
┌──────────────────────── fenêtre Tauri ────────────────────────┐
│  src/  interface web (TypeScript, sans framework)              │
│   │  invoke(commande)            ▲  événement « core » (JSON)  │
├───┼──────────────────────────────┼─────────────────────────────┤
│  src-tauri/  les commandes, rien d'autre                       │
│   │                              │                             │
│  host/  Desktop : le cœur, la clé, le micro, le son du PC      │
│   │                              │                             │
│  core/  notitia::Session  ───────┘  (le même code que le      │
└─────────────────────────────────    téléphone et le Mac)  ─────┘
```

- **`core/`** (la crate `notitia`) fait tout le travail : format, stockage chiffré, enregistreur, moteurs. L'app
  l'appelle **sans pont** : `Session`, `Request`, `Event` et `Listener`, exactement ce que `core/src/lib.rs` ouvre aux apps.
- **`host/`** (`notitia-desktop-host`) est tout ce qui n'est pas une fenêtre : il ouvre la `Session`, tient la clé,
  écoute le micro et ce que joue l'ordinateur, et relaie les événements. Il se teste partout, sans GTK ni WebView : `cargo test -p notitia-desktop-host`.
- **`src-tauri/`** n'est que la fenêtre : dix commandes qui appellent `host/`, et l'événement `core`.
- **`src/`** est l'interface. Elle **ne garde aucune copie qu'elle modifierait elle-même** : une demande part, un
  événement revient, et l'écran se redessine (`src/state.ts`, `reduce`). C'est la règle 1 de l'ADR 0004.

### Où est quoi

| Pour… | Voir |
| --- | --- |
| Ouvrir le cœur, relayer ses événements, les demandes | `host/src/desktop.rs` |
| Le modèle de transcription offert au cœur | `host/src/models.rs` (la liste des modèles et leur empreinte : `core/src/engine/known.rs`) |
| La clé de l'app (trousseau Windows, Secret Service sous Linux) | `host/src/keystore.rs` |
| Le micro, passé à 16 kHz mono pour le cœur | `host/src/mic.rs`, `host/src/resample.rs` |
| Ce que joue l'ordinateur (la voix des autres dans une visio), lu sur le moniteur de la sortie | `host/src/computer.rs` ([ADR 0021](../docs/adr/0021-son-de-l-ordinateur.md)) |
| Les commandes Tauri | `src-tauri/src/lib.rs` |
| Les droits de la fenêtre, la politique de contenu (CSP), le bundle | `src-tauri/capabilities/default.json`, `src-tauri/tauri.conf.json` |
| Les types du JSON du cœur | `src/wire.ts` (lus contre `core/tests/fixtures/bridge/` par `src/wire.test.ts`) |
| L'état et la façon d'appliquer un événement | `src/state.ts` |
| Le classement : dossiers, tags, épingles, corbeille, retouches | `host/src/organisation.rs` (le fichier et ses règles), `src/organisation.ts` (ce que voit la fenêtre) |
| Le chiffrement de ce fichier | `host/src/seal.rs`, mêmes algorithmes que `core/src/secret.rs` |
| Les écrans | `src/views/` (barre latérale, liste, détail, actions, barre d'enregistrement, rappel RGPD, réglages, ouverture rapide, lien d'appareil) |
| Les choix de l'utilisateur (langue, apparence, accent, tri) | `src/prefs.ts` |
| Tous les textes, en français et en anglais | `src/locales/fr.ts` et `src/locales/en.ts` (même forme : un texte ajouté d'un seul côté ne compile pas) |
| Le thème | `src/style.css` |
| Un faux cœur en mémoire, pour travailler le design dans un navigateur | `src/demo.ts` |

### Les commandes et l'événement

| Commande | Fait |
| --- | --- |
| `core_open` | Ouvre les réunions, dans le dossier de données local, et offre au cœur le modèle de transcription. Répond avec le dossier, la version, l'état de la clé et le modèle à poser. Les événements arrivent ensuite |
| `core_apply(request)` | Une modification : `edit` (titre, action faite, responsable, échéance), `delete`, `rewrite`. Les demandes de l'enregistreur sont **refusées** ici |
| `core_meeting(id)` | Une réunion entière, avec ses lignes de transcription |
| `org_apply(change)` | Une modification du classement : `pin`, `moveToFolder`, `tags`, `trash`, `restore`, `deleteForever`, `emptyTrash`, `createFolder`, `renameFolder`, `deleteFolder`, `summary`, `decisions`, `line`. Les types sont dans `src/wire.ts` |
| `org_maintain` | Supprime ce qui est à la corbeille depuis 30 jours, et demande au cœur d'effacer l'audio arrivé au bout de sa durée (`tidy`). Appelé au lancement, puis toutes les heures |
| `core_sound(id, fromMs, lengthMs)` | Le son, en octets (16 bits, 16 kHz, une piste), une minute au plus par appel |
| `recording_start(offsetMinutes, device)` | Démarre : le fuseau est donné par l'app, le cœur ne le demande jamais au système |
| `recording_command(command)` | `pause`, `resume`, `stop` ou `dismiss` |
| `microphones` | Les noms des micros que le système montre |
| `model_retry` | Offre de nouveau le modèle au cœur : une fois le fichier posé, ou de la mémoire libérée. Le cœur répond par `engines` |

L'événement `core` porte le texte JSON des événements du cœur (`listed`, `changed`, `removed`, `unsaved`, `recorder`,
`engines`, `settings`) et ceux de l'app : `organisation`, tout le classement après chaque changement, et
`computerSound` (`heard`), qui dit si le son de l'ordinateur est enregistré à côté du micro. Un type que la
fenêtre ne connaît pas encore est ignoré : un cœur plus récent ne la casse pas. Les erreurs sont des codes (`invalid`, `not_found`, `locked`, `absent`…), **jamais un texte de réunion**.

Ajouter une demande : une variante dans `Change` ou `Command` du cœur, un exemple dans `core/tests/fixtures/bridge/`,
puis le type dans `src/wire.ts`. `core_apply` n'a pas à changer.

## Lancer et tester

### Ce qu'il faut sur la machine

| | Linux (Debian, Ubuntu) | Windows |
| --- | --- | --- |
| Rust | `rustup` : la version est fixée par `rust-toolchain.toml`, installée au premier `cargo` | `rustup`, avec les outils de build C++ de Visual Studio |
| Node | 24 ou plus, avec npm | idem |
| Bibliothèques | `sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libasound2-dev libxdo-dev libayatana-appindicator3-dev librsvg2-dev pkg-config build-essential cmake` | WebView2 (déjà dans Windows 10 et 11) |
| whisper.cpp | Une fois, depuis la racine du dépôt : `bash core/ggml/fetch.sh` (`./notitia` le fait aussi). Il compile avec CMake et le compilateur C++ | Idem, depuis Git Bash. CMake vient avec les outils C++ de Visual Studio |
| Pour garder la clé | Un service de secrets lancé et déverrouillé : GNOME Keyring, KWallet ou KeePassXC | Le Gestionnaire d'identifiants, déjà là |

Sous Fedora : `webkit2gtk4.1-devel gtk3-devel alsa-lib-devel libxdo-devel libappindicator-gtk3-devel librsvg2-devel cmake gcc-c++`.

Le premier build compile whisper.cpp, en C++ : quelques minutes, sur quatre tâches au plus pour ne pas remplir la mémoire.

### Les commandes

Depuis ce dossier (`desktop/`) :

```bash
npm install                       # une fois
npm run tauri dev                 # l'app, avec rechargement de l'interface
npm run dev                       # l'interface seule dans un navigateur, sur un faux cœur : pour le design
npm test                          # tests de l'interface (état, formats, contrat avec les exemples du cœur)
cargo test -p notitia-desktop-host   # tests de la partie Rust : le cœur réel, un faux trousseau, un faux micro, un faux son d'ordinateur
cargo test -p notitia-desktop-host -- --ignored computer   # sous Linux, pendant que l'ordinateur joue : le vrai son de l'ordinateur
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
```

`npm run dev` affiche un bandeau « Mode démonstration » : les réunions sont inventées et disparaissent avec la page.
Le vrai enregistrement n'existe que dans la fenêtre Tauri.

### Fabriquer ce que l'on télécharge

Les installateurs embarquent le modèle de transcription, vérifié avant d'être empaqueté (voir « Le modèle de
transcription »). Depuis ce dossier :

```bash
file=$(cargo run -q --release --manifest-path ../core/Cargo.toml --example known -- preferred)
gh release download models-v1 --repo NotitiaEIP/notitia --pattern "$file" --dir src-tauri/models
cargo run -q --release --manifest-path ../core/Cargo.toml --example known -- check "src-tauri/models/$file"
npm run tauri build -- --config src-tauri/tauri.models.conf.json
```

Sans `--config`, `npm run tauri build` fabrique un installateur sans modèle, qui le dit dans Réglages › Moteurs. Il se
lance **sur chaque système** (Tauri ne compile pas d'un système pour l'autre) et dépose dans `target/release/bundle/` :

| Système | Fichiers |
| --- | --- |
| Windows | `nsis/Notitia_0.1.0_x64-setup.exe` (installation pour l'utilisateur, sans droits administrateur) et `msi/` |
| Linux | `deb/` (Debian, Ubuntu), `rpm/` (Fedora), `appimage/` (toute distribution) |

La CI le fait pour toi : le workflow `.github/workflows/desktop.yml` teste et compile sur Linux et Windows à chaque PR
qui touche `desktop/` ou `core/`, et fabrique les installateurs quand on pousse un tag `desktop-v0.1.0` (ou à la
main, depuis l'onglet Actions). Les fichiers restent une semaine dans le run : rien n'est publié depuis la CI, la mise
en ligne sur notitia.fr reste un geste du développeur. Le canal de distribution (store ou téléchargement) n'est pas
décidé, voir « Ce qui reste à prouver » dans [Windows et Linux](../docs/architecture/windows-linux.md).

## Enregistrer une visio

Sous Linux, l'app enregistre une visio sans bot : **le micro** (ta voix) et **ce que joue l'ordinateur** (la voix des
autres participants), chacun sur sa piste ([ADR 0021](../docs/adr/0021-son-de-l-ordinateur.md)). Rien à régler : on
lance l'enregistrement, puis on rejoint la visio, dans Teams, Meet ou Zoom, dans le navigateur ou dans une app.

- **Ce qui est lu** : le moniteur de la *sortie par défaut*, celle des réglages de son du système. L'app regarde chaque
  seconde si elle a changé : un casque branché en pleine visio est suivi.
- **Ce que dit la barre d'enregistrement** : « Son de l'ordinateur » quand il est capté, « Micro seul » en orange
  quand il ne l'est pas : pas de serveur de son ou pas de sortie au départ (l'enregistrement n'a alors qu'une piste),
  ou sortie perdue en route (le cœur met du silence sur la piste de l'ordinateur jusqu'à ce qu'elle revienne). Dans
  tous les cas, la réunion continue avec le micro, sans interruption.
- **Ce qu'il faut sur la machine** : PipeWire (avec `pipewire-pulse`, là par défaut sur Ubuntu et Fedora) ou
  PulseAudio. Rien de plus pour compiler : le protocole de PulseAudio est parlé en Rust.
- **Le micro ne change pas** : il est toujours lu par ALSA, et le choix des réglages reste le même.
- **Windows** : pas encore (US-72, #160). L'enregistrement y reste au micro seul, et la barre affiche « Micro seul ».

À savoir avant une vraie réunion :

- tout ce que joue l'ordinateur est enregistré, une notification ou une vidéo comprises ;
- une visio qui joue sur une autre sortie que celle par défaut n'est pas entendue (voir « Pièges ») ;
- avec des haut-parleurs, le micro entend aussi la visio, qui se retrouve deux fois dans l'enregistrement, à quelques
  dizaines de millisecondes d'écart : un casque donne un son plus propre ;
- le volume de la sortie s'applique en partie à ce qui est enregistré : garder la visio audible ;
- comme pour toute réunion, prévenir les participants (le rappel RGPD le redit avant chaque enregistrement).

### L'essayer

Sous Linux, depuis ce dossier, avec un casque si possible :

1. **Le son de l'ordinateur se lit, sans la fenêtre.** Lancer une vidéo ou de la musique, puis
   `cargo test -p notitia-desktop-host -- --ignored computer`. Le test lit 3 secondes de ce que joue l'ordinateur et
   vérifie que chaque lecture fait 40 ms au plus. S'il dit « nothing was heard », rien ne jouait.
2. **Lancer l'app** : `npm run tauri dev`, avec le modèle de transcription en place pour avoir le texte (voir « Le
   modèle de transcription »).
3. **Démarrer l'enregistrement** (bouton « Enregistrer » ou `Ctrl+Maj+R`), puis rejoindre la visio. Pour un essai
   seul : une réunion Teams lancée depuis le navigateur (« Réunion maintenant »), rejointe aussi depuis le téléphone
   comme second participant ; ou, plus simple, une vidéo où quelqu'un parle.
4. **La barre affiche « Son de l'ordinateur »**, à côté de « Sur l'appareil ».
5. **Parler à tour de rôle** pendant une minute : toi au micro du PC, puis l'autre participant (ou la vidéo).
6. **Arrêter, puis réécouter** la réunion : les deux voix y sont, à leur place, et la transcription contient les
   phrases des deux.
7. **Changer de sortie en pleine visio** (brancher un casque, ou en choisir un autre dans les réglages de son) : la
   voix des autres continue d'être enregistrée, à une seconde de silence près.
8. *Facultatif.* **Sans serveur de son** : `systemctl --user stop pipewire-pulse.socket pipewire-pulse`, puis un
   enregistrement : « Micro seul » s'affiche et la voix est enregistrée. `systemctl --user start pipewire-pulse.socket`
   remet tout en place (le son des autres apps est coupé entre-temps).

Ne colle ni l'audio ni le texte d'une vraie réunion dans une issue ou une PR : le dépôt est public.

## Le modèle de transcription

Le cœur fait tourner Whisper lui-même (feature `whisper`, ADR 0018 et 0019). L'app lui **offre** le modèle à chaque
lancement (`host/src/models.rs`) :

- elle cherche chaque modèle que le cœur connaît (`core/src/engine/known.rs`, le préféré d'abord), d'abord dans le
  dossier `models/` de l'installateur, à côté du programme (`/usr/lib/Notitia/models` pour le paquet Debian), puis
  dans le dossier `models/` à côté des réunions : `~/.local/share/com.notitia.desktop/models` sous Linux,
  `%LOCALAPPDATA%\com.notitia.desktop\models` sous Windows. Ce dossier est local, hors de tout profil itinérant ;
- si elle n'en trouve aucun, elle offre quand même le préféré : le cœur répond `missing`, ou `unsupported` sur un
  processeur sans AVX2, et Réglages › Moteurs dit quoi faire ;
- l'offre porte le build de l'app (sa version et la date de son exécutable) : un modèle mis de côté pour avoir fermé
  l'app plusieurs fois (`crashed`) est retenté après une mise à jour.

**Installée**, l'app a déjà son modèle : la CI le prend dans la release `models-v1` de ce dépôt et refuse de
l'empaqueter si sa taille ou son empreinte n'est pas celle de `known.rs`. Les avis MIT de whisper.cpp et des poids de
Whisper l'accompagnent, dans le dossier `notices/` de l'app.

**En développement**, poser le modèle à la main, puis « Réessayer » dans Réglages › Moteurs. L'app crée le dossier à
son premier lancement, réservé à son propriétaire :

```bash
cp ggml-small-q8_0.bin ~/.local/share/com.notitia.desktop/models/
```

Le fichier vient de `huggingface.co/ggerganov/whisper.cpp`. Sa taille et son empreinte sont dans `known.rs` et dans
l'ADR 0019 ; un fichier qui n'est pas un modèle Whisper est refusé (`unreadable`), jamais chargé. **L'app ne télécharge
rien** : le téléchargement y ferait entrer son premier code réseau. Fermer l'app pendant que Whisper transcrit arrête l'appel et ne
compte aucune faute au modèle ; la fenêtre en cours est reprise au lancement suivant. Il en va de même quand le système
la ferme : une déconnexion ou une extinction (`WM_ENDSESSION` sous Windows, `SIGTERM` ou `SIGHUP` sous Linux), ou
`Ctrl+C` dans le terminal de `npm run tauri dev`. Seuls une coupure de courant ou un `kill -9` comptent comme un
plantage.

## L'organisation : dossiers, tags, épingles, corbeille, retouches

Le cœur ne connaît ni dossier, ni tag, ni corbeille, ni retouche : il lit et écrit des réunions, et sa seule suppression
est définitive. Plutôt que de changer le format `.notitia` (que le téléphone et le Mac lisent aussi, ADR 0003), l'app
tient **son propre fichier**, `organisation.seal`, à côté du dossier `meetings/` :

- **Il est chiffré** avec la clé de l'app (XChaCha20-Poly1305, une clé dérivée par HKDF pour ce seul fichier, comme le
  cœur scelle les siens). Un nom de dossier, un tag ou un résumé retapé est du contenu de réunion : rien n'est en clair sur le disque.
- **Il est écrit avant d'être gardé** (fichier temporaire synchronisé, puis renommé) : un disque qui refuse laisse le classement comme il était.
- **Il n'est jamais écrasé** s'il ne s'ouvre pas avec la clé présente, et sans clé il est vide et ses changements sont refusés, comme l'enregistrement.
- **Retoucher ne remplace rien dans le cœur.** Le texte retapé est posé *par-dessus* le texte du cœur à l'affichage et se
  rétablit d'un clic. Si le cœur réécrit le compte rendu, la retouche reste, signalée « Modifié à la main ».
- **La corbeille garde la réunion et son audio 30 jours** (règle 5), puis `org_maintain` demande au cœur de la
  supprimer pour de bon. « Supprimer définitivement » ne s'applique qu'à ce qui est à la corbeille, et c'est le cœur qui
  efface. Quand le cœur dit qu'une réunion a disparu, l'app l'oublie aussi.
- Cela devrait un jour **rentrer dans le cœur** (la logique métier nouvelle y va, `AGENTS.md`) : ce serait alors une
  fiche et un changement du contrat avec le téléphone et le Mac. D'ici là, `organisation.rs` est isolé et testé pour
  s'y déplacer tel quel, et le classement ne suit pas la réunion d'un appareil à l'autre.

### La langue

Le cadre dit « français seulement jusqu'au Greenlight » ([docs/projet/cadre.md](../docs/projet/cadre.md), partie 5).
L'app a pourtant un sélecteur de langue, à la demande de l'équipe : **le français reste la langue par défaut**, l'anglais
est à choisir dans Réglages › Général, et les textes anglais n'ont pas été relus par un humain. Ni le téléphone ni le Mac
n'ont ce choix. Pour retirer l'anglais : supprimer `src/locales/en.ts` et le sélecteur de `src/views/settings.ts`.

## Lier un appareil (QR code)

Réglages › Appareils a le bouton « Générer un QR code ». Le lien entre appareils (marche 2 de
[Le lien entre appareils](../docs/architecture/lien.md)) n'est **pas écrit** : son protocole aura sa propre fiche
avant d'être codé. Le code est donc un **aperçu** : il contient `notitia://link?v=0&preview=` et vingt caractères tirés
au hasard, **aucune donnée, aucune clé, aucun nom**, et ne relie rien. L'écran le dit en toutes lettres. Quand le
protocole existera, c'est `src/views/linkDevice.ts` qu'on branchera (le dessin du QR, `qrSvg`, est déjà bon : il se lit avec un lecteur de QR).

## Confidentialité

Ce que l'app tient par construction, en plus des règles du cœur :

- **Aucune connexion.** La fenêtre n'a aucune permission de fichier ni de commande système
  (`capabilities/default.json`). Le seul plugin, `single-instance`, ne lui ouvre rien : il ramène la fenêtre déjà
  ouverte quand on relance Notitia. Sa politique de contenu (`tauri.conf.json`) n'autorise que l'interface elle-même et le
  canal interne de Tauri : pas de police, de script ni d'image venus d'Internet. Pas de télémétrie, pas de rapport
  d'erreur. Deux garde-fous le tiennent à la place d'un relecteur : `clippy.toml` refuse `TcpStream`, `TcpListener` et
  `UdpSocket`, et `deny.toml` refuse les clients HTTP et TLS (`reqwest`, `hyper`, `rustls`, `openssl`…) et les SDK de
  mesure (`sentry`…) : `cargo deny check bans licenses sources` échoue si l'un d'eux entre dans l'arbre.
- **Données en local, hors du profil itinérant.** Les réunions vivent dans le dossier de données *locales* de
  l'utilisateur : `~/.local/share/com.notitia.desktop/meetings` sous Linux, `%LOCALAPPDATA%\com.notitia.desktop\meetings`
  sous Windows, `organisation.seal` à côté de ce dossier (jamais `%APPDATA%`, que certaines organisations synchronisent). Aucune sauvegarde cloud (règle 3).
- **La clé n'est pas à côté des réunions.** 32 octets tirés au hasard à la première ouverture, gardés par le trousseau
  du système sous `com.notitia.desktop` ([ADR 0007](../docs/adr/0007-cle-de-l-app.md)), relus avant d'être utilisés.
  Sous Windows, l'identifiant est rangé **sur cette machine seulement** (persistance `Local`) : il ne suit pas un profil
  itinérant. Si le trousseau ne répond pas, **rien n'est enregistré ni modifié** et l'app l'explique, puis réessaie au
  lancement suivant. Un secret qui ne sera jamais une clé est mis de côté (`meetings-key.lost-<ms>`) et une nouvelle clé
  est tirée : les réunions scellées par l'ancienne restent sur le disque, illisibles.
- **Le micro et le son de l'ordinateur ne sont ouverts que pendant l'enregistrement.** Ils sont refermés en pause, à
  l'arrêt, et dès que le cœur n'enregistre plus (micro perdu, disque plein). Le son de l'ordinateur passe par le socket
  Unix local du serveur de son, jamais par le réseau.
- **Rien de ce que dit une réunion ne va dans un journal.** Les erreurs sont des codes, `Meeting` et `Key` n'ont pas de
  `Debug` dans le cœur, et l'interface n'écrit rien dans la console. Le texte d'une réunion est posé dans la page
  comme texte, jamais comme HTML.
- **Pas d'empreinte vocale ni d'émotion** (règle 4) : l'app n'analyse pas la voix. Les locuteurs viennent du cœur, réunion par réunion.

## Le design

L'identité est celle de l'app Mac (`macos/docs/DESIGN.md`) : **sobre et discrète, le contenu seul attire l'œil**.

- Pas de couleur de marque : un bleu système (`#007aff` en clair, `#0a84ff` en sombre) pour agir et pour ce qui est
  sélectionné, le rouge pour l'enregistrement, la suppression et le retard, une couleur par locuteur. Si on retire une couleur, on perd une information.
- Clair et sombre suivent le système.
- La police du système (Segoe UI Variable sous Windows, la police de l'interface sous Linux), 15 px pour lire, titre de réunion à 30 px.
- Les espacements 2, 4, 8, 12, 16, 24, 40 et les rayons 6, 10, 14 du Mac (`style.css`, en variables). Largeur de lecture : 760.
- Trois colonnes comme la fenêtre du Mac : barre latérale, liste, détail. La barre d'enregistrement flotte au bas de la fenêtre, toujours visible.
- Pas d'emoji, des icônes au trait dessinées pour l'app (`src/icons.ts`), pas de bibliothèque d'icônes.
- Accessible au clavier : tout se fait au clavier, le focus se voit, les rôles ARIA sont posés, les animations
  s'arrêtent si le système le demande. Raccourcis : `Ctrl+Maj+R` enregistre ou arrête, `Ctrl+F` cherche, `Ctrl+K` ouvre une réunion, `Ctrl+,` ouvre les réglages, `↑` `↓` changent de réunion.
- Le `DESIGN.md` de la racine (violet, Schibsted Grotesk) vaut pour le téléphone. Comme l'app Mac, l'ordinateur suit
  pour l'instant ses propres règles, celles du Mac : à trancher par l'équipe si la charte devient commune.

## Ce qui reste à vérifier sur une vraie machine

La partie Rust de `host/` et l'interface sont testées (`cargo test`, `npm test`, et l'interface dans un navigateur). La
fenêtre elle-même doit encore tourner sur de vraies machines avant de fermer T-48 :

1. `npm run tauri dev` sur Windows 11 et sur deux distributions Linux (Ubuntu LTS et Fedora) : le rendu de WebKitGTK diffère d'une distribution à l'autre.
2. Copier le témoin en clair `core/tests/fixtures/meeting-v2.notitia` dans le dossier `meetings/`, sous le nom `recorded-1.notitia` : il apparaît dans la liste, son compte rendu s'ouvre, son titre se change, et le fichier est scellé juste après la liste (plus aucun mot lisible dedans). Une réunion copiée depuis le téléphone, scellée par sa clé à lui, reste cachée : c'est voulu (ADR 0014).
3. Installer ce que fabrique la CI (`.exe`, `.deb`, `.rpm`) et lancer l'app installée.
4. Le trousseau : au premier lancement, la clé apparaît dans le Gestionnaire d'identifiants (Windows) ou dans Seahorse
   (Linux), sous `com.notitia.desktop`. Sous Windows, `cmdkey /list` la montre avec la persistance « Ordinateur local ».
   Sans service de secrets sous Linux, le bandeau apparaît, rien ne s'enregistre, et un titre changé est perdu à la fermeture.
5. Enregistrer cinq minutes, arrêter, relancer l'app, réécouter : le son doit être clair et complet.
6. Débrancher le micro en pleine réunion : l'enregistrement passe à « interrompu » et se reprend.
7. Ranger une réunion dans un dossier, lui mettre un tag, la mettre à la corbeille, relancer l'app : tout est resté. « Supprimer définitivement » l'efface avec son audio.
8. Enregistrer une vraie visio, sur Ubuntu LTS et sur Fedora : voir « L'essayer » dans « Enregistrer une visio ».

## Pièges

- **`Package webkit2gtk-4.1 was not found`** : il manque `libwebkit2gtk-4.1-dev` (et pas `-4.0`, que Tauri 2 n'utilise plus).
- **Linux, « le trousseau ne répond pas »** : lancer un service de secrets (`gnome-keyring-daemon --start`, ou ouvrir KeePassXC avec l'intégration Secret Service).
- **`alsa-sys` ne compile pas** : il manque `libasound2-dev` et `pkg-config`.
- **`core/ggml/whisper.cpp is empty`** : le sous-module n'est pas récupéré. Lancer `bash core/ggml/fetch.sh` depuis la
  racine du dépôt (Git Bash sous Windows).
- **`is cmake not installed?`** pendant la compilation de `notitia-ggml` : installer CMake (`sudo apt install cmake`).
- **Le port 1420 est pris** : Vite est réglé en `strictPort`, car `tauri.conf.json` y pointe. Libérer le port.
- **Windows : le micro est muet** : Paramètres › Confidentialité › Microphone, autoriser les apps de bureau.
- **Linux, « Micro seul » pendant une visio** : aucun serveur de son ne répond. `wpctl status` doit montrer PipeWire,
  ou `pactl info` (paquet `pulseaudio-utils`) PipeWire ou PulseAudio.
- **Linux, la visio joue mais n'est pas enregistrée** : elle joue sur une autre sortie que celle par défaut, souvent un
  casque choisi dans les réglages de Teams. Laisser Teams sur « Par défaut », ou faire de ce casque la sortie par
  défaut. `wpctl status` marque la sortie par défaut d'une `*`.
- **Notitia lancé deux fois** ramène la première fenêtre au premier plan, sans rien ouvrir de plus. Deux Notitia ne
  tiennent jamais le même dossier : le cœur verrouille `meetings/`, l'app tout le dossier (`lock`), et le système lâche
  ces verrous à la fin du processus, même après un plantage. Si la première fenêtre ne peut pas être ramenée (pas de
  bus D-Bus sous Linux), la deuxième dit « Notitia est déjà ouvert sur cet ordinateur ».
- **`GLib-GIO-ERROR … does not contain a key named 'antialiasing'`, puis `Aborted`** : l'app est lancée depuis le
  terminal de VS Code installé en snap, qui passe ses propres schémas GNOME (`GSETTINGS_SCHEMA_DIR`, `GTK_PATH`,
  `XDG_DATA_DIRS`) à tout ce qu'il lance. Toute app GTK 3 y plante. La lancer depuis le Terminal du système.
- **`npm run tauri dev` ramène l'app installée** au lieu de s'ouvrir : les deux ont le même identifiant et le même
  dossier. Fermer l'app installée avant de développer.
- **Recharger la fenêtre en dev** rouvre le cœur, une fois l'ancien fermé : un enregistrement en cours est alors repris comme après un arrêt brutal, rien n'est perdu mais il faut le reprendre.
