# Notitia pour Windows et Linux

L'app de bureau de Notitia : elle montre les réunions et leur compte rendu (résumé, décisions, actions et responsables)
avec la transcription. Une seule interface web, affichée
par [Tauri](https://tauri.app), pour les deux systèmes, posée **directement sur le cœur Rust** de `core/` : pas de
pont UniFFI, pas de serveur, pas de compte. Rien ne sort de l'ordinateur (règle produit 1).

Le choix de Tauri est expliqué dans [Windows et Linux](../docs/architecture/windows-linux.md), celui du cœur dans
[Le cœur commun en Rust](../docs/architecture/coeur-rust.md), le langage entre les deux dans l'[ADR 0004](../docs/adr/0004-pont-json.md).

## Ce que l'app fait aujourd'hui

| Fonction | État |
| --- | --- |
| Liste des réunions groupée par jour, recherche, titre modifiable, ouverture rapide (`Ctrl+K`) | Fait |
| Résumé, décisions, actions (terminée, responsable, échéance), phrase source de chaque action | Fait, dès que le cœur a écrit le compte rendu |
| Vue « Actions » de toutes les réunions | Fait |
| **Réglages** à onglets : langue, apparence (système, clair, sombre), couleur d'accent, tri, moteurs, confidentialité, effacement de toutes les données | Fait |
| **Langue** français et anglais | Fait. Le français reste la langue par défaut : voir « La langue » |
| **QR code** pour lier un ordinateur à un téléphone | Écran et code d'**aperçu** seulement : le protocole n'est pas écrit, voir « Lier un appareil » |
| **Transcription et compte rendu** | **En attente d'un moteur.** Le cœur transcrit et rédige par les moteurs que l'app lui prête (`Offer`, [ADR 0010](../docs/adr/0010-moteurs.md)). L'app n'en prête aucun pour l'instant (le choix est l'objet de la fiche T-06). L'interface le dit, elle ne l'invente pas |
| Garder la clé des réunions dans le coffre du système | Pas encore : T-86. Sans clé, le cœur lit et modifie les réunions mais n'enregistre rien |
| Enregistrer au micro, réécouter l'audio | Pas encore : il faut d'abord la clé |
| Capter le son de la visio (haut-parleurs + micro, deux pistes) | Pas fait : prototype de la tâche T-05 |
| Signature du code, mise à jour automatique | Pas fait, et la mise à jour automatique demanderait le réseau : une PR dédiée (règle 1) |

## Comment c'est fait

```
┌──────────────────────── fenêtre Tauri ────────────────────────┐
│  src/  interface web (TypeScript, sans framework)              │
│   │  invoke(commande)            ▲  événement « core » (JSON)  │
├───┼──────────────────────────────┼─────────────────────────────┤
│  src-tauri/  les commandes, rien d'autre                       │
│   │                              │                             │
│  host/  Desktop : ouvre le cœur, relaie ses événements         │
│   │                              │                             │
│  core/  notitia::Session  ───────┘  (le même code que le      │
└─────────────────────────────────    téléphone et le Mac)  ─────┘
```

- **`core/`** (la crate `notitia`) fait tout le travail : format, stockage chiffré, enregistreur, moteurs. L'app
  l'appelle **sans pont** : `Session`, `Request`, `Event` et `Listener`, exactement ce que `core/src/lib.rs` ouvre aux apps.
- **`host/`** (`notitia-desktop-host`) est tout ce qui n'est pas une fenêtre : il ouvre la `Session` et relaie les
  événements. Il se teste partout, sans GTK ni WebView : `cargo test -p notitia-desktop-host`.
- **`src-tauri/`** n'est que la fenêtre : trois commandes qui appellent `host/`, et l'événement `core`.
- **`src/`** est l'interface. Elle **ne garde aucune copie qu'elle modifierait elle-même** : une demande part, un
  événement revient, et l'écran se redessine (`src/state.ts`, `reduce`). C'est la règle 1 de l'ADR 0004.

### Où est quoi

