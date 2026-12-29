# Documentation de Notitia

Toute la documentation du projet : ce qu'on construit cette année, comment c'est construit, et pourquoi. Chaque page commence par sa conclusion, puis la montre par un schéma.

![Une seule cuisine, plusieurs salles : le cœur Rust sert toutes les apps](schemas/02-architecture.svg)

## Nouveau dans l'équipe

Commence par **[Bien démarrer](demarrer.md)** : lancer l'app, la carte du repo, le cycle d'une tâche et les cinq règles, en une page.

## Le projet

| Page | La question à laquelle elle répond |
| --- | --- |
| [Le cadre](projet/cadre.md) | Ce qu'on fait cette année, ce qu'on ne fait pas, les jalons et qui décide |
| [Vue d'ensemble](projet/vision.md) | À quoi ressemble Notitia une fois fini, et quelles règles dessinent l'architecture |
| [La feuille de route](projet/feuille-de-route.md) | Dans quel ordre on construit, et les risques qu'on surveille |
| [Le benchmark](projet/benchmark.md) | Comment font les leaders et nos concurrents, sources à l'appui |
| [Les sources](projet/sources.md) | Tous les liens du benchmark, avec la date de vérification |

## L'architecture

| Page | La question à laquelle elle répond |
| --- | --- |
| [Le cœur commun en Rust](architecture/coeur-rust.md) | Pourquoi un seul cœur, pourquoi Rust, et ce qu'on y perd |
| [Android et iPhone](architecture/android-iphone.md) | Pourquoi Kotlin et Compose pour les écrans du téléphone |
| [Mac](architecture/mac.md) | Pourquoi le Mac reste en Swift, et ce qui change pour lui |
| [Windows et Linux](architecture/windows-linux.md) | Pourquoi une seule interface, dans Tauri, et comment capter une visio |
| [Le lien entre appareils](architecture/lien.md) | Comment le téléphone et l'ordinateur se parlent sans serveur |

## Les décisions

Une fiche se lit en deux minutes et ne change plus, sauf pour recevoir ce que la section « Ce qui reste ouvert » d'une fiche annonçait, avec une ligne « Modifiée » qui dit quand et par quelle tâche. Pour revenir sur un choix, on écrit une nouvelle fiche qui remplace l'ancienne.

| Fiche | Décision | Statut |
| --- | --- | --- |
| [0002](adr/0002-coeur-rust.md) | Un cœur Rust pour toutes les apps, une interface par famille d'appareils | Acceptée le 15 novembre 2026 |
| [0003](adr/0003-format-notitia-v2.md) | Le format `.notitia` version 2 : un identifiant par action, le temps en millisecondes, les champs inconnus gardés | Proposée le 16 novembre 2026, sa règle 6 remplacée par 0008 le 20 novembre, modifiée le 26 novembre et le 2 décembre |
| [0004](adr/0004-pont-json.md) | Le pont entre le cœur et les apps : cinq fonctions, un écouteur, du JSON, le son et la clé en octets | Proposée le 17 novembre 2026, modifiée le 19, le 25 et le 27 novembre |
| [0005](adr/0005-audio.md) | L'audio d'une réunion : Opus à débit constant, dans un fichier scellé seconde par seconde | Proposée le 17 novembre 2026, modifiée le 26 et le 27 novembre |
| [0006](adr/0006-enregistreur.md) | L'enregistrement tenu par le cœur, sur un fil à lui : une file bornée, la réunion au premier son | Proposée le 18 novembre 2026, modifiée le 20 novembre |
| [0007](adr/0007-cle-de-l-app.md) | La clé de l'app, gardée par le Keystore, jamais écrasée, durable avant d'être utilisée | Proposée le 19 novembre 2026, son point 6 remplacé en partie par 0014 le 26 novembre |
| [0008](adr/0008-identifiants.md) | Un identifiant désigne le même fichier sur tous les systèmes : des minuscules, jamais un nom de périphérique de Windows | Proposée le 20 novembre 2026 |
| [0009](adr/0009-garde-fous.md) | Les règles du cœur tenues par des outils : crates permises, aucun réseau, formats figés, fichiers abîmés lus sans panique | Proposée le 20 novembre 2026, modifiée le 28 novembre |
| [0010](adr/0010-moteurs.md) | Les moteurs du cœur : trois interfaces, ceux de l'appareil avant les distants, ceux de l'app prêtés par une seule fonction du pont | Proposée le 21 novembre 2026, modifiée le 24, le 25 et le 28 novembre |
| [0011](adr/0011-fenetres.md) | Les fenêtres d'audio : la parole tirée du bruit de la salle, 30 s au plus, un bord qui suffit à reprendre | Proposée le 23 novembre 2026, modifiée le 24 novembre |
| [0012](adr/0012-traitement.md) | Le traitement d'une réunion : un fil du cœur qui reprend où la réunion en est, sans file sur le disque | Proposée le 24 novembre 2026, modifiée le 25, le 27 et le 28 novembre et le 15 décembre |
| [0013](adr/0013-compte-rendu.md) | Le compte rendu écrit par le cœur : dû tant qu'il n'est pas écrit, par tranches pour une heure, chaque décision citée | Proposée le 25 novembre 2026 |
| [0014](adr/0014-reunions-scellees.md) | Les réunions et l'index scellés sur le disque : une clé par fichier, les fichiers d'avant scellés au lancement, rien d'écrit sans clé | Proposée le 26 novembre 2026, modifiée le 27 novembre |
| [0015](adr/0015-audio-30-jours.md) | L'audio effacé après 30 jours, son texte gardé : demandé par l'app chaque jour, marqué puis effacé, jamais la réunion qu'on enregistre | Proposée le 27 novembre 2026, ses points 1 à 3 remplacés en partie par 0016 le 27 novembre |
| [0016](adr/0016-reglages-du-coeur.md) | Les réglages tenus par le cœur : la durée de l'audio choisie par l'utilisateur, 30 jours au plus, appliquée dès la fin d'une transcription | Proposée le 27 novembre 2026 |
| [0017](adr/0017-tableau-des-actions.md) | Le cœur calcule le tableau des actions, par échéance et par personne, à partir du jour que l'app lui donne : des références, un ordre total, le retard de chaque réunion | Proposée le 27 novembre 2026, modifiée le 28 novembre, le 17 et le 18 décembre |
| [0018](adr/0018-modeles-du-coeur.md) | Les modèles que le cœur fait tourner : nommés dans l'offre, un seul en mémoire, une garde contre la boucle de plantages, les refus dits à l'app | Proposée le 28 novembre 2026 |
| [0019](adr/0019-whisper.md) | whisper.cpp, le moteur de voix ouvert du cœur : Whisper small, compilé pour les processeurs de l'app, livré hors du dépôt | Proposée le 28 novembre 2026 |
| [0020](adr/0020-lien-entre-appareils.md) | Le lien entre appareils : chaque valeur datée par une horloge hybride avec ce que son auteur avait vu, une fusion par état, Noise, le réseau hors du cœur | Proposée le 2 décembre 2026 |
| [0021](adr/0021-son-de-l-ordinateur.md) | Le son de l'ordinateur sous Linux : le moniteur de la sortie par défaut, lu par le protocole de PulseAudio en Rust, suivi d'une sortie à l'autre, sur sa propre piste | Proposée le 10 décembre 2026 |
| [0022](adr/0022-petite-fenetre-d-enregistrement.md) | La petite fenêtre d'un enregistrement sur l'ordinateur, au-dessus de la visio : montrée par le côté Rust quand Notitia est derrière, sans focus, l'app passée par XWayland sous Linux | Proposée le 11 décembre 2026 |
| [0023](adr/0023-recherche.md) | L'index de recherche : un fichier scellé par réunion, nommé par ce dont il est fait, construit par le traitement quand rien n'est enregistré | Proposée le 15 décembre 2026 |
| [0024](adr/0024-personnes.md) | Le cœur dit qui est qui : le rang de chaque personne et les gens de chaque réunion, que chaque app colore avec la palette de son thème | Proposée le 17 décembre 2026 |
| [0025](adr/0025-etat-d-une-reunion.md) | Le cœur dit où en est chaque réunion : neuf états, dont « en cours sur l'appareil qui l'a enregistrée », le temps restant mesuré sur une horloge qui ne recule jamais, portés par l'événement de la réunion | Proposée le 18 décembre 2026 |
| [0026](adr/0026-llama.md) | llama.cpp, le moteur de texte du cœur : le module de l'atelier écrit le compte rendu sur le téléphone et sur l'ordinateur, sur le ggml de whisper.cpp | Proposée le 9 décembre 2026 |

## Ailleurs dans le repo

Ces documents restent à côté du code qu'ils décrivent.

| Document | Ce qu'il contient |
| --- | --- |
| [DESIGN.md](../DESIGN.md) | La charte de l'app Android et iPhone : couleurs, police, tailles, espacements |
| [mobile/README.md](../mobile/README.md) | Lancer et construire l'app Android et iPhone |
| [macos/README.md](../macos/README.md) | L'app Mac et sa documentation propre, dans `macos/docs/` |

## Le code couleur des schémas

Les mêmes couleurs veulent dire la même chose sur toutes les pages.

| Couleur | Ce qu'elle désigne |
| --- | --- |
| Bleu | Une interface : ce que l'utilisateur voit |
| Violet | Le cœur Rust : ce qui fait le travail |
| Indigo | Un pont entre une interface et le cœur |
| Vert | Du code propre à un système (Android, iPhone, Mac) |
| Turquoise | L'IA qui tourne sur l'appareil |
| Gris | Le stockage, ou un élément neutre |
| Orange et rouge | Un point d'attention, une option écartée, un serveur |

## Tenir ce dossier à jour

- Le cadre ne change qu'à la revue de fin de jalon, par une PR que toute l'équipe relit (partie 9 du cadre).
- Un choix technique qui change passe par une nouvelle fiche dans `adr/`, puis par la page concernée.
- Les schémas sont des fichiers SVG dans [`schemas/`](schemas/). Ils s'ouvrent et se corrigent dans un éditeur de texte.
- Les icônes des schémas sont dans [`schemas/icones.svg`](schemas/icones.svg). Un schéma reprend le symbole dont il a besoin dans ses propres `<defs>`, car GitHub n'affiche pas un SVG qui en charge un autre.
- Chaque fait du benchmark porte sa date. Un fait qu'on n'a pas pu vérifier est écrit comme tel.