| Pour… | Voir |
| --- | --- |
| Ouvrir le cœur, relayer ses événements, les demandes | `host/src/desktop.rs` |
| Les commandes Tauri | `src-tauri/src/lib.rs` |
| Les droits de la fenêtre, la politique de contenu (CSP), le bundle | `src-tauri/capabilities/default.json`, `src-tauri/tauri.conf.json` |
| Les types du JSON du cœur | `src/wire.ts` (lus contre `core/tests/fixtures/bridge/` par `src/wire.test.ts`) |
| L'état et la façon d'appliquer un événement | `src/state.ts` |
| Les écrans | `src/views/` (barre latérale, liste, détail, actions, réglages, ouverture rapide, lien d'appareil) |
| Les choix de l'utilisateur (langue, apparence, accent, tri) | `src/prefs.ts` |
| Tous les textes, en français et en anglais | `src/locales/fr.ts` et `src/locales/en.ts` (même forme : un texte ajouté d'un seul côté ne compile pas) |
| Le thème | `src/style.css` |
| Un faux cœur en mémoire, pour travailler le design dans un navigateur | `src/demo.ts` |

### Les commandes et l'événement

| Commande | Fait |
| --- | --- |
| `core_open` | Ouvre les réunions, dans le dossier de données local. Répond avec le dossier et la version. Les événements arrivent ensuite |
| `core_apply(request)` | Une modification : `edit` (titre, action faite, responsable, échéance), `delete`, `rewrite`. Les demandes de l'enregistreur sont **refusées** ici |
| `core_meeting(id)` | Une réunion entière, avec ses lignes de transcription |

L'événement `core` porte le texte JSON des événements du cœur : `listed`, `changed`, `removed`, `unsaved`, `recorder`
et `engines`. Les erreurs sont des codes (`invalid`, `not_found`, `unreadable`…), **jamais un texte de réunion**.

Ajouter une demande : une variante dans `Change` ou `Command` du cœur, un exemple dans `core/tests/fixtures/bridge/`,
puis le type dans `src/wire.ts`. `core_apply` n'a pas à changer.

## Lancer et tester

### Ce qu'il faut sur la machine

| | Linux (Debian, Ubuntu) | Windows |
| --- | --- | --- |
| Rust | `rustup` : la version est fixée par `rust-toolchain.toml`, installée au premier `cargo` | `rustup`, avec les outils de build C++ de Visual Studio |
| Node | 24 ou plus, avec npm | idem |
| Bibliothèques | `sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev libayatana-appindicator3-dev librsvg2-dev pkg-config build-essential` | WebView2 (déjà dans Windows 10 et 11) |

Sous Fedora : `webkit2gtk4.1-devel gtk3-devel libxdo-devel libappindicator-gtk3-devel librsvg2-devel`.

### Les commandes

Depuis ce dossier (`desktop/`) :

```bash
npm install                       # une fois
npm run tauri dev                 # l'app, avec rechargement de l'interface
npm run dev                       # l'interface seule dans un navigateur, sur un faux cœur : pour le design
npm test                          # tests de l'interface (état, formats, contrat avec les exemples du cœur)
cargo test -p notitia-desktop-host   # tests de la partie Rust, sur le cœur réel
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
```

`npm run dev` affiche un bandeau « Mode démonstration » : les réunions sont inventées et disparaissent avec la page.

### Fabriquer ce que l'on télécharge

```bash
npm run tauri build
```

Il se lance **sur chaque système** (Tauri ne compile pas d'un système pour l'autre) et dépose dans
`target/release/bundle/` :

| Système | Fichiers |
| --- | --- |
| Windows | `nsis/Notitia_0.1.0_x64-setup.exe` (installation pour l'utilisateur, sans droits administrateur) et `msi/` |
| Linux | `deb/` (Debian, Ubuntu), `rpm/` (Fedora), `appimage/` (toute distribution) |

La CI le fait pour toi : le workflow `.github/workflows/desktop.yml` teste et compile sur Linux et Windows à chaque PR
qui touche `desktop/` ou `core/`, et fabrique les installateurs quand on pousse un tag `desktop-v0.1.0` (ou à la
main, depuis l'onglet Actions). Les fichiers restent une semaine dans le run : rien n'est publié depuis la CI, la mise
en ligne sur notitia.fr reste un geste du développeur. Le canal de distribution (store ou téléchargement) n'est pas
décidé, voir « Ce qui reste à prouver » dans [Windows et Linux](../docs/architecture/windows-linux.md).

## La langue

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

- **Aucune connexion.** La fenêtre n'a aucun plugin, aucune permission de fichier ni de commande système
  (`capabilities/default.json`). Sa politique de contenu (`tauri.conf.json`) n'autorise que l'interface elle-même et le
  canal interne de Tauri : pas de police, de script ni d'image venus d'Internet. Pas de télémétrie, pas de rapport
  d'erreur. Deux garde-fous le tiennent à la place d'un relecteur : `clippy.toml` refuse `TcpStream`, `TcpListener` et
  `UdpSocket`, et `deny.toml` refuse les clients HTTP et TLS (`reqwest`, `hyper`, `rustls`, `openssl`…) et les SDK de
  mesure (`sentry`…) : `cargo deny check bans licenses sources` échoue si l'un d'eux entre dans l'arbre.
- **Données en local, hors du profil itinérant.** Les réunions vivent dans le dossier de données *locales* de
  l'utilisateur : `~/.local/share/com.notitia.desktop/meetings` sous Linux, `%LOCALAPPDATA%\com.notitia.desktop\meetings`
  sous Windows (jamais `%APPDATA%`, que certaines organisations synchronisent). Aucune sauvegarde cloud (règle 3).
- **Rien de ce que dit une réunion ne va dans un journal.** Les erreurs sont des codes, `Meeting` et `Key` n'ont pas de
  `Debug` dans le cœur, et l'interface n'écrit rien dans la console. Le texte d'une réunion est posé dans la page
  comme texte, jamais comme HTML.
- **Pas d'empreinte vocale ni d'émotion** (règle 4) : l'app n'analyse pas la voix. Les locuteurs viennent du cœur, réunion par réunion.

## Le design

L'identité est celle de l'app Mac (`macos/docs/DESIGN.md`) : **sobre et discrète, le contenu seul attire l'œil**.

- Pas de couleur de marque : un bleu système (`#007aff` en clair, `#0a84ff` en sombre) pour agir et pour ce qui est
  sélectionné, le rouge pour la suppression et le retard, une couleur par locuteur. Si on retire une couleur, on perd une information.
- Clair et sombre suivent le système.
- La police du système (Segoe UI Variable sous Windows, la police de l'interface sous Linux), 15 px pour lire, titre de réunion à 30 px.
- Les espacements 2, 4, 8, 12, 16, 24, 40 et les rayons 6, 10, 14 du Mac (`style.css`, en variables). Largeur de lecture : 760.
- Trois colonnes comme la fenêtre du Mac : barre latérale, liste, détail.
- Pas d'emoji, des icônes au trait dessinées pour l'app (`src/icons.ts`), pas de bibliothèque d'icônes.
- Accessible au clavier : tout se fait au clavier, le focus se voit, les rôles ARIA sont posés. Raccourcis : `Ctrl+F`
  cherche, `Ctrl+K` ouvre une réunion, `Ctrl+,` ouvre les réglages, `↑` `↓` changent de réunion.
- Le `DESIGN.md` de la racine (violet, Schibsted Grotesk) vaut pour le téléphone. Comme l'app Mac, l'ordinateur suit
  pour l'instant ses propres règles, celles du Mac : à trancher par l'équipe si la charte devient commune.

## Ce qui reste à vérifier sur une vraie machine

La partie Rust de `host/` et l'interface sont testées (`cargo test`, `npm test`, et l'interface dans un navigateur). La
fenêtre elle-même doit encore tourner sur de vraies machines avant de fermer T-48 :

1. `npm run tauri dev` sur Windows 11 et sur deux distributions Linux (Ubuntu LTS et Fedora) : le rendu de WebKitGTK diffère d'une distribution à l'autre.
2. Copier une réunion écrite par le téléphone dans le dossier `meetings/` : elle apparaît dans la liste, son compte rendu s'ouvre, son titre se change.
3. Installer ce que fabrique la CI (`.exe`, `.deb`, `.rpm`) et lancer l'app installée.

## Pièges

- **`Package webkit2gtk-4.1 was not found`** : il manque `libwebkit2gtk-4.1-dev` (et pas `-4.0`, que Tauri 2 n'utilise plus).
- **Le port 1420 est pris** : Vite est réglé en `strictPort`, car `tauri.conf.json` y pointe. Libérer le port.
- **Recharger la fenêtre en dev** rouvre le cœur : c'est voulu, les fichiers ne sont pas tenus deux fois.
